use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use crate::config::ServerConfig;
use crate::state::AppState;

/// Owns the embedded server's two listeners and their shared shutdown lifecycle.
#[must_use]
pub struct MobileServer {
    hook_port: u16,
    ui_port: u16,
    stop: oneshot::Sender<()>,
    task: JoinHandle<io::Result<()>>,
}

impl MobileServer {
    pub async fn bind(
        mut config: ServerConfig,
        hook_token: &str,
        ui_token: &str,
        index_html: &'static str,
    ) -> io::Result<Self> {
        if !hook_token.is_empty() || !ui_token.is_empty() {
            // 鉴权为可选项：两个令牌都为空时两个监听器完全开放（与桌面行为一致）。
            // 仅在两者都非空且相同时视为配置错误。
            if !hook_token.is_empty()
                && !ui_token.is_empty()
                && bool::from(ui_token.as_bytes().ct_eq(hook_token.as_bytes()))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Invalid local UI token",
                ));
            }
            if !hook_token.is_empty()
                && !hook_token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Invalid Hook token",
                ));
            }
            if !ui_token.is_empty()
                && !ui_token
                    .bytes()
                    .all(|b| b.is_ascii_graphic() && !b"\",;\\".contains(&b))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Invalid local UI token",
                ));
            }
        }

        let hooks = TcpListener::bind((Ipv4Addr::UNSPECIFIED, config.port))
            .await
            .map_err(|err| {
                io::Error::new(
                    err.kind(),
                    format!("Could not listen for hooks on port {}: {err}", config.port),
                )
            })?;
        let ui = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|err| {
                io::Error::new(
                    err.kind(),
                    format!("Could not listen for the local UI: {err}"),
                )
            })?;
        let hook_port = hooks.local_addr()?.port();
        let ui_port = ui.local_addr()?.port();
        config.port = hook_port;
        let drain_timeout = Duration::from_secs(config.shutdown_timeout_secs.max(1));
        let state = AppState::new(config);
        let hook_app = if hook_token.is_empty() {
            super::hook_routes()
                .layer(Extension(super::RemoteHook))
                .with_state(state.clone())
        } else {
            super::hook_routes()
                .layer(Extension(super::RemoteHook))
                .route_layer(middleware::from_fn_with_state(
                    Arc::<str>::from(hook_token),
                    require_hook_token,
                ))
                .with_state(state.clone())
        };
        let host = format!("{}:{ui_port}", Ipv4Addr::LOCALHOST);
        let ui_app = if ui_token.is_empty() {
            super::ui_routes()
                .route("/", get(move || async move { Html(index_html) }))
                .with_state(state.clone())
        } else {
            let ui_auth = Arc::new(UiAuth {
                origin: format!("http://{host}"),
                host,
                token: ui_token.into(),
            });
            super::ui_routes()
                .route("/", get(move || async move { Html(index_html) }))
                .route_layer(middleware::from_fn_with_state(ui_auth, require_ui_auth))
                .with_state(state.clone())
        };
        let (stop, stopped) = oneshot::channel();

        let task = tokio::spawn(async move {
            let reaper = state.spawn_reaper();
            let servers = async {
                tokio::try_join!(
                    serve(hooks, hook_app, state.subscribe_shutdown()),
                    serve(ui, ui_app, state.subscribe_shutdown()),
                )?;
                Ok(())
            };
            tokio::pin!(servers);

            let result = tokio::select! {
                result = &mut servers => {
                    state.begin_shutdown().await;
                    result
                }
                _ = stopped => {
                    state.begin_shutdown().await;
                    match tokio::time::timeout(drain_timeout, &mut servers).await {
                        Ok(result) => result,
                        Err(_) => {
                            tracing::warn!(?drain_timeout, "Timed out draining mobile server connections");
                            Ok(())
                        }
                    }
                }
            };
            reaper.await.map_err(io::Error::other)?;
            result
        });

        Ok(Self {
            hook_port,
            ui_port,
            stop,
            task,
        })
    }

    pub fn hook_port(&self) -> u16 {
        self.hook_port
    }

    pub fn ui_port(&self) -> u16 {
        self.ui_port
    }

    /// Release pending hooks and SSE, then wait for the listening sockets to close.
    pub async fn stop(self) -> io::Result<()> {
        let _ = self.stop.send(());
        self.task.await.map_err(io::Error::other)?
    }
}

async fn serve(
    listener: TcpListener,
    app: Router,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = shutdown.wait_for(|closed| *closed).await;
        })
        .await
}

async fn require_hook_token(
    State(token): State<Arc<str>>,
    request: Request,
    next: Next,
) -> Response {
    if request.method() != Method::POST {
        return next.run(request).await;
    }
    let bearer = unique_header(request.headers(), header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
        .map(|(_, value)| value);
    if !bearer.is_some_and(|value| bool::from(value.as_bytes().ct_eq(token.as_bytes()))) {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response();
    }
    next.run(request).await
}

struct UiAuth {
    host: String,
    origin: String,
    token: String,
}

async fn require_ui_auth(
    State(auth): State<Arc<UiAuth>>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    if !unique_header(headers, header::HOST).is_some_and(|value| value == auth.host.as_str()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !has_ui_cookie(headers, &auth.token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD)
        && !unique_header(headers, header::ORIGIN)
            .is_some_and(|value| value == auth.origin.as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }

    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn unique_header(headers: &HeaderMap, name: HeaderName) -> Option<&HeaderValue> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

fn has_ui_cookie(headers: &HeaderMap, token: &str) -> bool {
    let mut cookies = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .filter(|(name, _)| *name == "codebar_ui")
        .map(|(_, value)| value);
    cookies
        .next()
        .is_some_and(|value| bool::from(value.as_bytes().ct_eq(token.as_bytes())))
        && cookies.next().is_none()
}

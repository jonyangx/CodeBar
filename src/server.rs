pub mod mobile;

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
#[cfg(all(not(debug_assertions), not(target_os = "android")))]
use axum::response::Html;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
#[cfg(all(debug_assertions, not(target_os = "android")))]
use axum::{
    extract::Request,
    http::HeaderValue,
    middleware::{self, Next},
    response::Response,
};
use futures_util::stream::{self, Stream};
use serde::Serialize;
#[cfg(not(target_os = "android"))]
use tower_http::cors::{Any, CorsLayer};
#[cfg(all(debug_assertions, not(target_os = "android")))]
use tower_http::services::{ServeDir, ServeFile};

use crate::protocol::{HookInput, HookResponse, UserResponsePayload};
use crate::state::{now_millis, AppState, InteractionStatus, SessionView};

// Release builds embed the built page (Vite single-file output) so the binary
// stays self-contained. Run `scripts/build.sh` (or `cd web && npm run build`)
// before `cargo build --release`; the artifact must exist at compile time.
#[cfg(all(not(debug_assertions), not(target_os = "android")))]
const INDEX_HTML: &str = include_str!("../static/dist/index.html");

/// Build the complete Axum router for desktop Codebar.
#[cfg(not(target_os = "android"))]
pub fn build_router(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    index_router()
        .merge(hook_routes())
        .merge(ui_routes())
        .layer(cors)
        .with_state(state)
}

fn hook_routes() -> Router<AppState> {
    Router::new()
        .route("/hook", post(handle_hook))
        .route("/hook/claude", post(handle_claude_hook))
        .route("/hook/pi", post(handle_pi_hook))
        .route("/hook/agy", post(handle_agy_hook))
        .route("/hooks", post(handle_hook))
        .route("/api/hook", post(handle_hook))
}

fn ui_routes() -> Router<AppState> {
    Router::new()
        .route("/health", get(health_handler))
        .route("/api/pending/:id/respond", post(handle_pending_respond))
        .route("/response", post(handle_compat_response))
        .route("/api/sessions", get(list_sessions_handler).delete(clear_sessions_handler))
        .route("/api/sessions/:id", get(get_session_handler).delete(delete_session_handler))
        .route("/api/events", get(sse_events_handler))
}

/// Set by the embedded hook listener, whose clients run on another device.
#[derive(Clone, Copy)]
struct RemoteHook;

/// Router fragment serving the web UI at `/`.
///
/// Debug builds read `static/` from disk on every request, so a plain browser
/// refresh shows edits without recompiling (responses are sent with
/// `Cache-Control: no-cache`). Release builds keep the compile-time embed so
/// the binary is self-contained.
#[cfg(all(debug_assertions, not(target_os = "android")))]
fn index_router() -> Router<AppState> {
    let static_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/static/dist");
    let index_path = concat!(env!("CARGO_MANIFEST_DIR"), "/static/dist/index.html");
    Router::new()
        .route_service("/", ServeFile::new(index_path))
        .fallback_service(ServeDir::new(static_dir))
        .layer(middleware::from_fn(no_cache_layer))
}

#[cfg(all(not(debug_assertions), not(target_os = "android")))]
fn index_router() -> Router<AppState> {
    Router::new().route("/", get(index_handler))
}

/// Debug-only middleware forcing browsers to revalidate static files on every
/// request, avoiding heuristic caching of edited assets.
#[cfg(all(debug_assertions, not(target_os = "android")))]
async fn no_cache_layer(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut()
        .insert(axum::http::header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

#[cfg(all(not(debug_assertions), not(target_os = "android")))]
async fn index_handler() -> Html<&'static str> {
    Html(INDEX_HTML)
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    uptime_secs: u64,
    sessions: usize,
    pending: usize,
    port: u16,
    wait_timeout_secs: u64,
    dim_after_secs: u64,
    expire_after_secs: u64,
}

async fn health_handler(State(state): State<AppState>) -> impl IntoResponse {
    let (sessions, pending) = state.stats().await;
    let uptime_secs = now_millis().saturating_sub(state.started_at) / 1000;
    let shutting_down = state.is_shutting_down();
    let code = if shutting_down {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };
    (
        code,
        Json(HealthResponse {
            status: if shutting_down { "shutting_down" } else { "ok" },
            uptime_secs,
            sessions,
            pending,
            port: state.config.port,
            wait_timeout_secs: state.config.wait_timeout_secs,
            dim_after_secs: state.config.dim_after_secs,
            expire_after_secs: state.config.expire_after_secs,
        }),
    )
}

/// Drop guard to mark a waiting interaction as cancelled if the HTTP client disconnects prematurely.
struct WaiterDropGuard {
    state: AppState,
    interaction_id: String,
    armed: bool,
}

impl WaiterDropGuard {
    fn new(state: AppState, interaction_id: String) -> Self {
        Self {
            state,
            interaction_id,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for WaiterDropGuard {
    fn drop(&mut self) {
        if self.armed {
            let state = self.state.clone();
            let id = self.interaction_id.clone();
            tokio::spawn(async move {
                state
                    .mark_interaction_ended(
                        &id,
                        InteractionStatus::Cancelled,
                        "客户端连接已关闭或已在终端处理",
                    )
                    .await;
            });
        }
    }
}

/// Handle incoming hook POST JSON from Claude CLI / Pi Agent CLI / Antigravity (AGY).
async fn handle_hook(
    State(state): State<AppState>,
    headers: HeaderMap,
    remote: Option<Extension<RemoteHook>>,
    Json(mut input): Json<HookInput>,
) -> Json<HookResponse> {
    apply_client_hint(&mut input, &headers, None);
    process_hook(state, input, remote.is_some()).await
}

/// Handle incoming hook explicitly tagged as Claude CLI (`POST /hook/claude`).
async fn handle_claude_hook(
    State(state): State<AppState>,
    headers: HeaderMap,
    remote: Option<Extension<RemoteHook>>,
    Json(mut input): Json<HookInput>,
) -> Json<HookResponse> {
    apply_client_hint(&mut input, &headers, Some("claude-cli"));
    process_hook(state, input, remote.is_some()).await
}

/// Handle incoming hook explicitly tagged as Pi Agent CLI (`POST /hook/pi`).
async fn handle_pi_hook(
    State(state): State<AppState>,
    headers: HeaderMap,
    remote: Option<Extension<RemoteHook>>,
    Json(mut input): Json<HookInput>,
) -> Json<HookResponse> {
    apply_client_hint(&mut input, &headers, Some("pi-agent"));
    process_hook(state, input, remote.is_some()).await
}

/// Handle incoming hook explicitly tagged as Antigravity (AGY) (`POST /hook/agy`).
async fn handle_agy_hook(
    State(state): State<AppState>,
    headers: HeaderMap,
    remote: Option<Extension<RemoteHook>>,
    Json(mut input): Json<HookInput>,
) -> Json<HookResponse> {
    apply_client_hint(&mut input, &headers, Some("agy-cli"));
    process_hook(state, input, remote.is_some()).await
}

fn apply_client_hint(input: &mut HookInput, headers: &HeaderMap, route_default: Option<&str>) {
    if input
        .client
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
    {
        return;
    }
    if let Some(hdr) = headers
        .get("x-codebar-client")
        .or_else(|| headers.get("x-agent-type"))
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        input.client = Some(hdr.to_string());
        return;
    }
    if let Some(default_client) = route_default {
        input.client = Some(default_client.to_string());
    }
}

async fn process_hook(state: AppState, mut input: HookInput, remote: bool) -> Json<HookResponse> {
    let remote_narratives = if remote {
        input.extra.remove("transcript_path");
        input.extra.remove("transcriptPath");
        input.extra.remove("codebar_narratives")
    } else {
        None
    };
    tracing::info!(
        session_id = %input.session_id,
        agent = ?input.infer_agent_kind(),
        event = %input.hook_event_name,
        tool = ?input.tool_name,
        blocking = input.is_blocking(),
        "Hook received"
    );

    if !input.is_blocking() {
        // 优先级 3：PreToolUse 到达时，先落盘 transcript 增量叙事
        // （模型在发起本次工具调用前说的话），再记录工具事件，
        // 使时间线呈现「模型说 → 模型做」的叙事顺序。
        if remote {
            state.record_remote_event(&input, remote_narratives).await;
        } else {
            if input.hook_event_name == "PreToolUse" {
                for narrative in state.collect_narrative_inputs(&input).await {
                    state.record_event(&narrative).await;
                }
            }
            state.record_event(&input).await;
        }
        return Json(HookResponse::continue_for(&input));
    }

    if state.is_shutting_down() {
        tracing::warn!(
            session_id = %input.session_id,
            event = %input.hook_event_name,
            "Server is shutting down; failing open on blocking hook"
        );
        return Json(HookResponse::continue_for(&input));
    }

    let timeout_secs = state.config.wait_timeout_secs;
    let (interaction_id, _event_id, questions, rx) = state.register_blocking_event(&input).await;
    let mut guard = WaiterDropGuard::new(state.clone(), interaction_id.clone());

    tracing::info!(
        session_id = %input.session_id,
        interaction_id = %interaction_id,
        timeout_secs = timeout_secs,
        "Holding HTTP request waiting for user confirmation"
    );

    match tokio::time::timeout(Duration::from_secs(timeout_secs), rx).await {
        Ok(Ok(response)) => {
            guard.disarm();
            let output = HookResponse::for_user_response(&input, &questions, &response);
            tracing::info!(
                session_id = %input.session_id,
                interaction_id = %interaction_id,
                continue_exec = output.is_continue(),
                "User confirmed; resuming hook response"
            );
            Json(output)
        }
        Ok(Err(_)) => {
            // Cancelled (e.g., SessionEnd or manual session deletion)
            guard.disarm();
            tracing::info!(
                session_id = %input.session_id,
                interaction_id = %interaction_id,
                "Waiting interaction cancelled"
            );
            Json(HookResponse::continue_for(&input))
        }
        Err(_) => {
            guard.disarm();
            state
                .mark_interaction_ended(
                    &interaction_id,
                    InteractionStatus::Timeout,
                    &format!("等待用户确认超时 ({} 秒)", timeout_secs),
                )
                .await;
            tracing::warn!(
                session_id = %input.session_id,
                interaction_id = %interaction_id,
                timeout_secs = timeout_secs,
                "Waiting interaction timed out"
            );
            Json(HookResponse::timeout_for(&input, timeout_secs))
        }
    }
}

#[derive(Serialize)]
struct SessionsResponse {
    server_time: u64,
    dim_after_secs: u64,
    expire_after_secs: u64,
    wait_timeout_secs: u64,
    /// 单 Session 事件上限（客户端据其对齐本地 events 数组，防内存无界增长）
    max_events_per_session: usize,
    sessions: Vec<SessionView>,
}

async fn list_sessions_handler(State(state): State<AppState>) -> Json<SessionsResponse> {
    let sessions = state.list_sessions().await;
    Json(SessionsResponse {
        server_time: now_millis(),
        dim_after_secs: state.config.dim_after_secs,
        expire_after_secs: state.config.expire_after_secs,
        wait_timeout_secs: state.config.wait_timeout_secs,
        max_events_per_session: state.config.max_events_per_session,
        sessions,
    })
}

async fn get_session_handler(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<SessionView>, StatusCode> {
    state
        .get_session(&id)
        .await
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

async fn delete_session_handler(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Json<serde_json::Value> {
    let removed = state.delete_session(&id).await;
    Json(serde_json::json!({ "success": removed }))
}

/// 一键清空所有会话（DELETE /api/sessions）。
async fn clear_sessions_handler(State(state): State<AppState>) -> Json<serde_json::Value> {
    let removed = state.clear_sessions().await;
    Json(serde_json::json!({ "success": true, "removed": removed }))
}

async fn handle_pending_respond(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<UserResponsePayload>,
) -> impl IntoResponse {
    match state.resolve_interaction(&id, payload).await {
        Ok(summary) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "interaction_id": id,
                "summary": summary
            })),
        ),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "success": false,
                "error": err
            })),
        ),
    }
}

/// cc-island compatible POST /response endpoint
async fn handle_compat_response(
    State(state): State<AppState>,
    Json(payload): Json<UserResponsePayload>,
) -> impl IntoResponse {
    let Some(id) = payload.popup_id.clone() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "success": false,
                "error": "missing popup_id"
            })),
        );
    };

    match state.resolve_interaction(&id, payload).await {
        Ok(summary) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "success": true,
                "popup_id": id,
                "summary": summary
            })),
        ),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "success": false,
                "error": err
            })),
        ),
    }
}

async fn sse_events_handler(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.subscribe();
    let shutdown_rx = state.subscribe_shutdown();

    let stream = stream::unfold((rx, shutdown_rx, false), |(mut rx, mut shutdown_rx, done)| async move {
        if done {
            return None;
        }
        if *shutdown_rx.borrow() {
            let ev = Event::default()
                .event("shutdown")
                .data(r#"{"type":"shutdown"}"#);
            return Some((Ok(ev), (rx, shutdown_rx, true)));
        }

        loop {
            tokio::select! {
                biased;
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        let ev = Event::default()
                            .event("shutdown")
                            .data(r#"{"type":"shutdown"}"#);
                        return Some((Ok(ev), (rx, shutdown_rx, true)));
                    }
                }
                recv = rx.recv() => {
                    match recv {
                        Ok(payload) => {
                            if let Ok(json) = serde_json::to_string(&payload) {
                                let ev = Event::default().event("message").data(json);
                                return Some((Ok(ev), (rx, shutdown_rx, false)));
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                            tracing::debug!(lagged = n, "SSE subscriber lagged; continuing");
                            continue;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            return None;
                        }
                    }
                }
            }
        }
    });

    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    )
}

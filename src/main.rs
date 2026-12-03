use std::net::SocketAddr;
use std::time::Duration;

use clap::Parser;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tracing_subscriber::EnvFilter;

use codebar::config::ServerConfig;
use codebar::server::build_router;
use codebar::state::AppState;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("codebar=info,tower_http=info")),
        )
        .with_target(false)
        .init();

    let config = ServerConfig::parse();
    let bind_addr = format!("{}:{}", config.host, config.port);
    let addr: SocketAddr = bind_addr.parse()?;

    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!(
                "Failed to bind http://{} ({}). Is another instance already running on port {}?",
                addr,
                e,
                config.port
            );
            return Err(e.into());
        }
    };

    let state = AppState::new(config.clone());
    let reaper_handle = state.spawn_reaper();
    let app = build_router(state.clone());

    tracing::info!(
        "Codebar server listening on http://{} (wait_timeout={}s, dim={}s, expire={}s, shutdown_timeout={}s)",
        addr,
        config.wait_timeout_secs,
        config.dim_after_secs,
        config.expire_after_secs,
        config.shutdown_timeout_secs
    );

    let (shutdown_started_tx, shutdown_started_rx) = oneshot::channel::<()>();
    let shutdown_state = state.clone();
    let drain_timeout_secs = config.shutdown_timeout_secs.max(1);

    let mut server_task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                shutdown_signal().await;
                let released = shutdown_state.begin_shutdown().await;
                tracing::info!(
                    released_waiters = released,
                    drain_timeout_secs = drain_timeout_secs,
                    "Graceful shutdown initiated: closed SSE streams and released blocking waiters"
                );
                let _ = shutdown_started_tx.send(());
            })
            .await
    });

    tokio::select! {
        res = &mut server_task => {
            if let Err(e) = res {
                tracing::error!("Server task panicked: {}", e);
            } else if let Ok(Err(e)) = res {
                tracing::error!("Server error: {}", e);
            }
            let _ = state.begin_shutdown().await;
        }
        _ = shutdown_started_rx => {
            match tokio::time::timeout(Duration::from_secs(drain_timeout_secs), &mut server_task).await {
                Ok(Ok(Ok(()))) => {
                    tracing::info!("All in-flight connections drained cleanly");
                }
                Ok(Ok(Err(e))) => {
                    tracing::error!("Server exited with error during shutdown: {}", e);
                }
                Ok(Err(e)) => {
                    tracing::error!("Server task join error during shutdown: {}", e);
                }
                Err(_) => {
                    tracing::warn!(
                        "Drain timeout ({}s) reached with lingering connections; forcing server exit",
                        drain_timeout_secs
                    );
                    server_task.abort();
                }
            }
        }
    }

    // Wait briefly for reaper task to exit cleanly on shutdown signal
    let _ = tokio::time::timeout(Duration::from_secs(2), reaper_handle).await;
    tracing::info!("Codebar server stopped cleanly");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => tracing::info!("Received SIGINT, starting graceful shutdown..."),
        _ = terminate => tracing::info!("Received SIGTERM, starting graceful shutdown..."),
    }
}

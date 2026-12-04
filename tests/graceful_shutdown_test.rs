use std::time::Duration;

use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use codebar::config::ServerConfig;
use codebar::protocol::HookInput;
use codebar::server::build_router;
use codebar::state::{AppState, InteractionStatus};

#[tokio::test]
async fn test_graceful_shutdown_closes_sse_and_releases_blocking_hook() {
    let config = ServerConfig {
        wait_timeout_secs: 300,
        reaper_interval_secs: 60,
        ..ServerConfig::default()
    };
    let state = AppState::new(config);
    let reaper = state.spawn_reaper();
    let app = build_router(state.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{}", addr);

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let shutdown_state = state.clone();
    let server_handle = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
                let _ = shutdown_state.begin_shutdown().await;
            })
            .await
            .unwrap();
    });

    let client = reqwest::Client::new();

    // 1. Open a live SSE stream (simulating an open browser tab)
    let mut sse_resp = client
        .get(format!("{}/api/events", base))
        .send()
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), 200);

    // 2. Open a live blocking AskUserQuestion /hook request
    let hook_client = client.clone();
    let hook_url = format!("{}/hook", base);
    let hook_task = tokio::spawn(async move {
        hook_client
            .post(&hook_url)
            .json(&json!({
                "session_id": "sess-shutdown",
                "hook_event_name": "PermissionRequest",
                "tool_name": "AskUserQuestion",
                "tool_input": {
                    "questions": [{
                        "header": "确认",
                        "question": "等待服务关闭释放?",
                        "options": [{ "label": "是" }]
                    }]
                }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    // Wait until the blocking waiter is registered
    let mut registered = false;
    for _ in 0..50 {
        let (_, pending) = state.stats().await;
        if pending == 1 {
            registered = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(registered, "blocking waiter should be registered before shutdown");
    assert!(!hook_task.is_finished());

    // 3. Trigger graceful shutdown!
    let _ = shutdown_tx.send(());

    // 4. Blocking /hook must immediately release with fail-open continue=true
    let hook_out = tokio::time::timeout(Duration::from_secs(2), hook_task)
        .await
        .expect("blocking hook should release promptly on shutdown")
        .unwrap();
    assert_eq!(hook_out["continue"], true);

    // 5. SSE stream must receive shutdown frame and terminate cleanly
    let mut saw_shutdown_event = false;
    let sse_done = tokio::time::timeout(Duration::from_secs(2), async {
        while let Ok(Some(bytes)) = sse_resp.chunk().await {
            let text = String::from_utf8_lossy(&bytes);
            if text.contains("shutdown") {
                saw_shutdown_event = true;
            }
        }
    })
    .await;
    assert!(sse_done.is_ok(), "SSE stream should terminate cleanly on shutdown");
    assert!(saw_shutdown_event, "SSE stream should emit a shutdown event before closing");

    // 6. Server & reaper must both exit cleanly without hanging!
    tokio::time::timeout(Duration::from_secs(2), server_handle)
        .await
        .expect("axum server should drain and exit promptly")
        .unwrap();

    tokio::time::timeout(Duration::from_secs(2), reaper)
        .await
        .expect("reaper task should exit cleanly on shutdown")
        .unwrap();

    // Card should be marked cancelled
    let sess = state.get_session("sess-shutdown").await.unwrap();
    let card = sess.events.last().unwrap().interaction.as_ref().unwrap();
    assert_eq!(card.status, InteractionStatus::Cancelled);
}

#[tokio::test]
async fn test_waiter_registration_queued_during_shutdown_fails_open() {
    let state = AppState::new(ServerConfig::default());
    let input: HookInput = serde_json::from_value(json!({
        "session_id": "sess-shutdown-race",
        "hook_event_name": "PermissionRequest",
        "tool_name": "Bash"
    }))
    .unwrap();
    let locked = state.inner.write().await;
    let mut registration = Box::pin(state.register_blocking_event(&input));
    assert!(futures_util::poll!(&mut registration).is_pending());
    let mut shutdown = Box::pin(state.begin_shutdown());
    assert!(futures_util::poll!(&mut shutdown).is_pending());
    assert!(state.is_shutting_down());
    drop(locked);

    let (_, _, _, mut response) = registration.await;
    assert!(matches!(
        response.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    ));
    assert_eq!(shutdown.await, 0);
    assert!(state.get_session("sess-shutdown-race").await.is_none());
}

#[tokio::test]
async fn test_health_returns_503_and_blocking_hook_fails_open_during_shutdown() {
    let state = AppState::new(ServerConfig::default());
    let app = build_router(state.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{}", addr);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();

    // Before shutdown: /health returns 200 ok
    let h1 = client.get(format!("{}/health", base)).send().await.unwrap();
    assert_eq!(h1.status(), 200);
    let b1: Value = h1.json().await.unwrap();
    assert_eq!(b1["status"], "ok");

    // Initiate shutdown state
    state.begin_shutdown().await;

    // During shutdown: /health returns 503 shutting_down
    let h2 = client.get(format!("{}/health", base)).send().await.unwrap();
    assert_eq!(h2.status(), 503);
    let b2: Value = h2.json().await.unwrap();
    assert_eq!(b2["status"], "shutting_down");

    // Newly arriving blocking hook fails open immediately instead of waiting
    let hook_res = tokio::time::timeout(
        Duration::from_secs(2),
        client
            .post(format!("{}/hook", base))
            .json(&json!({
                "session_id": "sess-late",
                "hook_event_name": "PermissionRequest",
                "tool_name": "Bash",
                "tool_input": { "command": "ls" }
            }))
            .send(),
    )
    .await
    .expect("blocking hook should fail open during shutdown")
    .unwrap();
    assert_eq!(hook_res.status(), 200);
    let body: Value = hook_res.json().await.unwrap();
    assert_eq!(body["continue"], true);
}

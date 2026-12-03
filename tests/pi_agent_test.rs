use std::time::Duration;

use serde_json::{json, Value};
use tokio::net::TcpListener;

use codebar::config::ServerConfig;
use codebar::server::build_router;
use codebar::state::{AppState, InteractionStatus, SessionStatus};

async fn spawn_server(config: ServerConfig) -> (String, AppState, tokio::task::JoinHandle<()>) {
    let state = AppState::new(config);
    let reaper = state.spawn_reaper();
    let app = build_router(state.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{}", addr), state, reaper)
}

async fn wait_for_pending(state: &AppState, session_id: &str) -> String {
    for _ in 0..50 {
        if let Some(sess) = state.get_session(session_id).await {
            if let Some(card) = sess
                .events
                .iter()
                .rev()
                .filter_map(|e| e.interaction.as_ref())
                .find(|c| c.status == InteractionStatus::Pending)
            {
                return card.id.clone();
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for pending interaction on {}", session_id);
}

#[tokio::test]
async fn test_pi_native_lifecycle_events_and_agent_type_distinction() {
    let (base, _state, reaper) = spawn_server(ServerConfig::default()).await;
    let client = reqwest::Client::new();

    // 1. Push native Pi Agent snake_case events to /hook (no explicit client field — auto-inferred as pi!)
    let pi_events = vec![
        json!({ "sessionId": "pi-sess-1", "event": "session_start", "cwd": "/srv/pi-app" }),
        json!({ "sessionId": "pi-sess-1", "event": "model_select", "model": "claude-sonnet-4-5" }),
        json!({ "sessionId": "pi-sess-1", "event": "input", "text": "优化边缘采集器内存" }),
        json!({ "sessionId": "pi-sess-1", "event": "agent_start" }),
        json!({ "sessionId": "pi-sess-1", "event": "turn_start", "turnIndex": 0 }),
        json!({
            "sessionId": "pi-sess-1",
            "event": "tool_call",
            "toolName": "bash",
            "toolCallId": "tc-1",
            "input": { "command": "free -h" }
        }),
        json!({
            "sessionId": "pi-sess-1",
            "event": "tool_result",
            "toolName": "bash",
            "toolCallId": "tc-1",
            "isError": false,
            "content": [{ "type": "text", "text": "Mem: 4.0Gi total, 1.2Gi used" }]
        }),
        json!({
            "sessionId": "pi-sess-1",
            "event": "tool_result",
            "toolName": "bash",
            "toolCallId": "tc-2",
            "isError": true,
            "content": [{ "type": "text", "text": "permission denied" }]
        }),
        json!({ "sessionId": "pi-sess-1", "event": "user_bash", "command": "uptime" }),
        json!({ "sessionId": "pi-sess-1", "event": "session_before_compact" }),
        json!({ "sessionId": "pi-sess-1", "event": "session_compact" }),
        json!({ "sessionId": "pi-sess-1", "event": "turn_end", "stopReason": "stop" }),
        json!({ "sessionId": "pi-sess-1", "event": "agent_end", "stopReason": "completed" }),
    ];

    for ev in &pi_events {
        let r = client
            .post(format!("{}/hook", base))
            .json(ev)
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success());
    }

    // 2. Push Claude event to /hook/claude
    let r = client
        .post(format!("{}/hook/claude", base))
        .json(&json!({
            "session_id": "claude-sess-1",
            "hook_event_name": "SessionStart",
            "cwd": "/workspace/claude-app"
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());

    // 3. Push event with X-Codebar-Client header to /hook
    let r = client
        .post(format!("{}/hook", base))
        .header("X-Codebar-Client", "pi-agent")
        .json(&json!({
            "session_id": "pi-hdr-sess",
            "hook_event_name": "CustomPiEvent",
            "cwd": "/workspace/pi-hdr"
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());

    // Verify Pi session metadata & summaries
    let pi_sess: Value = client
        .get(format!("{}/api/sessions/pi-sess-1", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(pi_sess["agent_type"], "pi");
    assert_eq!(pi_sess["client"], "pi-agent");
    assert_eq!(pi_sess["project_name"], "pi-app");
    assert_eq!(pi_sess["status"], "idle");
    let events = pi_sess["events"].as_array().unwrap();
    assert_eq!(events.len(), pi_events.len());
    assert!(events[1]["summary"].as_str().unwrap().contains("claude-sonnet-4-5"));
    assert_eq!(events[2]["summary"], "优化边缘采集器内存");
    assert!(events[5]["summary"].as_str().unwrap().contains("free -h"));
    assert!(events[6]["summary"].as_str().unwrap().contains("Mem: 4.0Gi"));
    assert!(events[7]["summary"].as_str().unwrap().contains("失败"));
    assert_eq!(events[8]["summary"], "! uptime");

    // Verify Claude session is distinctly typed as claude
    let claude_sess: Value = client
        .get(format!("{}/api/sessions/claude-sess-1", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(claude_sess["agent_type"], "claude");
    assert_eq!(claude_sess["client"], "claude-cli");

    // Verify header-tagged session is typed as pi
    let pi_hdr: Value = client
        .get(format!("{}/api/sessions/pi-hdr-sess", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(pi_hdr["agent_type"], "pi");
    assert_eq!(pi_hdr["client"], "pi-agent");

    reaper.abort();
}

#[tokio::test]
async fn test_pi_blocking_ask_user_and_permission_and_shutdown_cancel() {
    let config = ServerConfig {
        wait_timeout_secs: 60,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_server(config).await;
    let client = reqwest::Client::new();

    // 1. Blocking Pi ask_user via /hook/pi
    let hc = client.clone();
    let url = format!("{}/hook/pi", base);
    let ask_task = tokio::spawn(async move {
        hc.post(&url)
            .json(&json!({
                "session_id": "pi-interactive",
                "event": "ask_user",
                "cwd": "/srv/pi-interactive",
                "questions": [
                    {
                        "header": "策略",
                        "question": "选择缓存策略?",
                        "options": [
                            { "label": "LRU" },
                            { "label": "FIFO" }
                        ]
                    }
                ]
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let ask_id = wait_for_pending(&state, "pi-interactive").await;
    assert!(!ask_task.is_finished());

    let res = client
        .post(format!("{}/api/pending/{}/respond", base, ask_id))
        .json(&json!({ "decision": "allow", "answers": [["LRU"]] }))
        .send()
        .await
        .unwrap();
    assert!(res.status().is_success());

    let ask_out = tokio::time::timeout(Duration::from_secs(5), ask_task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ask_out["continue"], true);
    assert_eq!(ask_out["hookSpecificOutput"]["action"], "accept");
    assert_eq!(
        ask_out["hookSpecificOutput"]["content"]["选择缓存策略?"],
        "LRU"
    );

    // 2. Blocking Pi permission_request cancelled by Pi session_shutdown
    let hc2 = client.clone();
    let url2 = format!("{}/hook/pi", base);
    let perm_task = tokio::spawn(async move {
        hc2.post(&url2)
            .json(&json!({
                "session_id": "pi-interactive",
                "event": "permission_request",
                "toolName": "bash",
                "input": { "command": "systemctl restart app" }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let _perm_id = wait_for_pending(&state, "pi-interactive").await;
    assert!(!perm_task.is_finished());

    let shutdown_res = client
        .post(format!("{}/hook/pi", base))
        .json(&json!({
            "session_id": "pi-interactive",
            "event": "session_shutdown"
        }))
        .send()
        .await
        .unwrap();
    assert!(shutdown_res.status().is_success());

    let perm_out = tokio::time::timeout(Duration::from_secs(5), perm_task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(perm_out["continue"], true);

    let sess = state.get_session("pi-interactive").await.unwrap();
    assert_eq!(sess.status, SessionStatus::Ended);
    let perm_card = sess
        .events
        .iter()
        .find(|e| e.hook_event_name == "permission_request")
        .unwrap()
        .interaction
        .as_ref()
        .unwrap();
    assert_eq!(perm_card.status, InteractionStatus::Cancelled);

    reaper.abort();
}

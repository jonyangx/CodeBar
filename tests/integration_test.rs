use std::time::Duration;

use serde_json::json;
use tokio::net::TcpListener;

use codebar::config::ServerConfig;
use codebar::server::build_router;
use codebar::state::{AppState, InteractionStatus, SessionStatus};

async fn spawn_test_server(config: ServerConfig) -> (String, AppState, tokio::task::JoinHandle<()>) {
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

#[tokio::test]
async fn test_non_blocking_events_and_session_view() {
    let (base, _state, reaper) = spawn_test_server(ServerConfig::default()).await;
    let client = reqwest::Client::new();

    // 1. SessionStart
    let res = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": "sess-001",
            "hook_event_name": "SessionStart",
            "cwd": "/home/dev/my-app"
        }))
        .send()
        .await
        .unwrap();
    assert!(res.status().is_success());
    let body: serde_json::Value = res.json().await.unwrap();
    assert_eq!(body["continue"], true);

    // 2. UserPromptSubmit + PreToolUse + PostToolUse
    for payload in [
        json!({
            "session_id": "sess-001",
            "hook_event_name": "UserPromptSubmit",
            "prompt": "帮我查看 Cargo.toml"
        }),
        json!({
            "session_id": "sess-001",
            "hook_event_name": "PreToolUse",
            "tool_name": "Read",
            "tool_input": { "file_path": "/home/dev/my-app/Cargo.toml" }
        }),
        json!({
            "session_id": "sess-001",
            "hook_event_name": "PostToolUse",
            "tool_name": "Read",
            "tool_response": { "output": "[package]\nname = \"my-app\"" }
        }),
    ] {
        let r = client
            .post(format!("{}/hook", base))
            .json(&payload)
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success());
    }

    // Check GET /api/sessions
    let snap: serde_json::Value = client
        .get(format!("{}/api/sessions", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let sessions = snap["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0]["session_id"], "sess-001");
    assert_eq!(sessions[0]["project_name"], "my-app");
    assert_eq!(sessions[0]["is_dimmed"], false);
    assert_eq!(sessions[0]["events"].as_array().unwrap().len(), 4);

    reaper.abort();
}

#[tokio::test]
async fn test_ask_user_question_blocks_until_user_confirms() {
    let config = ServerConfig {
        wait_timeout_secs: 60,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();

    // Spawn blocking AskUserQuestion hook request
    let hook_client = client.clone();
    let hook_url = format!("{}/hook", base);
    let hook_task = tokio::spawn(async move {
        hook_client
            .post(&hook_url)
            .json(&json!({
                "session_id": "sess-ask",
                "hook_event_name": "PermissionRequest",
                "tool_name": "AskUserQuestion",
                "cwd": "/workspace/demo",
                "tool_input": {
                    "questions": [
                        {
                            "header": "框架",
                            "question": "你想使用哪个后端框架?",
                            "multiSelect": false,
                            "options": [
                                { "label": "Axum", "description": "轻量异步 Rust 框架" },
                                { "label": "Actix", "description": "高性能 Actor 框架" }
                            ]
                        }
                    ]
                }
            }))
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap()
    });

    // Wait briefly until the pending interaction appears in state
    let mut interaction_id = None;
    for _ in 0..30 {
        if let Some(sess) = state.get_session("sess-ask").await {
            assert_eq!(sess.status, SessionStatus::WaitingConfirmation);
            if let Some(ev) = sess.events.last() {
                if let Some(card) = &ev.interaction {
                    assert_eq!(card.status, InteractionStatus::Pending);
                    interaction_id = Some(card.id.clone());
                    break;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let interaction_id = interaction_id.expect("pending interaction should be registered");

    // Ensure hook request is still waiting before confirmation
    assert!(!hook_task.is_finished());

    // User submits answer via Web UI endpoint
    let resp = client
        .post(format!("{}/api/pending/{}/respond", base, interaction_id))
        .json(&json!({
            "decision": "allow",
            "answers": [["Axum"]]
        }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());

    // Now the blocked /hook request must complete with updatedInput answers
    let hook_output = tokio::time::timeout(Duration::from_secs(5), hook_task)
        .await
        .expect("hook should resume promptly")
        .unwrap();

    assert_eq!(hook_output["continue"], true);
    assert_eq!(
        hook_output["hookSpecificOutput"]["hookEventName"],
        "PermissionRequest"
    );
    assert_eq!(
        hook_output["hookSpecificOutput"]["decision"]["behavior"],
        "allow"
    );
    assert_eq!(
        hook_output["hookSpecificOutput"]["decision"]["updatedInput"]["answers"]
            ["你想使用哪个后端框架?"],
        "Axum"
    );

    // Card should now be marked resolved
    let sess = state.get_session("sess-ask").await.unwrap();
    let card = sess.events.last().unwrap().interaction.as_ref().unwrap();
    assert_eq!(card.status, InteractionStatus::Resolved);

    reaper.abort();
}

#[tokio::test]
async fn test_permission_request_deny_and_compat_response() {
    let config = ServerConfig {
        wait_timeout_secs: 60,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();

    let hook_client = client.clone();
    let hook_url = format!("{}/hook", base);
    let hook_task = tokio::spawn(async move {
        hook_client
            .post(&hook_url)
            .json(&json!({
                "session_id": "sess-perm",
                "hook_event_name": "PermissionRequest",
                "tool_name": "Bash",
                "tool_input": {
                    "command": "rm -rf /tmp/test",
                    "description": "Delete temp directory"
                }
            }))
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap()
    });

    let mut popup_id = None;
    for _ in 0..30 {
        if let Some(sess) = state.get_session("sess-perm").await {
            if let Some(card) = sess.events.last().and_then(|e| e.interaction.as_ref()) {
                popup_id = Some(card.id.clone());
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let popup_id = popup_id.unwrap();

    // Respond via cc-island compatible POST /response endpoint
    let resp = client
        .post(format!("{}/response", base))
        .json(&json!({
            "popup_id": popup_id,
            "decision": "deny",
            "reason": "危险命令禁止执行"
        }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());

    let output = tokio::time::timeout(Duration::from_secs(5), hook_task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output["continue"], false);
    assert_eq!(
        output["hookSpecificOutput"]["decision"]["behavior"],
        "deny"
    );
    assert_eq!(
        output["hookSpecificOutput"]["decision"]["message"],
        "危险命令禁止执行"
    );

    reaper.abort();
}

#[tokio::test]
async fn test_blocking_timeout() {
    let config = ServerConfig {
        wait_timeout_secs: 1,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();

    let output: serde_json::Value = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": "sess-timeout",
            "hook_event_name": "Elicitation",
            "questions": [
                {
                    "header": "确认",
                    "question": "是否继续发布?",
                    "options": [{ "label": "是" }, { "label": "否" }]
                }
            ]
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(output["continue"], false);
    assert_eq!(output["decision"], "deny");

    let sess = state.get_session("sess-timeout").await.unwrap();
    let card = sess.events.last().unwrap().interaction.as_ref().unwrap();
    assert_eq!(card.status, InteractionStatus::Timeout);

    reaper.abort();
}

#[tokio::test]
async fn test_session_dims_and_expires() {
    // Use short thresholds (1s dim, 2s expire, 1s reaper) to verify the 5m dim / 8m expire lifecycle
    let config = ServerConfig {
        dim_after_secs: 1,
        expire_after_secs: 2,
        reaper_interval_secs: 1,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();

    client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": "sess-age",
            "hook_event_name": "SessionStart",
            "cwd": "/tmp/age-test"
        }))
        .send()
        .await
        .unwrap();

    // Immediately active and not dimmed
    let s0 = state.get_session("sess-age").await.unwrap();
    assert!(!s0.is_dimmed);

    // After ~1.2s -> should be dimmed (Stale)
    tokio::time::sleep(Duration::from_millis(1200)).await;
    state.sweep_sessions().await;
    let s1 = state.get_session("sess-age").await.unwrap();
    assert!(s1.is_dimmed);
    assert_eq!(s1.status, SessionStatus::Stale);

    // After another ~1.1s (total > 2s) -> should be removed completely
    tokio::time::sleep(Duration::from_millis(1100)).await;
    state.sweep_sessions().await;
    assert!(state.get_session("sess-age").await.is_none());

    reaper.abort();
}

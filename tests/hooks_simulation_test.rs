use std::time::Duration;

use serde_json::{json, Value};
use tokio::net::TcpListener;

use codebar::config::ServerConfig;
use codebar::server::build_router;
use codebar::state::{AppState, InteractionKind, InteractionStatus, SessionStatus};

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

async fn wait_for_pending_interaction(state: &AppState, session_id: &str) -> String {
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
    panic!(
        "timed out waiting for pending interaction on session {}",
        session_id
    );
}

#[tokio::test]
async fn test_all_13_cc_island_hooks_and_endpoint_aliases() {
    let config = ServerConfig {
        wait_timeout_secs: 60,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();
    let session_id = "sess-all-13";

    // 1. SessionStart -> /hook
    let r = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": session_id,
            "hook_event_name": "SessionStart",
            "cwd": "/workspace/codebar-demo",
            "transcript_path": "/tmp/transcript.jsonl"
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["continue"], true);
    assert_eq!(
        state.get_session(session_id).await.unwrap().status,
        SessionStatus::Active
    );

    // 2. UserPromptSubmit -> /hooks alias
    let r = client
        .post(format!("{}/hooks", base))
        .json(&json!({
            "session_id": session_id,
            "hook_event_name": "UserPromptSubmit",
            "prompt": "Run tests and check build output"
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    assert_eq!(r.json::<Value>().await.unwrap()["continue"], true);
    assert_eq!(
        state.get_session(session_id).await.unwrap().status,
        SessionStatus::Working
    );

    // 3. PreToolUse -> /api/hook alias
    let r = client
        .post(format!("{}/api/hook", base))
        .json(&json!({
            "session_id": session_id,
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "tool_input": { "command": "cargo test" }
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    assert_eq!(r.json::<Value>().await.unwrap()["continue"], true);
    let sess = state.get_session(session_id).await.unwrap();
    assert_eq!(sess.status, SessionStatus::Working);
    assert_eq!(sess.current_tool.as_deref(), Some("Bash"));

    // 4. PermissionRequest -> /hook (blocking, resolved with allow)
    let perm_client = client.clone();
    let perm_url = format!("{}/hook", base);
    let perm_task = tokio::spawn(async move {
        perm_client
            .post(&perm_url)
            .json(&json!({
                "session_id": session_id,
                "hook_event_name": "PermissionRequest",
                "tool_name": "Bash",
                "tool_input": {
                    "command": "cargo test --all",
                    "description": "Execute full test suite"
                }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let perm_id = wait_for_pending_interaction(&state, session_id).await;
    assert!(!perm_task.is_finished());
    assert_eq!(
        state.get_session(session_id).await.unwrap().status,
        SessionStatus::WaitingConfirmation
    );

    let respond = client
        .post(format!("{}/api/pending/{}/respond", base, perm_id))
        .json(&json!({ "decision": "allow" }))
        .send()
        .await
        .unwrap();
    assert!(respond.status().is_success());

    let perm_out = tokio::time::timeout(Duration::from_secs(5), perm_task)
        .await
        .expect("PermissionRequest should unblock promptly")
        .unwrap();
    assert_eq!(perm_out["continue"], true);
    assert_eq!(
        perm_out["hookSpecificOutput"]["hookEventName"],
        "PermissionRequest"
    );
    assert_eq!(
        perm_out["hookSpecificOutput"]["decision"]["behavior"],
        "allow"
    );

    // 5..13: remaining 9 non-blocking hooks rotating across /hook, /hooks, /api/hook
    let remaining_hooks: Vec<(&str, Value)> = vec![
        (
            "/hook",
            json!({
                "session_id": session_id,
                "hook_event_name": "PostToolUse",
                "tool_name": "Bash",
                "tool_response": { "output": "test result: ok. 12 passed" }
            }),
        ),
        (
            "/hooks",
            json!({
                "session_id": session_id,
                "hook_event_name": "PostToolUseFailure",
                "tool_name": "Edit",
                "error": "old_string not found in file"
            }),
        ),
        (
            "/api/hook",
            json!({
                "session_id": session_id,
                "hook_event_name": "Notification",
                "notification_data": {
                    "message": "Background build completed",
                    "type": "info"
                }
            }),
        ),
        (
            "/hook",
            json!({
                "session_id": session_id,
                "hook_event_name": "PreCompact"
            }),
        ),
        (
            "/hooks",
            json!({
                "session_id": session_id,
                "hook_event_name": "PostCompact"
            }),
        ),
        (
            "/api/hook",
            json!({
                "session_id": session_id,
                "hook_event_name": "SubagentStart",
                "subagent_type": "Explore"
            }),
        ),
        (
            "/hook",
            json!({
                "session_id": session_id,
                "hook_event_name": "SubagentStop",
                "subagent_type": "Explore"
            }),
        ),
        (
            "/hooks",
            json!({
                "session_id": session_id,
                "hook_event_name": "Stop",
                "stop_reason": "end_turn",
                "message_count": 6
            }),
        ),
        (
            "/api/hook",
            json!({
                "session_id": session_id,
                "hook_event_name": "SessionEnd"
            }),
        ),
    ];

    for (path, payload) in remaining_hooks {
        let r = client
            .post(format!("{}{}", base, path))
            .json(&payload)
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success(), "POST {} failed", path);
        let body: Value = r.json().await.unwrap();
        assert_eq!(body["continue"], true);
    }

    // Verify full session timeline via GET /api/sessions/:id
    let sess_view: Value = client
        .get(format!("{}/api/sessions/{}", base, session_id))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(sess_view["session_id"], session_id);
    assert_eq!(sess_view["project_name"], "codebar-demo");
    assert_eq!(sess_view["client"], "claude-cli");
    assert_eq!(sess_view["status"], "ended");
    assert_eq!(sess_view["pending_count"], 0);

    let events = sess_view["events"].as_array().unwrap();
    let names: Vec<&str> = events
        .iter()
        .map(|e| e["hook_event_name"].as_str().unwrap())
        .collect();

    assert_eq!(
        names,
        vec![
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PermissionRequest",
            "PostToolUse",
            "PostToolUseFailure",
            "Notification",
            "PreCompact",
            "PostCompact",
            "SubagentStart",
            "SubagentStop",
            "Stop",
            "SessionEnd",
        ]
    );
    assert_eq!(events[3]["interaction"]["status"], "resolved");

    reaper.abort();
}

#[tokio::test]
async fn test_multi_session_isolation_claude_and_pi_agent() {
    let config = ServerConfig {
        wait_timeout_secs: 60,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();

    // Interleave events for sess-claude-a and sess-pi-b (using "client": "pi-agent" and "event" alias)
    let interleaved = vec![
        json!({
            "session_id": "sess-claude-a",
            "hook_event_name": "SessionStart",
            "cwd": "/repo/frontend-app",
            "permission_mode": "default"
        }),
        json!({
            "session_id": "sess-pi-b",
            "event": "SessionStart",
            "client": "pi-agent",
            "cwd": "/repo/backend-api"
        }),
        json!({
            "session_id": "sess-pi-b",
            "event": "UserPromptSubmit",
            "client": "pi-agent",
            "prompt": "Optimize SQL queries"
        }),
        json!({
            "session_id": "sess-claude-a",
            "hook_event_name": "UserPromptSubmit",
            "prompt": "Refactor React sidebar"
        }),
        json!({
            "session_id": "sess-claude-a",
            "hook_event_name": "PreToolUse",
            "tool_name": "Read",
            "tool_input": { "file_path": "/repo/frontend-app/src/Sidebar.tsx" }
        }),
        json!({
            "session_id": "sess-pi-b",
            "event": "PreToolUse",
            "client": "pi-agent",
            "tool_name": "Grep",
            "tool_input": { "pattern": "SELECT \\* FROM" }
        }),
        json!({
            "session_id": "sess-pi-b",
            "event": "PostToolUse",
            "client": "pi-agent",
            "tool_name": "Grep",
            "tool_response": { "output": "queries.sql:42" }
        }),
        json!({
            "session_id": "sess-claude-a",
            "hook_event_name": "PostToolUse",
            "tool_name": "Read",
            "tool_response": { "output": "export function Sidebar() {}" }
        }),
    ];

    for payload in interleaved {
        let r = client
            .post(format!("{}/hook", base))
            .json(&payload)
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success());
    }

    // Hold a blocking PermissionRequest on sess-claude-a while sess-pi-b finishes with Stop
    let hook_client = client.clone();
    let hook_url = format!("{}/hook", base);
    let claude_perm_task = tokio::spawn(async move {
        hook_client
            .post(&hook_url)
            .json(&json!({
                "session_id": "sess-claude-a",
                "hook_event_name": "PermissionRequest",
                "tool_name": "Edit",
                "tool_input": { "file_path": "/repo/frontend-app/src/Sidebar.tsx" }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let perm_id = wait_for_pending_interaction(&state, "sess-claude-a").await;

    // Post Stop on sess-pi-b while sess-claude-a is still blocked
    let r = client
        .post(format!("{}/hooks", base))
        .json(&json!({
            "session_id": "sess-pi-b",
            "event": "Stop",
            "client": "pi-agent",
            "stop_reason": "end_turn",
            "message_count": 3
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());

    // Verify GET /api/sessions lists both sessions independently
    let list_res: Value = client
        .get(format!("{}/api/sessions", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sessions = list_res["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2);

    // Verify GET /api/sessions/sess-claude-a
    let sess_a: Value = client
        .get(format!("{}/api/sessions/sess-claude-a", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sess_a["session_id"], "sess-claude-a");
    assert_eq!(sess_a["client"], "claude-cli");
    assert_eq!(sess_a["project_name"], "frontend-app");
    assert_eq!(sess_a["status"], "waiting_confirmation");
    assert_eq!(sess_a["pending_count"], 1);
    let events_a = sess_a["events"].as_array().unwrap();
    assert_eq!(events_a.len(), 5);
    assert!(events_a.iter().all(|e| e["session_id"] == "sess-claude-a"));
    let names_a: Vec<&str> = events_a
        .iter()
        .map(|e| e["hook_event_name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names_a,
        vec![
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PermissionRequest",
        ]
    );

    // Verify GET /api/sessions/sess-pi-b
    let sess_b: Value = client
        .get(format!("{}/api/sessions/sess-pi-b", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sess_b["session_id"], "sess-pi-b");
    assert_eq!(sess_b["client"], "pi-agent");
    assert_eq!(sess_b["project_name"], "backend-api");
    assert_eq!(sess_b["status"], "idle");
    assert_eq!(sess_b["pending_count"], 0);
    let events_b = sess_b["events"].as_array().unwrap();
    assert_eq!(events_b.len(), 5);
    assert!(events_b.iter().all(|e| e["session_id"] == "sess-pi-b"));
    let names_b: Vec<&str> = events_b
        .iter()
        .map(|e| e["hook_event_name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names_b,
        vec![
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "Stop",
        ]
    );

    // Missing session returns 404
    let missing = client
        .get(format!("{}/api/sessions/nonexistent-sess", base))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), reqwest::StatusCode::NOT_FOUND);

    // Cleanly resolve pending interaction on sess-claude-a
    let resp = client
        .post(format!("{}/api/pending/{}/respond", base, perm_id))
        .json(&json!({ "decision": "allow" }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    let perm_out = tokio::time::timeout(Duration::from_secs(5), claude_perm_task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(perm_out["continue"], true);

    reaper.abort();
}

#[tokio::test]
async fn test_ask_user_question_multi_question_single_and_multi_select() {
    let config = ServerConfig {
        wait_timeout_secs: 60,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();

    let q1_text = "选择目标部署环境?";
    let q2_text = "需要启用哪些可观测性模块?";

    let hook_client = client.clone();
    let hook_url = format!("{}/hook", base);
    let hook_task = tokio::spawn(async move {
        hook_client
            .post(&hook_url)
            .json(&json!({
                "session_id": "sess-multi-ask",
                "hook_event_name": "PermissionRequest",
                "tool_name": "AskUserQuestion",
                "cwd": "/workspace/cloud-deploy",
                "tool_input": {
                    "questions": [
                        {
                            "header": "部署环境",
                            "question": q1_text,
                            "multiSelect": false,
                            "options": [
                                { "label": "Staging", "description": "预发环境" },
                                { "label": "Production", "description": "生产环境" }
                            ]
                        },
                        {
                            "header": "可观测性",
                            "question": q2_text,
                            "multiSelect": true,
                            "options": [
                                { "label": "Metrics", "description": "Prometheus 指标" },
                                { "label": "Tracing", "description": "OpenTelemetry 追踪" },
                                { "label": "AuditLog", "description": "审计日志" }
                            ]
                        }
                    ]
                }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let interaction_id = wait_for_pending_interaction(&state, "sess-multi-ask").await;

    // Confirm HTTP request stays blocked before user responds
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(!hook_task.is_finished());

    // Inspect pending card via state & HTTP API
    let sess = state.get_session("sess-multi-ask").await.unwrap();
    assert_eq!(sess.status, SessionStatus::WaitingConfirmation);
    assert_eq!(sess.pending_count, 1);
    let card = sess.events.last().unwrap().interaction.as_ref().unwrap();
    assert_eq!(card.kind, InteractionKind::Ask);
    assert_eq!(card.status, InteractionStatus::Pending);
    assert_eq!(card.questions.len(), 2);
    assert!(!card.questions[0].multi_select);
    assert!(card.questions[1].multi_select);

    // Submit answers: single-select for Q1, multi-select (2 items) for Q2
    let respond_res = client
        .post(format!("{}/api/pending/{}/respond", base, interaction_id))
        .json(&json!({
            "decision": "allow",
            "answers": [
                ["Production"],
                ["Metrics", "Tracing"]
            ]
        }))
        .send()
        .await
        .unwrap();
    assert!(respond_res.status().is_success());

    let output = tokio::time::timeout(Duration::from_secs(5), hook_task)
        .await
        .expect("AskUserQuestion should unblock after user responds")
        .unwrap();

    // Verify exact camelCase HookOutput structure
    assert_eq!(output["continue"], true);
    assert!(output.get("hook_specific_output").is_none());
    let hso = output
        .get("hookSpecificOutput")
        .expect("expected camelCase hookSpecificOutput");
    assert_eq!(hso["hookEventName"], "PermissionRequest");
    assert!(hso.get("hook_event_name").is_none());

    let decision = hso.get("decision").expect("expected decision object");
    assert_eq!(decision["behavior"], "allow");
    assert!(decision.get("updated_input").is_none());

    let updated_input = decision
        .get("updatedInput")
        .expect("expected camelCase updatedInput");
    assert_eq!(updated_input["questions"].as_array().unwrap().len(), 2);
    assert_eq!(updated_input["answers"][q1_text], "Production");
    assert_eq!(
        updated_input["answers"][q2_text],
        json!(["Metrics", "Tracing"])
    );

    // Card should now be resolved
    let updated_sess = state.get_session("sess-multi-ask").await.unwrap();
    assert_eq!(updated_sess.pending_count, 0);
    let updated_card = updated_sess
        .events
        .last()
        .unwrap()
        .interaction
        .as_ref()
        .unwrap();
    assert_eq!(updated_card.status, InteractionStatus::Resolved);
    assert!(updated_card.resolved_at.is_some());

    reaper.abort();
}

#[tokio::test]
async fn test_notification_plain_vs_ask_blocking() {
    let config = ServerConfig {
        wait_timeout_secs: 60,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();

    // 1. Plain Notification -> non-blocking, returns immediately
    let plain_res = tokio::time::timeout(
        Duration::from_secs(2),
        client
            .post(format!("{}/hook", base))
            .json(&json!({
                "session_id": "sess-notif",
                "hook_event_name": "Notification",
                "notification_data": {
                    "message": "Lint check passed with 0 warnings",
                    "type": "info"
                }
            }))
            .send(),
    )
    .await
    .expect("plain Notification must not block")
    .unwrap();
    assert!(plain_res.status().is_success());
    let plain_body: Value = plain_res.json().await.unwrap();
    assert_eq!(plain_body["continue"], true);

    let sess_after_plain = state.get_session("sess-notif").await.unwrap();
    assert_eq!(sess_after_plain.pending_count, 0);
    assert!(sess_after_plain.events[0].interaction.is_none());

    // 2. Notification with notification_data.type == "ask" -> blocks until user answers
    let ask_client = client.clone();
    let ask_url = format!("{}/hook", base);
    let ask_task = tokio::spawn(async move {
        ask_client
            .post(&ask_url)
            .json(&json!({
                "session_id": "sess-notif",
                "hook_event_name": "Notification",
                "notification_data": {
                    "message": "是否立即合并分支到 main?",
                    "type": "ask",
                    "options": ["立即合并", "暂不合并"]
                }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let ask_id = wait_for_pending_interaction(&state, "sess-notif").await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(!ask_task.is_finished());

    let sess_waiting = state.get_session("sess-notif").await.unwrap();
    assert_eq!(sess_waiting.status, SessionStatus::WaitingConfirmation);
    assert_eq!(sess_waiting.pending_count, 1);
    let card = sess_waiting.events[1].interaction.as_ref().unwrap();
    assert_eq!(card.kind, InteractionKind::Ask);
    assert_eq!(card.status, InteractionStatus::Pending);
    assert_eq!(card.questions.len(), 1);
    assert_eq!(card.questions[0].question, "是否立即合并分支到 main?");
    assert_eq!(card.questions[0].options.len(), 2);

    // User answers the ask Notification
    let resp = client
        .post(format!("{}/api/pending/{}/respond", base, ask_id))
        .json(&json!({
            "decision": "allow",
            "answers": [["立即合并"]]
        }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());

    let ask_out = tokio::time::timeout(Duration::from_secs(5), ask_task)
        .await
        .expect("ask Notification should unblock after user answers")
        .unwrap();
    assert_eq!(ask_out["continue"], false);
    assert_eq!(ask_out["decision"], "block");
    assert_eq!(
        ask_out["hookSpecificOutput"]["hookEventName"],
        "Notification"
    );
    let additional_ctx = ask_out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .expect("additionalContext should contain user answer");
    assert!(additional_ctx.contains("立即合并"));

    let sess_done = state.get_session("sess-notif").await.unwrap();
    assert_eq!(sess_done.pending_count, 0);
    assert_eq!(
        sess_done.events[1].interaction.as_ref().unwrap().status,
        InteractionStatus::Resolved
    );

    reaper.abort();
}

#[tokio::test]
async fn test_session_end_cancels_pending_permission_request() {
    let config = ServerConfig {
        wait_timeout_secs: 60,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();
    let session_id = "sess-cancel-on-end";

    // Start a blocking PermissionRequest
    let hook_client = client.clone();
    let hook_url = format!("{}/hook", base);
    let perm_task = tokio::spawn(async move {
        hook_client
            .post(&hook_url)
            .json(&json!({
                "session_id": session_id,
                "hook_event_name": "PermissionRequest",
                "tool_name": "Bash",
                "tool_input": { "command": "git push --force" }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let _interaction_id = wait_for_pending_interaction(&state, session_id).await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(!perm_task.is_finished());

    // Send SessionEnd while PermissionRequest is still pending
    let end_res = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": session_id,
            "hook_event_name": "SessionEnd"
        }))
        .send()
        .await
        .unwrap();
    assert!(end_res.status().is_success());
    assert_eq!(end_res.json::<Value>().await.unwrap()["continue"], true);

    // Waiting PermissionRequest HTTP call must unblock cleanly
    let perm_out = tokio::time::timeout(Duration::from_secs(5), perm_task)
        .await
        .expect("PermissionRequest should unblock cleanly on SessionEnd")
        .unwrap();
    assert_eq!(perm_out["continue"], true);

    // Verify session and card transitioned to ended / cancelled
    let sess_view: Value = client
        .get(format!("{}/api/sessions/{}", base, session_id))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sess_view["status"], "ended");
    assert_eq!(sess_view["pending_count"], 0);

    let events = sess_view["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["hook_event_name"], "PermissionRequest");
    assert_eq!(events[0]["interaction"]["status"], "cancelled");
    assert!(events[0]["interaction"]["resolved_at"].is_number());
    assert_eq!(events[0]["interaction"]["response_summary"], "会话已结束");
    assert_eq!(events[1]["hook_event_name"], "SessionEnd");

    // Health pending counter should be back to 0
    let health: Value = client
        .get(format!("{}/health", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["pending"], 0);

    reaper.abort();
}

#[tokio::test]
async fn test_pi_agent_custom_blocking_event() {
    let config = ServerConfig {
        wait_timeout_secs: 60,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();
    let session_id = "sess-pi-blocking";

    // Case 1: Custom Pi Agent CLI event with blocking: true -> allowed
    let hook_client = client.clone();
    let hook_url = format!("{}/api/hook", base);
    let allow_task = tokio::spawn(async move {
        hook_client
            .post(&hook_url)
            .json(&json!({
                "session_id": session_id,
                "event": "CustomDeployApproval",
                "client": "pi-agent",
                "blocking": true,
                "tool_name": "deploy_release",
                "message": "Deploy release v2.4.0 to production cluster?",
                "cwd": "/srv/pi-deployer"
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let allow_id = wait_for_pending_interaction(&state, session_id).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(!allow_task.is_finished());

    let sess = state.get_session(session_id).await.unwrap();
    assert_eq!(sess.client, "pi-agent");
    assert_eq!(sess.status, SessionStatus::WaitingConfirmation);
    let card = sess.events.last().unwrap().interaction.as_ref().unwrap();
    assert_eq!(card.kind, InteractionKind::Permission);
    assert_eq!(card.status, InteractionStatus::Pending);

    let resp = client
        .post(format!("{}/api/pending/{}/respond", base, allow_id))
        .json(&json!({
            "decision": "allow",
            "reason": "Release checklist verified"
        }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());

    let allow_out = tokio::time::timeout(Duration::from_secs(5), allow_task)
        .await
        .expect("custom blocking Pi Agent event should unblock on allow")
        .unwrap();
    assert_eq!(allow_out["continue"], true);
    assert_eq!(allow_out["decision"], "allow");
    assert_eq!(allow_out["reason"], "Release checklist verified");
    assert_eq!(
        allow_out["hookSpecificOutput"]["hookEventName"],
        "CustomDeployApproval"
    );
    assert_eq!(allow_out["hookSpecificOutput"]["permissionDecision"], "allow");
    assert_eq!(
        allow_out["hookSpecificOutput"]["permissionDecisionReason"],
        "Release checklist verified"
    );

    // Case 2: Custom Pi Agent CLI event with blocking: true -> denied
    let deny_client = client.clone();
    let deny_url = format!("{}/hooks", base);
    let deny_task = tokio::spawn(async move {
        deny_client
            .post(&deny_url)
            .json(&json!({
                "session_id": session_id,
                "event": "CustomSchemaMigration",
                "client": "pi-agent",
                "blocking": true,
                "tool_name": "migrate_db",
                "message": "Drop legacy_users table?"
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let deny_id = wait_for_pending_interaction(&state, session_id).await;
    assert!(!deny_task.is_finished());

    let resp = client
        .post(format!("{}/api/pending/{}/respond", base, deny_id))
        .json(&json!({
            "decision": "deny",
            "reason": "Backup not completed"
        }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());

    let deny_out = tokio::time::timeout(Duration::from_secs(5), deny_task)
        .await
        .expect("custom blocking Pi Agent event should unblock on deny")
        .unwrap();
    assert_eq!(deny_out["continue"], false);
    assert_eq!(deny_out["decision"], "deny");
    assert_eq!(
        deny_out["hookSpecificOutput"]["hookEventName"],
        "CustomSchemaMigration"
    );
    assert_eq!(deny_out["hookSpecificOutput"]["permissionDecision"], "deny");
    assert_eq!(
        deny_out["hookSpecificOutput"]["permissionDecisionReason"],
        "Backup not completed"
    );

    reaper.abort();
}

#[tokio::test]
async fn test_sse_events_stream_receives_session_updated_and_event_added() {
    let (base, _state, reaper) = spawn_test_server(ServerConfig::default()).await;
    let client = reqwest::Client::new();

    // Open SSE stream before posting hooks so subscriber is already registered
    let mut sse_resp = client
        .get(format!("{}/api/events", base))
        .send()
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), reqwest::StatusCode::OK);
    let content_type = sse_resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.contains("text/event-stream"),
        "expected text/event-stream, got {}",
        content_type
    );

    // Post first event for a new session -> emits session_updated
    let r1 = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": "sess-sse",
            "hook_event_name": "SessionStart",
            "cwd": "/workspace/sse-demo"
        }))
        .send()
        .await
        .unwrap();
    assert!(r1.status().is_success());

    // Post second event for the same session -> emits event_added
    let r2 = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": "sess-sse",
            "hook_event_name": "PreToolUse",
            "tool_name": "Read",
            "tool_input": { "file_path": "/workspace/sse-demo/README.md" }
        }))
        .send()
        .await
        .unwrap();
    assert!(r2.status().is_success());

    let mut received: Vec<Value> = Vec::new();
    let mut line_buf = String::new();

    let collect_result = tokio::time::timeout(Duration::from_secs(5), async {
        while received.len() < 2 {
            let Some(chunk) = sse_resp.chunk().await.unwrap() else {
                break;
            };
            line_buf.push_str(&String::from_utf8_lossy(&chunk));

            while let Some(newline_pos) = line_buf.find('\n') {
                let line = line_buf[..newline_pos].trim_end_matches('\r').to_string();
                line_buf.drain(..=newline_pos);

                if let Some(data_str) = line.strip_prefix("data:") {
                    let trimmed = data_str.trim();
                    if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                        received.push(parsed);
                    }
                }
            }
        }
    })
    .await;

    assert!(
        collect_result.is_ok(),
        "timed out waiting for SSE frames; received so far: {:?}",
        received
    );

    let session_updated = received
        .iter()
        .find(|m| m["type"] == "session_updated")
        .expect("should receive session_updated SSE frame");
    assert_eq!(session_updated["session"]["session_id"], "sess-sse");
    assert_eq!(session_updated["session"]["project_name"], "sse-demo");

    let event_added = received
        .iter()
        .find(|m| m["type"] == "event_added")
        .expect("should receive event_added SSE frame");
    assert_eq!(event_added["session_id"], "sess-sse");
    assert_eq!(event_added["event"]["hook_event_name"], "PreToolUse");
    assert_eq!(event_added["event"]["tool_name"], "Read");
    assert_eq!(event_added["session_status"], "working");

    reaper.abort();
}

#[tokio::test]
async fn test_root_html_and_health_counters() {
    let config = ServerConfig {
        port: 17527,
        wait_timeout_secs: 180,
        dim_after_secs: 240,
        expire_after_secs: 420,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_test_server(config).await;
    let client = reqwest::Client::new();

    // 1. Verify GET / serves HTML containing Codebar UI
    let index_res = client.get(format!("{}/", base)).send().await.unwrap();
    assert_eq!(index_res.status(), reqwest::StatusCode::OK);
    let content_type = index_res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.contains("text/html"),
        "expected text/html, got {}",
        content_type
    );
    let html = index_res.text().await.unwrap();
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("Codebar · Agent Hook Console"));
    // 构建链迁移（BRD-002）: 产物为 Vite 单文件（函数名已压缩），
    // 断言改为产物中必然保留的稳定字面量: 数据流端点与时间线容器。
    assert!(html.contains("/api/events"));
    assert!(html.contains("/api/sessions"));
    assert!(html.contains("id=\"timeline\""));

    // 2. Verify initial GET /health counters and config reflection
    let h0: Value = client
        .get(format!("{}/health", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(h0["status"], "ok");
    assert_eq!(h0["sessions"], 0);
    assert_eq!(h0["pending"], 0);
    assert_eq!(h0["port"], 17527);
    assert_eq!(h0["wait_timeout_secs"], 180);
    assert_eq!(h0["dim_after_secs"], 240);
    assert_eq!(h0["expire_after_secs"], 420);

    // 3. Create 1 non-blocking session and 1 blocking session -> sessions: 2, pending: 1
    client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": "sess-health-1",
            "hook_event_name": "SessionStart",
            "cwd": "/tmp/h1"
        }))
        .send()
        .await
        .unwrap();

    let hook_client = client.clone();
    let hook_url = format!("{}/hook", base);
    let perm_task = tokio::spawn(async move {
        hook_client
            .post(&hook_url)
            .json(&json!({
                "session_id": "sess-health-2",
                "hook_event_name": "PermissionRequest",
                "tool_name": "Write",
                "tool_input": { "file_path": "/tmp/h2/out.txt" }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let perm_id = wait_for_pending_interaction(&state, "sess-health-2").await;

    let h1: Value = client
        .get(format!("{}/health", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(h1["status"], "ok");
    assert_eq!(h1["sessions"], 2);
    assert_eq!(h1["pending"], 1);

    // 4. Resolve pending interaction -> sessions: 2, pending: 0
    let resp = client
        .post(format!("{}/api/pending/{}/respond", base, perm_id))
        .json(&json!({ "decision": "allow" }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    let _ = tokio::time::timeout(Duration::from_secs(5), perm_task)
        .await
        .unwrap()
        .unwrap();

    let h2: Value = client
        .get(format!("{}/health", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(h2["sessions"], 2);
    assert_eq!(h2["pending"], 0);

    // 5. Delete one session -> sessions: 1, pending: 0
    let del: Value = client
        .delete(format!("{}/api/sessions/sess-health-1", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del["success"], true);

    let h3: Value = client
        .get(format!("{}/health", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(h3["sessions"], 1);
    assert_eq!(h3["pending"], 0);

    // 6. One-click clear all sessions -> sessions: 0, pending: 0
    let clear: Value = client
        .delete(format!("{}/api/sessions", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(clear["success"], true);
    assert_eq!(clear["removed"], 1);

    let h4: Value = client
        .get(format!("{}/health", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(h4["sessions"], 0);
    assert_eq!(h4["pending"], 0);

    // 再清一次：空状态返回 removed=0
    let clear_again: Value = client
        .delete(format!("{}/api/sessions", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(clear_again["removed"], 0);

    reaper.abort();
}

// ============================================================================
// 优先级 1/2/3 端到端: transcript 叙事流 + Pre/Post 配对字段 + Stop 结论
// ============================================================================

#[tokio::test]
async fn test_transcript_narrative_pairing_and_stop_conclusion() {
    let (base, state, _reaper) = spawn_test_server(ServerConfig::default()).await;
    let client = reqwest::Client::new();
    let session_id = "sess-tail-e2e";

    // 构造临时 transcript 文件（格式参照本地 ~/.claude/projects/*.jsonl 实测结构）
    let transcript = std::env::temp_dir().join(format!("codebar-test-{}.jsonl", uuid::Uuid::new_v4()));
    let narrative_line = r#"{"type":"assistant","uuid":"n1","isSidechain":false,"message":{"role":"assistant","content":[{"type":"text","text":"我先检查服务端入口，再补充叙事事件测试。"}]}}"#;
    std::fs::write(&transcript, format!("{}\n", narrative_line)).expect("write transcript");
    let transcript_path = transcript.to_string_lossy().to_string();

    // 1) PreToolUse（携带 transcript_path + tool_use_id）→ 叙事应先行入列
    client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": session_id,
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "tool_use_id": "toolu_e2e_01",
            "transcript_path": transcript_path,
            "tool_input": { "command": "cargo test" }
        }))
        .send()
        .await
        .expect("send PreToolUse");

    // 2) PostToolUse（同 tool_use_id）
    client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": session_id,
            "hook_event_name": "PostToolUse",
            "tool_name": "Bash",
            "tool_use_id": "toolu_e2e_01",
            "tool_response": { "stdout": "test result: ok. 20 passed" }
        }))
        .send()
        .await
        .expect("send PostToolUse");

    // 3) Stop（last_assistant_message 结论）
    client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": session_id,
            "hook_event_name": "Stop",
            "stop_reason": "end_turn",
            "last_assistant_message": "端到端验证完成，共 2 项断言。"
        }))
        .send()
        .await
        .expect("send Stop");

    let sess = state.get_session(session_id).await.expect("session exists");
    let names: Vec<&str> = sess.events.iter().map(|e| e.hook_event_name.as_str()).collect();

    // 叙事事件先于工具事件（「模型说 → 模型做」顺序）
    assert_eq!(
        names,
        vec!["AssistantNarrative", "PreToolUse", "PostToolUse", "Stop"],
        "event sequence mismatch: {names:?}"
    );
    let narrative = &sess.events[0];
    assert!(
        narrative.summary.contains("叙事事件测试"),
        "narrative summary should carry text, got: {}",
        narrative.summary
    );
    assert!(narrative.assistant_message.is_some());

    // Pre/Post 携带配对键；Stop 携带结论文本
    assert_eq!(sess.events[1].tool_use_id.as_deref(), Some("toolu_e2e_01"));
    assert_eq!(sess.events[2].tool_use_id.as_deref(), Some("toolu_e2e_01"));
    assert_eq!(
        sess.events[3].assistant_message.as_deref(),
        Some("端到端验证完成，共 2 项断言。")
    );

    // 4) 增量语义：再次 PreToolUse 且 transcript 无新内容 → 不产生重复叙事
    client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": session_id,
            "hook_event_name": "PreToolUse",
            "tool_name": "Read",
            "tool_use_id": "toolu_e2e_02",
            "transcript_path": transcript_path,
            "tool_input": { "file_path": "/tmp/x.rs" }
        }))
        .send()
        .await
        .expect("send second PreToolUse");

    // 5) transcript 追加新叙事 → 只消费新增行
    let narrative_line2 = r#"{"type":"assistant","uuid":"n2","message":{"role":"assistant","content":[{"type":"text","text":"增量叙事第二条。"}]}}"#;
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().append(true).open(&transcript).expect("open transcript");
    writeln!(f, "{}", narrative_line2).expect("append");
    drop(f);

    client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": session_id,
            "hook_event_name": "PreToolUse",
            "tool_name": "Edit",
            "tool_use_id": "toolu_e2e_03",
            "transcript_path": transcript_path,
            "tool_input": { "file_path": "/tmp/x.rs" }
        }))
        .send()
        .await
        .expect("send third PreToolUse");

    let sess = state.get_session(session_id).await.expect("session exists");
    let narratives: Vec<_> = sess
        .events
        .iter()
        .filter(|e| e.hook_event_name == "AssistantNarrative")
        .collect();
    // 第二次 Pre 无新内容（不重复消费 n1），第三次 Pre 只消费 n2
    assert_eq!(narratives.len(), 2, "should have exactly 2 narrative events");
    assert!(
        narratives[1].summary.contains("增量叙事第二条"),
        "second narrative should be the newly appended line, got: {}",
        narratives[1].summary
    );

    let _ = std::fs::remove_file(&transcript);
}

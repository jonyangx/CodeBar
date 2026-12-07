use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::process::Command;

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
async fn test_agy_native_lifecycle_events_and_agent_type_distinction() {
    let (base, _state, reaper) = spawn_server(ServerConfig::default()).await;
    let client = reqwest::Client::new();

    let conv_id = "ec33ebf9-0cba-4100-8142-c61503f6c587";

    // 1. SessionStart (no cwd, falls back to workspacePaths[0]) posted directly to /hook (auto-detected as agy)
    let r = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "conversationId": conv_id,
            "workspacePaths": ["/workspace/agy-demo"],
            "transcriptPath": "/tmp/nonexistent-agy-transcript.jsonl",
            "artifactDirectoryPath": "/tmp/agy-artifacts",
            "modelName": "gemini-4-neon-high",
            "hookEventName": "SessionStart"
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    let body: Value = r.json().await.unwrap();
    assert_eq!(body, json!({}), "AGY SessionStart must return empty JSON object");

    // 2. PreInvocation (first invocation with lastUserInput)
    let r = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "conversationId": conv_id,
            "workspacePaths": ["/workspace/agy-demo"],
            "cwd": "/workspace/agy-demo",
            "modelName": "gemini-4-neon-high",
            "lastUserInput": "Fix the failing unit test",
            "invocationNum": 1,
            "initialNumSteps": 2,
            "hookEventName": "PreInvocation"
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    assert_eq!(r.json::<Value>().await.unwrap(), json!({}));

    // 3. PreToolUse with AGY nested toolCall {id, name, args}
    let r = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "conversationId": conv_id,
            "workspacePaths": ["/workspace/agy-demo"],
            "cwd": "/workspace/agy-demo",
            "modelName": "gemini-4-neon-high",
            "lastUserInput": "Fix the failing unit test",
            "stepIdx": 5,
            "hookEventName": "PreToolUse",
            "toolCall": {
                "id": "toolu_agy_01",
                "name": "run_command",
                "args": {
                    "CommandLine": "cargo test --test agy_agent_test",
                    "toolSummary": "Run AGY tests"
                }
            }
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    let pre_body: Value = r.json().await.unwrap();
    assert_eq!(
        pre_body,
        json!({ "decision": "allow" }),
        "AGY PreToolUse must return protojson decision=allow without continue field"
    );

    // 4. PostToolUse success (empty error string should NOT be treated as error)
    let r = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "conversationId": conv_id,
            "cwd": "/workspace/agy-demo",
            "stepIdx": 5,
            "hookEventName": "PostToolUse",
            "error": "",
            "toolCall": {
                "id": "toolu_agy_01",
                "name": "run_command",
                "args": {
                    "CommandLine": "cargo test --test agy_agent_test"
                }
            }
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    assert_eq!(r.json::<Value>().await.unwrap(), json!({}));

    // 5. PostToolUse with error (AGY reports tool failures via PostToolUse.error)
    let r = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "conversationId": conv_id,
            "cwd": "/workspace/agy-demo",
            "stepIdx": 6,
            "hookEventName": "PostToolUse",
            "error": "exit status 1",
            "toolCall": {
                "id": "toolu_agy_02",
                "name": "run_command",
                "args": {
                    "CommandLine": "npm test"
                }
            }
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    assert_eq!(r.json::<Value>().await.unwrap(), json!({}));

    // 6. PostInvocation
    let r = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "conversationId": conv_id,
            "cwd": "/workspace/agy-demo",
            "modelName": "gemini-4-neon-high",
            "invocationNum": 1,
            "initialNumSteps": 2,
            "hookEventName": "PostInvocation"
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    assert_eq!(r.json::<Value>().await.unwrap(), json!({}));

    // 7. Stop with terminationReason, fullyIdle, continuationActive, empty error
    let r = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "conversationId": conv_id,
            "cwd": "/workspace/agy-demo",
            "executionNum": 1,
            "terminationReason": "NO_TOOL_CALL",
            "error": "",
            "fullyIdle": true,
            "continuationActive": false,
            "hookEventName": "Stop"
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    assert_eq!(
        r.json::<Value>().await.unwrap(),
        json!({ "decision": "allow" }),
        "AGY Stop must return decision=allow without continue field"
    );

    // 8. Dedicated /hook/agy route with minimal payload
    let r = client
        .post(format!("{}/hook/agy", base))
        .json(&json!({
            "conversationId": "agy-route-sess",
            "hookEventName": "SessionStart",
            "cwd": "/workspace/agy-route"
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    assert_eq!(r.json::<Value>().await.unwrap(), json!({}));

    // 9. Claude session posted to /hook still gets agent_type=claude and continue=true
    let r = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": "claude-coexist",
            "hook_event_name": "SessionStart",
            "cwd": "/workspace/claude-app"
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    assert_eq!(r.json::<Value>().await.unwrap()["continue"], true);

    // Verify AGY session view
    let agy_sess: Value = client
        .get(format!("{}/api/sessions/{}", base, conv_id))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(agy_sess["agent_type"], "agy");
    assert_eq!(agy_sess["client"], "agy-cli");
    assert_eq!(agy_sess["project_name"], "agy-demo");
    assert_eq!(agy_sess["cwd"], "/workspace/agy-demo");
    assert_eq!(agy_sess["status"], "idle");

    let events = agy_sess["events"].as_array().unwrap();
    assert_eq!(events.len(), 7);
    assert_eq!(events[0]["hook_event_name"], "SessionStart");
    assert_eq!(events[1]["hook_event_name"], "PreInvocation");
    assert!(
        events[1]["summary"]
            .as_str()
            .unwrap()
            .contains("Fix the failing unit test"),
        "PreInvocation #1 summary should include lastUserInput: {}",
        events[1]["summary"]
    );
    assert_eq!(events[2]["hook_event_name"], "PreToolUse");
    assert_eq!(events[2]["tool_name"], "run_command");
    assert_eq!(events[2]["tool_use_id"], "toolu_agy_01");
    assert!(events[2]["summary"]
        .as_str()
        .unwrap()
        .contains("cargo test --test agy_agent_test"));
    assert_eq!(events[3]["hook_event_name"], "PostToolUse");
    assert_eq!(events[3]["tool_name"], "run_command");
    assert_eq!(events[3]["tool_use_id"], "toolu_agy_01");
    assert!(!events[3]["summary"].as_str().unwrap().contains("失败"));
    assert_eq!(events[4]["hook_event_name"], "PostToolUse");
    assert_eq!(events[4]["tool_use_id"], "toolu_agy_02");
    assert!(events[4]["summary"].as_str().unwrap().contains("失败"));
    assert!(events[4]["summary"].as_str().unwrap().contains("exit status 1"));
    assert_eq!(events[5]["hook_event_name"], "PostInvocation");
    assert_eq!(events[6]["hook_event_name"], "Stop");
    assert!(events[6]["summary"].as_str().unwrap().contains("NO_TOOL_CALL"));

    // Verify /hook/agy session
    let route_sess: Value = client
        .get(format!("{}/api/sessions/agy-route-sess", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(route_sess["agent_type"], "agy");
    assert_eq!(route_sess["client"], "agy-cli");

    // Verify Claude coexistence
    let claude_sess: Value = client
        .get(format!("{}/api/sessions/claude-coexist", base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(claude_sess["agent_type"], "claude");

    reaper.abort();
}

#[tokio::test]
async fn test_agy_blocking_pre_tool_use_allow_deny_and_timeout() {
    let config = ServerConfig {
        wait_timeout_secs: 1,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_server(config).await;
    let client = reqwest::Client::new();

    // 1. Blocking PreToolUse -> Allow
    let hc = client.clone();
    let url = format!("{}/hook/agy", base);
    let allow_task = tokio::spawn(async move {
        hc.post(&url)
            .json(&json!({
                "conversationId": "agy-block-1",
                "hookEventName": "PreToolUse",
                "cwd": "/workspace/agy-sec",
                "blocking": true,
                "toolCall": {
                    "id": "call-allow",
                    "name": "run_command",
                    "args": {
                        "CommandLine": "rm -rf ./dist",
                        "toolSummary": "Clean dist directory"
                    }
                }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let id = wait_for_pending(&state, "agy-block-1").await;
    // Check permission card extracted AGY CommandLine / toolSummary properly
    let sess = state.get_session("agy-block-1").await.unwrap();
    assert_eq!(sess.status, SessionStatus::WaitingConfirmation);
    let perm = sess.events[0]
        .interaction
        .as_ref()
        .unwrap()
        .permission
        .as_ref()
        .unwrap();
    assert_eq!(perm.tool_name, "run_command");
    assert_eq!(perm.action, "Clean dist directory");
    assert_eq!(perm.details.as_deref(), Some("rm -rf ./dist"));

    client
        .post(format!("{}/api/pending/{}/respond", base, id))
        .json(&json!({ "decision": "allow" }))
        .send()
        .await
        .unwrap();

    let out = tokio::time::timeout(Duration::from_secs(5), allow_task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(out, json!({ "decision": "allow" }));

    // 2. Blocking PreToolUse -> Deny with reason
    let hc2 = client.clone();
    let url2 = format!("{}/hook/agy", base);
    let deny_task = tokio::spawn(async move {
        hc2.post(&url2)
            .json(&json!({
                "conversationId": "agy-block-2",
                "hookEventName": "PreToolUse",
                "blocking": true,
                "toolCall": {
                    "id": "call-deny",
                    "name": "run_command",
                    "args": { "CommandLine": "git push --force origin main" }
                }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });

    let id2 = wait_for_pending(&state, "agy-block-2").await;
    client
        .post(format!("{}/api/pending/{}/respond", base, id2))
        .json(&json!({ "decision": "deny", "reason": "禁止强推 main 分支" }))
        .send()
        .await
        .unwrap();

    let out2 = tokio::time::timeout(Duration::from_secs(5), deny_task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        out2,
        json!({ "decision": "deny", "reason": "禁止强推 main 分支" })
    );

    // 3. Blocking PreToolUse -> Timeout (wait_timeout_secs = 1)
    let out3: Value = client
        .post(format!("{}/hook/agy", base))
        .json(&json!({
            "conversationId": "agy-block-timeout",
            "hookEventName": "PreToolUse",
            "blocking": true,
            "toolCall": {
                "id": "call-timeout",
                "name": "run_command",
                "args": { "CommandLine": "rm -rf /tmp/foo" }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(out3["decision"], "deny");
    assert!(out3["reason"].as_str().unwrap().contains("超时"));
    assert!(out3.get("continue").is_none());

    reaper.abort();
}

#[tokio::test]
async fn test_agy_blocking_pre_invocation_and_stop() {
    let config = ServerConfig {
        wait_timeout_secs: 30,
        ..ServerConfig::default()
    };
    let (base, state, reaper) = spawn_server(config).await;
    let client = reqwest::Client::new();

    // 1. PreInvocation with blocking=true -> denied terminates invocation cleanly per AGY contract
    let hc = client.clone();
    let url = format!("{}/hook/agy", base);
    let pre_inv = tokio::spawn(async move {
        hc.post(&url)
            .json(&json!({
                "conversationId": "agy-gate-1",
                "hookEventName": "PreInvocation",
                "invocationNum": 1,
                "lastUserInput": "Deploy to prod",
                "blocking": true
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });
    let id = wait_for_pending(&state, "agy-gate-1").await;
    client
        .post(format!("{}/api/pending/{}/respond", base, id))
        .json(&json!({ "decision": "deny", "reason": "变更窗口已关闭" }))
        .send()
        .await
        .unwrap();
    let out = tokio::time::timeout(Duration::from_secs(5), pre_inv)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(out["terminationBehavior"], "terminate");
    assert_eq!(
        out["injectSteps"][0]["errorMessage"]["userMessage"],
        "变更窗口已关闭"
    );

    // 2. Stop with blocking=true -> denied forces continuation per AGY Stop contract
    let hc2 = client.clone();
    let url2 = format!("{}/hook/agy", base);
    let stop_gate = tokio::spawn(async move {
        hc2.post(&url2)
            .json(&json!({
                "conversationId": "agy-gate-2",
                "hookEventName": "Stop",
                "terminationReason": "NO_TOOL_CALL",
                "blocking": true
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });
    let id2 = wait_for_pending(&state, "agy-gate-2").await;
    client
        .post(format!("{}/api/pending/{}/respond", base, id2))
        .json(&json!({ "decision": "deny", "reason": "请先运行测试再结束" }))
        .send()
        .await
        .unwrap();
    let out2 = tokio::time::timeout(Duration::from_secs(5), stop_gate)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        out2,
        json!({ "decision": "continue", "reason": "请先运行测试再结束" })
    );

    reaper.abort();
}

#[tokio::test]
async fn test_agy_transcript_narrative_extraction_on_pre_tool_use() {
    let (base, state, reaper) = spawn_server(ServerConfig::default()).await;
    let client = reqwest::Client::new();

    let transcript_path =
        std::env::temp_dir().join(format!("codebar-agy-transcript-{}.jsonl", uuid::Uuid::new_v4()));
    let lines = concat!(
        r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"Fix tests"}"#, "\n",
        r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","thinking":"internal reasoning only","tool_calls":[{"name":"read_file"}]}"#, "\n",
        r#"{"step_index":2,"source":"MODEL","type":"GENERIC","status":"DONE","content":"tool output should be ignored"}"#, "\n",
        r#"{"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","thinking":"checking","response":"我已定位到问题，接下来运行测试验证修复。","tool_calls":[{"name":"run_command"}]}"#, "\n"
    );
    tokio::fs::write(&transcript_path, lines).await.unwrap();

    let r = client
        .post(format!("{}/hook/agy", base))
        .json(&json!({
            "conversationId": "agy-transcript-sess",
            "hookEventName": "PreToolUse",
            "cwd": "/workspace/agy-app",
            "transcriptPath": transcript_path.to_string_lossy(),
            "toolCall": {
                "id": "tc-tr-1",
                "name": "run_command",
                "args": { "CommandLine": "cargo test" }
            }
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());

    let sess = state.get_session("agy-transcript-sess").await.unwrap();
    assert_eq!(sess.events.len(), 2);
    assert_eq!(sess.events[0].hook_event_name, "AssistantNarrative");
    assert_eq!(
        sess.events[0].assistant_message.as_deref(),
        Some("我已定位到问题，接下来运行测试验证修复。")
    );
    assert_eq!(sess.events[1].hook_event_name, "PreToolUse");
    assert_eq!(sess.events[1].tool_name.as_deref(), Some("run_command"));

    let _ = tokio::fs::remove_file(&transcript_path).await;
    reaper.abort();
}

#[tokio::test]
async fn test_duplicate_alias_fields_and_object_error_do_not_return_422() {
    let (base, state, reaper) = spawn_server(ServerConfig::default()).await;
    let client = reqwest::Client::new();

    // Payload containing colliding alias keys (hook_event_name + hookEventName + type,
    // session_id + conversationId) and non-string error/message objects must not 422!
    let r = client
        .post(format!("{}/hook", base))
        .json(&json!({
            "session_id": "alias-safe-1",
            "conversationId": "conv-ignored-when-session-id-present",
            "hook_event_name": "PostToolUse",
            "hookEventName": "PostToolUse",
            "type": "tool_result",
            "toolCall": {
                "id": "call-alias-1",
                "name": "run_command",
                "args": { "CommandLine": "echo ok" }
            },
            "error": { "code": 127, "msg": "command not found" },
            "message": { "detail": "wrapped object" }
        }))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success(), "must not 422 on duplicate aliases or object error");

    let sess = state.get_session("alias-safe-1").await.unwrap();
    assert_eq!(sess.events.len(), 1);
    assert_eq!(sess.events[0].hook_event_name, "PostToolUse");
    assert_eq!(sess.events[0].tool_name.as_deref(), Some("run_command"));
    assert!(sess.events[0].summary.contains("失败"));

    reaper.abort();
}

#[tokio::test]
async fn test_agy_hook_forward_script_end_to_end_and_fail_open() {
    let (base, state, reaper) = spawn_server(ServerConfig::default()).await;
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/agy-hook-forward.sh");

    // 1. Live server: SessionStart -> {}
    let mut child = Command::new("bash")
        .arg(script)
        .env("CODEBAR_URL", format!("{}/hook/agy", base))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(
            br#"{"conversationId":"agy-script-1","hookEventName":"SessionStart","cwd":"/workspace/script-demo","modelName":"auto"}"#,
        )
        .await
        .unwrap();
    let out = child.wait_with_output().await.unwrap();
    assert!(out.status.success());
    let stdout_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(stdout_json, json!({}));

    // 2. Live server: PreToolUse with CODEBAR_BLOCK_DANGEROUS=1 on dangerous command -> blocks & returns deny
    let mut child_block = Command::new("bash")
        .arg(script)
        .env("CODEBAR_URL", format!("{}/hook/agy", base))
        .env("CODEBAR_BLOCK_DANGEROUS", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child_block
        .stdin
        .as_mut()
        .unwrap()
        .write_all(
            br#"{"conversationId":"agy-script-1","hookEventName":"PreToolUse","cwd":"/workspace/script-demo","toolCall":{"id":"c-rm","name":"run_command","args":{"CommandLine":"rm -rf /tmp/dangerous"}}}"#,
        )
        .await
        .unwrap();
    drop(child_block.stdin.take());

    let pending_id = wait_for_pending(&state, "agy-script-1").await;
    let client = reqwest::Client::new();
    client
        .post(format!("{}/api/pending/{}/respond", base, pending_id))
        .json(&json!({ "decision": "deny", "reason": "脚本危险命令拦截生效" }))
        .send()
        .await
        .unwrap();

    let out_block = tokio::time::timeout(Duration::from_secs(5), child_block.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(out_block.status.success());
    let block_json: Value = serde_json::from_slice(&out_block.stdout).unwrap();
    assert_eq!(
        block_json,
        json!({ "decision": "deny", "reason": "脚本危险命令拦截生效" })
    );

    // 3. Server unreachable -> fail-open with valid AGY JSON (exit 0!)
    let mut child_down_pre = Command::new("bash")
        .arg(script)
        .env("CODEBAR_URL", "http://127.0.0.1:1/hook/agy")
        .env("CODEBAR_HOOK_CONNECT_TIMEOUT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child_down_pre
        .stdin
        .as_mut()
        .unwrap()
        .write_all(
            br#"{"conversationId":"agy-down","hookEventName":"PreToolUse","toolCall":{"id":"c1","name":"read_file","args":{"Path":"README.md"}}}"#,
        )
        .await
        .unwrap();
    drop(child_down_pre.stdin.take());
    let out_down_pre = child_down_pre.wait_with_output().await.unwrap();
    assert!(out_down_pre.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out_down_pre.stdout).unwrap(),
        json!({ "decision": "allow" })
    );

    let mut child_down_post = Command::new("bash")
        .arg(script)
        .env("CODEBAR_URL", "http://127.0.0.1:1/hook/agy")
        .env("CODEBAR_HOOK_CONNECT_TIMEOUT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child_down_post
        .stdin
        .as_mut()
        .unwrap()
        .write_all(
            br#"{"conversationId":"agy-down","hookEventName":"PostToolUse","toolCall":{"id":"c1","name":"read_file"}}"#,
        )
        .await
        .unwrap();
    drop(child_down_post.stdin.take());
    let out_down_post = child_down_post.wait_with_output().await.unwrap();
    assert!(out_down_post.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out_down_post.stdout).unwrap(),
        json!({})
    );

    // 4. Universal scripts/hook-forward.sh in AGY mode also fails open with valid AGY JSON
    let universal_script = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/hook-forward.sh");
    let mut child_uni = Command::new("bash")
        .arg(universal_script)
        .env("CODEBAR_URL", "http://127.0.0.1:1/hook/agy")
        .env("CODEBAR_CLIENT", "agy-cli")
        .env("CODEBAR_HOOK_CONNECT_TIMEOUT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child_uni
        .stdin
        .as_mut()
        .unwrap()
        .write_all(br#"{"conversationId":"agy-uni","hookEventName":"Stop"}"#)
        .await
        .unwrap();
    drop(child_uni.stdin.take());
    let out_uni = child_uni.wait_with_output().await.unwrap();
    assert!(out_uni.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out_uni.stdout).unwrap(),
        json!({ "decision": "allow" })
    );

    // 5. Large payload (> 300KB, exceeding ARG_MAX) with misleading "hookEventName" inside file content
    let big_content = format!(
        "{{\"hookEventName\":\"PreToolUse\"}}\n{}",
        "A".repeat(320 * 1024)
    );
    let big_payload = serde_json::to_vec(&json!({
        "toolCall": {
            "id": "call-big-1",
            "name": "write_file",
            "args": {
                "Path": "/workspace/script-demo/big.txt",
                "Content": big_content
            }
        },
        "conversationId": "agy-big-1",
        "hookEventName": "PostToolUse",
        "cwd": "/workspace/script-demo"
    }))
    .unwrap();

    // 5a. Live server handles >300KB payload via @TMP_IN and safely caps raw.toolCall.args + raw.tool_input
    let mut child_big_live = Command::new("bash")
        .arg(script)
        .env("CODEBAR_URL", format!("{}/hook/agy", base))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child_big_live
        .stdin
        .as_mut()
        .unwrap()
        .write_all(&big_payload)
        .await
        .unwrap();
    drop(child_big_live.stdin.take());
    let out_big_live = child_big_live.wait_with_output().await.unwrap();
    assert!(out_big_live.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out_big_live.stdout).unwrap(),
        json!({})
    );
    let big_sess = state.get_session("agy-big-1").await.unwrap();
    assert_eq!(big_sess.events[0].tool_name.as_deref(), Some("write_file"));
    assert_eq!(big_sess.events[0].tool_use_id.as_deref(), Some("call-big-1"));
    assert_eq!(big_sess.events[0].raw["tool_input"]["_truncated"], json!(true));
    assert_eq!(big_sess.events[0].raw["toolCall"]["id"], json!("call-big-1"));
    assert_eq!(big_sess.events[0].raw["toolCall"]["args"]["_truncated"], json!(true));

    // 5b. Unreachable server parses true top-level PostToolUse (not embedded "PreToolUse") -> {}
    let mut child_big_down = Command::new("bash")
        .arg(script)
        .env("CODEBAR_URL", "http://127.0.0.1:1/hook/agy")
        .env("CODEBAR_HOOK_CONNECT_TIMEOUT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child_big_down
        .stdin
        .as_mut()
        .unwrap()
        .write_all(&big_payload)
        .await
        .unwrap();
    drop(child_big_down.stdin.take());
    let out_big_down = child_big_down.wait_with_output().await.unwrap();
    assert!(out_big_down.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out_big_down.stdout).unwrap(),
        json!({})
    );

    reaper.abort();
}

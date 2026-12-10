use codebar::config::ServerConfig;
use codebar::protocol::{
    build_continue_output, build_hook_output, build_timeout_output, truncate_chars, DecisionOutput,
    HookInput, HookOutput, HookSpecificOutput, UserResponsePayload,
};
use codebar::state::{
    now_millis, AppState, InteractionKind, InteractionStatus, RealtimeMessage, SessionStatus,
};
use serde_json::{json, Value};

fn make_hook_input(val: Value) -> HookInput {
    serde_json::from_value(val).expect("valid HookInput JSON")
}

fn empty_response() -> UserResponsePayload {
    UserResponsePayload {
        popup_id: None,
        decision: None,
        answer: None,
        answers: None,
        reason: None,
    }
}

// ============================================================================
// 1. Protocol Deserialization & Utility Unit Tests
// ============================================================================

#[test]
fn test_hook_input_multiselect_camel_and_snake_in_questions_and_tool_input() {
    // Top-level `questions` supporting both camelCase `multiSelect` and snake_case `multi_select`
    let top_level = make_hook_input(json!({
        "session_id": "sess-q-top",
        "hook_event_name": "Elicitation",
        "questions": [
            {
                "header": "Features",
                "question": "Select features (camelCase)",
                "multiSelect": true,
                "options": [
                    { "label": "Auth", "description": "Enable OAuth" },
                    { "label": "Metrics" }
                ]
            },
            {
                "header": "Targets",
                "question": "Select targets (snake_case)",
                "multi_select": true,
                "options": [
                    { "label": "Linux" },
                    { "label": "macOS" }
                ]
            },
            {
                "header": "Mode",
                "question": "Default single select",
                "options": [
                    { "label": "Fast" }
                ]
            }
        ]
    }));

    let qs = top_level.extract_questions();
    assert_eq!(qs.len(), 3);
    assert!(qs[0].multi_select);
    assert!(qs[1].multi_select);
    assert!(!qs[2].multi_select);

    // Nested `tool_input.questions` (Claude Code AskUserQuestion via PermissionRequest)
    let nested = make_hook_input(json!({
        "session_id": "sess-q-nested",
        "hook_event_name": "PermissionRequest",
        "tool_name": "AskUserQuestion",
        "tool_input": {
            "questions": [
                {
                    "header": "Camel",
                    "question": "Pick multiple (camelCase)",
                    "multiSelect": true,
                    "options": ["A", "B"]
                },
                {
                    "header": "Snake",
                    "question": "Pick multiple (snake_case)",
                    "multi_select": true,
                    "options": ["C", "D"]
                },
                {
                    "header": "Default",
                    "question": "Pick one",
                    "options": ["E"]
                }
            ]
        }
    }));

    assert!(nested.is_blocking());
    assert!(nested.is_ask_event());
    let nested_qs = nested.extract_questions();
    assert_eq!(nested_qs.len(), 3);
    assert!(nested_qs[0].multi_select);
    assert!(nested_qs[1].multi_select);
    assert!(!nested_qs[2].multi_select);
}

#[test]
fn test_hook_input_string_options_vs_label_description_options() {
    // `tool_input.questions` with string options vs `{label, description}` options
    let input = make_hook_input(json!({
        "session_id": "sess-opts",
        "hook_event_name": "PermissionRequest",
        "tool_name": "AskUserQuestion",
        "tool_input": {
            "questions": [
                {
                    "header": "StringOpts",
                    "question": "Choose environment",
                    "options": ["dev", "staging", "prod"]
                },
                {
                    "header": "ObjectOpts",
                    "question": "Choose database",
                    "options": [
                        { "label": "PostgreSQL", "description": "Primary relational DB" },
                        { "label": "SQLite" }
                    ]
                }
            ]
        }
    }));

    let qs = input.extract_questions();
    assert_eq!(qs.len(), 2);

    // String options parsed with description = None
    assert_eq!(qs[0].options.len(), 3);
    assert_eq!(qs[0].options[0].label, "dev");
    assert_eq!(qs[0].options[0].description, None);
    assert_eq!(qs[0].options[2].label, "prod");
    assert_eq!(qs[0].options[2].description, None);

    // Object options preserve label and optional description
    assert_eq!(qs[1].options.len(), 2);
    assert_eq!(qs[1].options[0].label, "PostgreSQL");
    assert_eq!(
        qs[1].options[0].description.as_deref(),
        Some("Primary relational DB")
    );
    assert_eq!(qs[1].options[1].label, "SQLite");
    assert_eq!(qs[1].options[1].description, None);

    // Notification ask string options fallback
    let notif = make_hook_input(json!({
        "session_id": "sess-notif-opts",
        "hook_event_name": "Notification",
        "notification_data": {
            "message": "Continue deployment?",
            "type": "ask",
            "options": ["Yes", "No"]
        }
    }));
    let notif_qs = notif.extract_questions();
    assert_eq!(notif_qs.len(), 1);
    assert_eq!(notif_qs[0].options.len(), 2);
    assert_eq!(notif_qs[0].options[0].label, "Yes");
    assert_eq!(notif_qs[0].options[0].description, None);
    assert_eq!(notif_qs[0].options[1].label, "No");
}

#[test]
fn test_hook_input_default_session_id_and_event_aliases() {
    // Missing session_id falls back to "default-session"; `event` alias works
    let via_event = make_hook_input(json!({
        "event": "PreToolUse",
        "tool_name": "Bash"
    }));
    assert_eq!(via_event.session_id, "default-session");
    assert_eq!(via_event.hook_event_name, "PreToolUse");

    // Missing session_id + `hook_event` alias
    let via_hook_event = make_hook_input(json!({
        "hook_event": "PostToolUse",
        "tool_name": "Read"
    }));
    assert_eq!(via_hook_event.session_id, "default-session");
    assert_eq!(via_hook_event.hook_event_name, "PostToolUse");

    // Explicit `session_id` and canonical `hook_event_name`
    let canonical = make_hook_input(json!({
        "session_id": "explicit-123",
        "hook_event_name": "SessionStart"
    }));
    assert_eq!(canonical.session_id, "explicit-123");
    assert_eq!(canonical.hook_event_name, "SessionStart");
}

#[test]
fn test_hook_input_preserves_extra_unknown_json_fields() {
    let input = make_hook_input(json!({
        "session_id": "sess-extra",
        "hook_event_name": "CustomPiEvent",
        "blocking": true,
        "transcript_path": "/tmp/transcript.jsonl",
        "custom_count": 42,
        "nested_meta": {
            "branch": "main",
            "tags": ["v1", "beta"]
        }
    }));

    assert_eq!(input.extra.get("blocking"), Some(&json!(true)));
    assert_eq!(
        input.extra.get("transcript_path"),
        Some(&json!("/tmp/transcript.jsonl"))
    );
    assert_eq!(input.extra.get("custom_count"), Some(&json!(42)));
    assert_eq!(
        input.extra.get("nested_meta"),
        Some(&json!({ "branch": "main", "tags": ["v1", "beta"] }))
    );
    // `blocking: true` in extra makes custom events blocking
    assert!(input.is_blocking());
}

#[test]
fn test_truncate_chars_multibyte_utf8_chinese_safe() {
    let zh = "你好世界欢迎使用代码栏工具";
    assert_eq!(zh.chars().count(), 13);

    // Shorter than max_chars: unchanged
    assert_eq!(truncate_chars(zh, 20), zh);
    // Exact length: unchanged (no ellipsis)
    assert_eq!(truncate_chars(zh, 13), zh);
    // Truncated at char boundary: keeps exact count + ellipsis without panicking
    assert_eq!(truncate_chars(zh, 4), "你好世界…");
    assert_eq!(truncate_chars(zh, 1), "你…");
    assert_eq!(truncate_chars(zh, 0), "…");

    // Mixed ASCII, 3-byte Chinese, and 4-byte emoji
    let mixed = "Rust编程🚀测试完成";
    assert_eq!(truncate_chars(mixed, 7), "Rust编程🚀…");
    assert_eq!(truncate_chars("", 5), "");
}

// ============================================================================
// 2. Protocol Output Builder & Serialization Unit Tests
// ============================================================================

#[test]
fn test_hook_output_camel_case_serialization_and_omits_none() {
    // Minimal output omits all Option::None fields
    let minimal = build_continue_output();
    let minimal_val = serde_json::to_value(&minimal).expect("serialize minimal HookOutput");
    let minimal_obj = minimal_val.as_object().expect("JSON object");
    assert_eq!(minimal_obj.len(), 1);
    assert_eq!(minimal_obj.get("continue"), Some(&json!(true)));
    assert!(!minimal_obj.contains_key("decision"));
    assert!(!minimal_obj.contains_key("reason"));
    assert!(!minimal_obj.contains_key("systemMessage"));
    assert!(!minimal_obj.contains_key("suppressOutput"));
    assert!(!minimal_obj.contains_key("hookSpecificOutput"));

    // Fully populated output serializes all keys in camelCase
    let full = HookOutput {
        continue_exec: true,
        decision: Some("allow".to_string()),
        reason: Some("approved".to_string()),
        system_message: Some("shown in cli".to_string()),
        suppress_output: Some(false),
        hook_specific_output: Some(HookSpecificOutput {
            hook_event_name: "PreToolUse".to_string(),
            additional_context: Some("extra ctx".to_string()),
            permission_decision: Some("allow".to_string()),
            permission_decision_reason: Some("policy ok".to_string()),
            updated_input: Some(json!({ "command": "ls -la" })),
            decision: Some(DecisionOutput {
                behavior: "allow".to_string(),
                updated_input: Some(json!({ "answers": { "Q1": "A1" } })),
                message: None,
                interrupt: Some(false),
            }),
            action: Some("accept".to_string()),
            content: Some(json!({ "k": "v" })),
        }),
    };

    let val = serde_json::to_value(&full).expect("serialize full HookOutput");
    assert_eq!(val["continue"], json!(true));
    assert_eq!(val["decision"], json!("allow"));
    assert_eq!(val["reason"], json!("approved"));
    assert_eq!(val["systemMessage"], json!("shown in cli"));
    assert_eq!(val["suppressOutput"], json!(false));

    let hso = val["hookSpecificOutput"]
        .as_object()
        .expect("hookSpecificOutput object");
    assert_eq!(hso.get("hookEventName"), Some(&json!("PreToolUse")));
    assert_eq!(hso.get("additionalContext"), Some(&json!("extra ctx")));
    assert_eq!(hso.get("permissionDecision"), Some(&json!("allow")));
    assert_eq!(
        hso.get("permissionDecisionReason"),
        Some(&json!("policy ok"))
    );
    assert_eq!(hso.get("updatedInput"), Some(&json!({ "command": "ls -la" })));
    assert_eq!(hso.get("action"), Some(&json!("accept")));
    assert_eq!(hso.get("content"), Some(&json!({ "k": "v" })));

    let dec = hso
        .get("decision")
        .and_then(|v| v.as_object())
        .expect("decision object");
    assert_eq!(dec.get("behavior"), Some(&json!("allow")));
    assert_eq!(
        dec.get("updatedInput"),
        Some(&json!({ "answers": { "Q1": "A1" } }))
    );
    assert_eq!(dec.get("interrupt"), Some(&json!(false)));
    // `message: None` must be omitted
    assert!(!dec.contains_key("message"));
}

#[test]
fn test_build_hook_output_permission_request_allow_and_deny() {
    let input = make_hook_input(json!({
        "session_id": "sess-perm",
        "hook_event_name": "PermissionRequest",
        "tool_name": "Bash",
        "tool_input": { "command": "rm -rf /tmp/test" }
    }));

    // Allow
    let allow_resp = UserResponsePayload {
        decision: Some("allow".to_string()),
        ..empty_response()
    };
    let allow_out = build_hook_output(&input, &[], &allow_resp);
    let allow_json = serde_json::to_value(&allow_out).expect("serialize allow output");
    assert_eq!(allow_json["continue"], json!(true));
    assert_eq!(
        allow_json["hookSpecificOutput"]["hookEventName"],
        json!("PermissionRequest")
    );
    assert_eq!(
        allow_json["hookSpecificOutput"]["decision"]["behavior"],
        json!("allow")
    );
    assert!(allow_json["hookSpecificOutput"]["decision"]
        .get("message")
        .is_none());

    // Deny with custom reason
    let deny_resp = UserResponsePayload {
        decision: Some("deny".to_string()),
        reason: Some("禁止执行危险删除命令".to_string()),
        ..empty_response()
    };
    let deny_out = build_hook_output(&input, &[], &deny_resp);
    let deny_json = serde_json::to_value(&deny_out).expect("serialize deny output");
    assert_eq!(deny_json["continue"], json!(false));
    assert_eq!(
        deny_json["hookSpecificOutput"]["hookEventName"],
        json!("PermissionRequest")
    );
    assert_eq!(
        deny_json["hookSpecificOutput"]["decision"]["behavior"],
        json!("deny")
    );
    assert_eq!(
        deny_json["hookSpecificOutput"]["decision"]["message"],
        json!("禁止执行危险删除命令")
    );

    // Deny with blank reason falls back to default Chinese message
    let deny_default_resp = UserResponsePayload {
        decision: Some("deny".to_string()),
        reason: Some("   ".to_string()),
        ..empty_response()
    };
    let deny_default_out = build_hook_output(&input, &[], &deny_default_resp);
    let deny_default_json = serde_json::to_value(&deny_default_out).expect("serialize");
    assert_eq!(deny_default_json["continue"], json!(false));
    assert_eq!(
        deny_default_json["hookSpecificOutput"]["decision"]["message"],
        json!("用户通过 Codebar 拒绝了该操作")
    );
}

#[test]
fn test_build_hook_output_permission_request_ask_user_question_allow_and_deny() {
    let orig_questions = json!([
        {
            "header": "Framework",
            "question": "Which framework?",
            "multiSelect": false,
            "options": [
                { "label": "Axum", "description": "Tokio web framework" },
                { "label": "Actix" }
            ]
        },
        {
            "header": "Features",
            "question": "Which features to enable?",
            "multiSelect": true,
            "options": ["SSE", "CORS", "Metrics"]
        }
    ]);

    let input = make_hook_input(json!({
        "session_id": "sess-ask",
        "hook_event_name": "PermissionRequest",
        "tool_name": "AskUserQuestion",
        "tool_input": {
            "questions": orig_questions
        }
    }));
    let questions = input.extract_questions();
    assert_eq!(questions.len(), 2);

    // Allow with single-select + multi-select answers
    let allow_resp = UserResponsePayload {
        decision: Some("allow".to_string()),
        answers: Some(vec![
            vec!["Axum".to_string()],
            vec!["SSE".to_string(), "CORS".to_string()],
        ]),
        ..empty_response()
    };
    let allow_out = build_hook_output(&input, &questions, &allow_resp);
    let allow_json = serde_json::to_value(&allow_out).expect("serialize ask allow");
    assert_eq!(allow_json["continue"], json!(true));
    assert_eq!(
        allow_json["hookSpecificOutput"]["hookEventName"],
        json!("PermissionRequest")
    );
    let decision = &allow_json["hookSpecificOutput"]["decision"];
    assert_eq!(decision["behavior"], json!("allow"));
    assert_eq!(decision["updatedInput"]["questions"], orig_questions);
    assert_eq!(
        decision["updatedInput"]["answers"]["Which framework?"],
        json!("Axum")
    );
    assert_eq!(
        decision["updatedInput"]["answers"]["Which features to enable?"],
        json!(["SSE", "CORS"])
    );

    // Deny with custom reason
    let deny_resp = UserResponsePayload {
        decision: Some("deny".to_string()),
        reason: Some("稍后再决定".to_string()),
        ..empty_response()
    };
    let deny_out = build_hook_output(&input, &questions, &deny_resp);
    let deny_json = serde_json::to_value(&deny_out).expect("serialize ask deny");
    assert_eq!(deny_json["continue"], json!(false));
    assert_eq!(
        deny_json["hookSpecificOutput"]["decision"]["behavior"],
        json!("deny")
    );
    assert_eq!(
        deny_json["hookSpecificOutput"]["decision"]["message"],
        json!("稍后再决定")
    );
    assert!(deny_json["hookSpecificOutput"]["decision"]
        .get("updatedInput")
        .is_none());
}

#[test]
fn test_build_hook_output_elicitation_accept_and_decline() {
    let input = make_hook_input(json!({
        "session_id": "sess-elicit",
        "hook_event_name": "Elicitation",
        "questions": [
            {
                "header": "Env",
                "question": "Target environment?",
                "multiSelect": false,
                "options": [
                    { "label": "staging" },
                    { "label": "production" }
                ]
            }
        ]
    }));
    let questions = input.extract_questions();

    // Accept
    let accept_resp = UserResponsePayload {
        decision: Some("accept".to_string()),
        answers: Some(vec![vec!["staging".to_string()]]),
        ..empty_response()
    };
    let accept_out = build_hook_output(&input, &questions, &accept_resp);
    let accept_json = serde_json::to_value(&accept_out).expect("serialize elicit accept");
    assert_eq!(accept_json["continue"], json!(true));
    assert_eq!(accept_json["decision"], json!("allow"));
    assert_eq!(
        accept_json["hookSpecificOutput"]["hookEventName"],
        json!("Elicitation")
    );
    assert_eq!(accept_json["hookSpecificOutput"]["action"], json!("accept"));
    assert_eq!(
        accept_json["hookSpecificOutput"]["content"]["Target environment?"],
        json!("staging")
    );
    let ctx = accept_json["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .expect("additionalContext string");
    assert!(ctx.contains("staging"));
    assert!(ctx.contains("Target environment?"));

    // Decline
    let decline_resp = UserResponsePayload {
        decision: Some("decline".to_string()),
        reason: Some("暂不发布".to_string()),
        ..empty_response()
    };
    let decline_out = build_hook_output(&input, &questions, &decline_resp);
    let decline_json = serde_json::to_value(&decline_out).expect("serialize elicit decline");
    assert_eq!(decline_json["continue"], json!(false));
    assert_eq!(decline_json["decision"], json!("block"));
    assert_eq!(decline_json["reason"], json!("暂不发布"));
    assert_eq!(
        decline_json["hookSpecificOutput"]["hookEventName"],
        json!("Elicitation")
    );
    assert_eq!(
        decline_json["hookSpecificOutput"]["action"],
        json!("decline")
    );
    assert!(decline_json["hookSpecificOutput"].get("content").is_none());
}

#[test]
fn test_build_timeout_output_permission_request_vs_elicitation() {
    // PermissionRequest timeout includes nested DecisionOutput { behavior: "deny" } and no action
    let perm_timeout = build_timeout_output("PermissionRequest", 300);
    let perm_json = serde_json::to_value(&perm_timeout).expect("serialize perm timeout");
    assert_eq!(perm_json["continue"], json!(false));
    assert_eq!(perm_json["decision"], json!("deny"));
    assert!(perm_json["reason"]
        .as_str()
        .unwrap()
        .contains("300"));
    assert!(perm_json["systemMessage"]
        .as_str()
        .unwrap()
        .contains("300"));
    assert_eq!(
        perm_json["hookSpecificOutput"]["hookEventName"],
        json!("PermissionRequest")
    );
    assert_eq!(
        perm_json["hookSpecificOutput"]["permissionDecision"],
        json!("deny")
    );
    assert_eq!(
        perm_json["hookSpecificOutput"]["decision"]["behavior"],
        json!("deny")
    );
    assert!(perm_json["hookSpecificOutput"]["decision"]["message"]
        .as_str()
        .unwrap()
        .contains("300"));
    assert!(perm_json["hookSpecificOutput"].get("action").is_none());

    // Elicitation timeout sets action = "cancel" and omits nested decision object
    let elicit_timeout = build_timeout_output("Elicitation", 120);
    let elicit_json = serde_json::to_value(&elicit_timeout).expect("serialize elicit timeout");
    assert_eq!(elicit_json["continue"], json!(false));
    assert_eq!(elicit_json["decision"], json!("deny"));
    assert!(elicit_json["reason"]
        .as_str()
        .unwrap()
        .contains("120"));
    assert_eq!(
        elicit_json["hookSpecificOutput"]["hookEventName"],
        json!("Elicitation")
    );
    assert_eq!(
        elicit_json["hookSpecificOutput"]["permissionDecision"],
        json!("deny")
    );
    assert_eq!(
        elicit_json["hookSpecificOutput"]["action"],
        json!("cancel")
    );
    assert!(elicit_json["hookSpecificOutput"].get("decision").is_none());
}

// ============================================================================
// 3. AppState Unit Tests
// ============================================================================

#[tokio::test]
async fn test_app_state_max_events_per_session_fifo_eviction() {
    let config = ServerConfig {
        max_events_per_session: 3,
        ..ServerConfig::default()
    };
    let state = AppState::new(config);

    let mut recorded_ids = Vec::new();
    for i in 1..=5 {
        let input = make_hook_input(json!({
            "session_id": "sess-fifo",
            "hook_event_name": "UserPromptSubmit",
            "prompt": format!("prompt-{}", i)
        }));
        let ev = state.record_event(&input).await;
        recorded_ids.push(ev.id);
    }

    let session = state
        .get_session("sess-fifo")
        .await
        .expect("session should exist");
    assert_eq!(session.events.len(), 3);

    // FIFO eviction: oldest two (prompt-1, prompt-2) evicted; newest three remain in order
    let kept_ids: Vec<&str> = session.events.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        kept_ids,
        vec![
            recorded_ids[2].as_str(),
            recorded_ids[3].as_str(),
            recorded_ids[4].as_str(),
        ]
    );
    let kept_summaries: Vec<&str> = session.events.iter().map(|e| e.summary.as_str()).collect();
    assert_eq!(kept_summaries, vec!["prompt-3", "prompt-4", "prompt-5"]);
}

#[tokio::test]
async fn test_app_state_resolve_interaction_ok_once_then_err_on_duplicate() {
    let state = AppState::new(ServerConfig::default());
    let input = make_hook_input(json!({
        "session_id": "sess-resolve",
        "hook_event_name": "PermissionRequest",
        "tool_name": "Bash",
        "tool_input": { "command": "cargo test" }
    }));

    let (interaction_id, event_id, _qs, rx) = state.register_blocking_event(&input).await;
    assert_eq!(state.stats().await, (1, 1));

    let payload = UserResponsePayload {
        decision: Some("allow".to_string()),
        ..empty_response()
    };

    // First resolution succeeds
    let first = state
        .resolve_interaction(&interaction_id, payload.clone())
        .await;
    assert!(first.is_ok());
    assert_eq!(state.stats().await, (1, 0));

    // Waiter receives the submitted payload
    let received = rx.await.expect("oneshot receiver should receive payload");
    assert_eq!(received.decision.as_deref(), Some("allow"));

    // Card is marked Resolved and session status returns to Active
    let session = state
        .get_session("sess-resolve")
        .await
        .expect("session exists");
    assert_eq!(session.status, SessionStatus::Active);
    assert_eq!(session.pending_count, 0);
    let card = session
        .events
        .iter()
        .find(|e| e.id == event_id)
        .and_then(|e| e.interaction.as_ref())
        .expect("interaction card exists");
    assert_eq!(card.kind, InteractionKind::Permission);
    assert_eq!(card.status, InteractionStatus::Resolved);
    assert!(card.resolved_at.is_some());

    // Duplicate resolution fails with Err
    let duplicate = state.resolve_interaction(&interaction_id, payload).await;
    assert!(duplicate.is_err());
}

#[tokio::test]
async fn test_app_state_mark_interaction_ended_does_not_overwrite_resolved_card() {
    let state = AppState::new(ServerConfig::default());
    let input = make_hook_input(json!({
        "session_id": "sess-no-overwrite",
        "hook_event_name": "PermissionRequest",
        "tool_name": "Write",
        "tool_input": { "file_path": "/tmp/demo.txt" }
    }));

    let (interaction_id, event_id, _qs, rx) = state.register_blocking_event(&input).await;

    let payload = UserResponsePayload {
        decision: Some("allow".to_string()),
        ..empty_response()
    };
    let summary = state
        .resolve_interaction(&interaction_id, payload)
        .await
        .expect("resolve succeeds");
    let _ = rx.await.expect("receiver gets payload");

    // Attempting to mark it timed out / cancelled afterwards must be a no-op
    state
        .mark_interaction_ended(&interaction_id, InteractionStatus::Timeout, "等待超时")
        .await;

    let session = state
        .get_session("sess-no-overwrite")
        .await
        .expect("session exists");
    let card = session
        .events
        .iter()
        .find(|e| e.id == event_id)
        .and_then(|e| e.interaction.as_ref())
        .expect("card exists");
    assert_eq!(card.status, InteractionStatus::Resolved);
    assert_eq!(card.response_summary.as_deref(), Some(summary.as_str()));
    assert!(card.response_payload.is_some());

    // Contrast: marking an unresolved pending interaction DOES transition it to Timeout
    let input2 = make_hook_input(json!({
        "session_id": "sess-timeout-ok",
        "hook_event_name": "PermissionRequest",
        "tool_name": "Bash",
        "tool_input": { "command": "echo hi" }
    }));
    let (id2, ev2, _qs2, _rx2) = state.register_blocking_event(&input2).await;
    state
        .mark_interaction_ended(&id2, InteractionStatus::Timeout, "已超时")
        .await;

    let session2 = state
        .get_session("sess-timeout-ok")
        .await
        .expect("session2 exists");
    assert_eq!(session2.status, SessionStatus::Idle);
    let card2 = session2
        .events
        .iter()
        .find(|e| e.id == ev2)
        .and_then(|e| e.interaction.as_ref())
        .expect("card2 exists");
    assert_eq!(card2.status, InteractionStatus::Timeout);
    assert_eq!(card2.response_summary.as_deref(), Some("已超时"));
}

#[tokio::test]
async fn test_app_state_sweep_sessions_preserves_active_waiter_and_evicts_after_idle() {
    let config = ServerConfig {
        dim_after_secs: 10,
        expire_after_secs: 20,
        ..ServerConfig::default()
    };
    let state = AppState::new(config);
    let mut sub = state.subscribe();

    let input = make_hook_input(json!({
        "session_id": "sess-sweep",
        "hook_event_name": "PermissionRequest",
        "tool_name": "Bash",
        "tool_input": { "command": "deploy.sh" }
    }));
    let (interaction_id, _event_id, _qs, rx) = state.register_blocking_event(&input).await;

    // Backdate last_event_at far past expire_after_secs while waiter is still active
    {
        let mut guard = state.inner.write().await;
        let session = guard.sessions.get_mut("sess-sweep").expect("session exists");
        session.last_event_at = now_millis().saturating_sub(120_000);
    }

    // Sweep must NOT evict or dim a session with an active in-flight blocking waiter
    state.sweep_sessions().await;
    let still_here = state
        .get_session("sess-sweep")
        .await
        .expect("session with active waiter must not be evicted");
    assert_eq!(still_here.status, SessionStatus::WaitingConfirmation);
    assert!(!still_here.is_dimmed);
    assert_eq!(state.stats().await, (1, 1));

    // Resolve the waiter so the session is no longer waiting on an in-flight request
    state
        .resolve_interaction(
            &interaction_id,
            UserResponsePayload {
                decision: Some("allow".to_string()),
                ..empty_response()
            },
        )
        .await
        .expect("resolve succeeds");
    let _ = rx.await.expect("waiter woken");

    // Simulate inactivity past dim_after_secs but below expire_after_secs -> dimmed (Stale)
    {
        let mut guard = state.inner.write().await;
        let session = guard.sessions.get_mut("sess-sweep").expect("session exists");
        session.last_event_at = now_millis().saturating_sub(15_000);
    }
    state.sweep_sessions().await;
    let dimmed = state
        .get_session("sess-sweep")
        .await
        .expect("session should still exist when only dimmed");
    assert_eq!(dimmed.status, SessionStatus::Stale);
    assert!(dimmed.is_dimmed);

    // Simulate inactivity past expire_after_secs -> evicted by sweep_sessions
    {
        let mut guard = state.inner.write().await;
        let session = guard.sessions.get_mut("sess-sweep").expect("session exists");
        session.last_event_at = now_millis().saturating_sub(120_000);
    }
    state.sweep_sessions().await;
    assert!(state.get_session("sess-sweep").await.is_none());
    assert_eq!(state.stats().await, (0, 0));

    // Verify a SessionRemoved { reason: "expired" } broadcast was emitted
    let mut saw_expired_removal = false;
    while let Ok(msg) = sub.try_recv() {
        if let RealtimeMessage::SessionRemoved { session_id, reason } = msg {
            if session_id == "sess-sweep" && reason == "expired" {
                saw_expired_removal = true;
            }
        }
    }
    assert!(
        saw_expired_removal,
        "expected SessionRemoved broadcast with reason='expired'"
    );
}

#[tokio::test]
async fn test_app_state_delete_session_removes_session_and_cancels_waiter() {
    let state = AppState::new(ServerConfig::default());
    let mut sub = state.subscribe();

    let input = make_hook_input(json!({
        "session_id": "sess-delete",
        "hook_event_name": "Elicitation",
        "questions": [
            {
                "header": "Confirm",
                "question": "Proceed?",
                "options": [{ "label": "Yes" }]
            }
        ]
    }));

    let (_interaction_id, event_id, _qs, rx) = state.register_blocking_event(&input).await;
    assert_eq!(state.stats().await, (1, 1));

    // Deleting the session returns true, removes the session, and cancels its pending waiter
    assert!(state.delete_session("sess-delete").await);
    assert!(state.get_session("sess-delete").await.is_none());
    assert_eq!(state.stats().await, (0, 0));

    // Pending waiter receiver wakes up immediately with RecvError (sender dropped)
    assert!(rx.await.is_err());

    // Verify broadcast emitted both cancelled InteractionUpdated and manual SessionRemoved
    let mut saw_cancelled_card = false;
    let mut saw_manual_removed = false;
    while let Ok(msg) = sub.try_recv() {
        match msg {
            RealtimeMessage::InteractionUpdated {
                session_id,
                event_id: ev_id,
                interaction,
                ..
            } if session_id == "sess-delete" && ev_id == event_id => {
                if interaction.status == InteractionStatus::Cancelled {
                    saw_cancelled_card = true;
                }
            }
            RealtimeMessage::SessionRemoved { session_id, reason }
                if session_id == "sess-delete" && reason == "manual" =>
            {
                saw_manual_removed = true;
            }
            _ => {}
        }
    }
    assert!(saw_cancelled_card, "expected InteractionUpdated(Cancelled)");
    assert!(saw_manual_removed, "expected SessionRemoved(manual)");

    // Second delete returns false
    assert!(!state.delete_session("sess-delete").await);
}

#[tokio::test]
async fn test_app_state_clear_sessions_removes_all_and_cancels_waiters() {
    let state = AppState::new(ServerConfig::default());
    let mut sub = state.subscribe();

    let make_elicitation = |session_id: &str| {
        make_hook_input(json!({
            "session_id": session_id,
            "hook_event_name": "Elicitation",
            "questions": [
                {
                    "header": "Confirm",
                    "question": "Proceed?",
                    "options": [{ "label": "Yes" }]
                }
            ]
        }))
    };

    // 两个会话，各持有一个等待确认的阻塞事件
    let (_id_a, event_a, _qs_a, rx_a) = state.register_blocking_event(&make_elicitation("sess-clear-a")).await;
    let (_id_b, event_b, _qs_b, rx_b) = state.register_blocking_event(&make_elicitation("sess-clear-b")).await;
    assert_eq!(state.stats().await, (2, 2));

    // 一键清空：返回移除数量，会话与 waiter 全部清掉
    assert_eq!(state.clear_sessions().await, 2);
    assert_eq!(state.stats().await, (0, 0));
    assert!(state.get_session("sess-clear-a").await.is_none());
    assert!(state.get_session("sess-clear-b").await.is_none());

    // 两个 waiter 均立即唤醒（sender dropped）
    assert!(rx_a.await.is_err());
    assert!(rx_b.await.is_err());

    // 广播：每个会话一条 Cancelled InteractionUpdated + 一条 manual SessionRemoved
    let mut removed = std::collections::HashSet::new();
    let mut cancelled = std::collections::HashSet::new();
    while let Ok(msg) = sub.try_recv() {
        match msg {
            RealtimeMessage::InteractionUpdated { session_id, event_id: ev_id, interaction, .. } => {
                if interaction.status == InteractionStatus::Cancelled {
                    cancelled.insert((session_id, ev_id));
                }
            }
            RealtimeMessage::SessionRemoved { session_id, reason } if reason == "manual" => {
                removed.insert(session_id);
            }
            _ => {}
        }
    }
    assert_eq!(removed.len(), 2, "expected SessionRemoved(manual) for both sessions");
    assert!(removed.contains("sess-clear-a") && removed.contains("sess-clear-b"));
    assert!(cancelled.contains(&("sess-clear-a".to_string(), event_a)));
    assert!(cancelled.contains(&("sess-clear-b".to_string(), event_b)));

    // 空状态下再清一次：无副作用，返回 0
    assert_eq!(state.clear_sessions().await, 0);
    assert_eq!(state.stats().await, (0, 0));
}

// ============================================================================
// N. Pre/Post 配对（tool_use_id）与模型叙事（优先级 1/2/3）单元测试
// ============================================================================

#[test]
fn test_extract_tool_use_id_claude_and_pi_alias() {
    // Claude Code: PreToolUse/PostToolUse 携带 tool_use_id（官方字段）
    let claude = make_hook_input(json!({
        "session_id": "s",
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_use_id": "toolu_01ABC123"
    }));
    assert_eq!(claude.extract_tool_use_id().as_deref(), Some("toolu_01ABC123"));

    // Pi Agent: toolCallId 别名归一化
    let pi = make_hook_input(json!({
        "session_id": "s",
        "hook_event_name": "tool_call",
        "toolName": "Bash",
        "toolCallId": "pi-call-42"
    }));
    assert_eq!(pi.extract_tool_use_id().as_deref(), Some("pi-call-42"));

    // PermissionRequest 等事件无 tool_use_id（官方确认不携带）
    let none = make_hook_input(json!({
        "session_id": "s",
        "hook_event_name": "PermissionRequest",
        "tool_name": "Bash"
    }));
    assert_eq!(none.extract_tool_use_id(), None);

    // 空字符串视为缺失
    let blank = make_hook_input(json!({
        "session_id": "s",
        "hook_event_name": "PostToolUse",
        "tool_use_id": "  "
    }));
    assert_eq!(blank.extract_tool_use_id(), None);
}

#[test]
fn test_extract_assistant_message_and_transcript_path() {
    // Stop 的 last_assistant_message（官方建议用该字段取最终 assistant 文本）
    let stop = make_hook_input(json!({
        "session_id": "s",
        "hook_event_name": "Stop",
        "last_assistant_message": "测试全部通过，任务完成。"
    }));
    assert_eq!(
        stop.extract_assistant_message().as_deref(),
        Some("测试全部通过，任务完成。")
    );

    // camelCase 别名
    let camel = make_hook_input(json!({
        "session_id": "s",
        "hook_event_name": "Stop",
        "lastAssistantMessage": "done"
    }));
    assert_eq!(camel.extract_assistant_message().as_deref(), Some("done"));

    // transcript_path 通用字段
    let with_path = make_hook_input(json!({
        "session_id": "s",
        "hook_event_name": "PreToolUse",
        "transcript_path": "/home/dev/.claude/projects/demo/s1.jsonl"
    }));
    assert_eq!(
        with_path.extract_transcript_path().as_deref(),
        Some("/home/dev/.claude/projects/demo/s1.jsonl")
    );

    // 不携带时为 None
    let bare = make_hook_input(json!({"session_id": "s", "hook_event_name": "Stop"}));
    assert_eq!(bare.extract_assistant_message(), None);
    assert_eq!(bare.extract_transcript_path(), None);
}

#[test]
fn test_assistant_narrative_summary_uses_message_text() {
    let input = make_hook_input(json!({
        "session_id": "s",
        "hook_event_name": "AssistantNarrative",
        "last_assistant_message": "我先看一下入口文件，再决定改动范围。"
    }));
    let summary = input.build_summary();
    assert!(summary.contains("入口文件"), "summary should carry text, got: {summary}");

    // 缺文本时的兜底
    let bare = make_hook_input(json!({
        "session_id": "s",
        "hook_event_name": "AssistantNarrative"
    }));
    assert_eq!(bare.build_summary(), "模型发言");
}

#[tokio::test]
async fn test_event_record_carries_tool_use_id_and_assistant_message() {
    let state = AppState::new(ServerConfig::default());

    let pre = state
        .record_event(&make_hook_input(json!({
            "session_id": "sess-pair",
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "tool_use_id": "toolu_pair_01",
            "tool_input": { "command": "cargo test" }
        })))
        .await;
    assert_eq!(pre.tool_use_id.as_deref(), Some("toolu_pair_01"));
    assert_eq!(pre.assistant_message, None);

    let post = state
        .record_event(&make_hook_input(json!({
            "session_id": "sess-pair",
            "hook_event_name": "PostToolUse",
            "tool_name": "Bash",
            "tool_use_id": "toolu_pair_01",
            "tool_response": { "stdout": "test result: ok" }
        })))
        .await;
    assert_eq!(post.tool_use_id.as_deref(), Some("toolu_pair_01"));

    let stop = state
        .record_event(&make_hook_input(json!({
            "session_id": "sess-pair",
            "hook_event_name": "Stop",
            "stop_reason": "end_turn",
            "last_assistant_message": "全部完成，共修改 3 个文件。"
        })))
        .await;
    assert_eq!(
        stop.assistant_message.as_deref(),
        Some("全部完成，共修改 3 个文件。")
    );

    // raw（透传原始载荷）同样保留 tool_use_id，兼容前端 fallback 读取
    assert_eq!(stop.raw["last_assistant_message"], json!("全部完成，共修改 3 个文件。"));
}

#[tokio::test]
async fn test_event_record_truncates_oversized_raw_and_detail() {
    let state = AppState::new(ServerConfig::default());
    // 40KB stdout，超过 32KB 预算
    let big_output = "x".repeat(40 * 1024);
    let ev = state
        .record_event(&make_hook_input(json!({
            "session_id": "sess-truncate",
            "hook_event_name": "PostToolUse",
            "tool_name": "Bash",
            "tool_use_id": "toolu_trunc_01",
            "tool_response": { "stdout": big_output }
        })))
        .await;

    let resp = &ev.raw["tool_response"];
    assert_eq!(resp["_truncated"], json!(true), "oversized tool_response should be marked truncated");
    assert!(
        resp["original_bytes"].as_u64().unwrap() > 32 * 1024,
        "original_bytes should record the true size"
    );
    // preview 是截断后的字符串，整体载荷不再包含 40KB 原文
    assert!(resp["preview"].as_str().unwrap().chars().count() <= 2049);
    let serialized = serde_json::to_string(&ev.raw).unwrap();
    assert!(serialized.len() < 16 * 1024, "raw should stay well under budget, got {} bytes", serialized.len());

    // 小载荷原样保留
    let ev2 = state
        .record_event(&make_hook_input(json!({
            "session_id": "sess-truncate",
            "hook_event_name": "PostToolUse",
            "tool_name": "Bash",
            "tool_response": { "stdout": "ok" }
        })))
        .await;
    assert_eq!(ev2.raw["tool_response"]["stdout"], json!("ok"));
    assert!(ev2.raw["tool_response"].get("_truncated").is_none());
}

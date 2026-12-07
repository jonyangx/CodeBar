use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

fn default_session_id() -> String {
    "default-session".to_string()
}

/// Distinguished CLI / Agent source type on each session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Claude,
    Pi,
    Agy,
    Unknown,
}

impl AgentKind {
    pub fn default_client_name(self) -> &'static str {
        match self {
            AgentKind::Claude => "claude-cli",
            AgentKind::Pi => "pi-agent",
            AgentKind::Agy => "agy-cli",
            AgentKind::Unknown => "agent-cli",
        }
    }

    pub fn from_hint(hint: &str) -> Option<Self> {
        let lower = hint.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        if lower == "agy"
            || lower.starts_with("agy-")
            || lower.starts_with("agy_")
            || lower.contains("antigravity")
        {
            return Some(AgentKind::Agy);
        }
        if lower == "pi"
            || lower.starts_with("pi-")
            || lower.starts_with("pi_")
            || lower.contains("pi-agent")
            || lower.contains("pi_agent")
            || lower.contains("pi-coding-agent")
        {
            return Some(AgentKind::Pi);
        }
        if lower.contains("claude") {
            return Some(AgentKind::Claude);
        }
        None
    }
}

/// Input from Claude CLI / Pi Agent CLI / Antigravity (AGY) hook.
///
/// Uses a lenient custom `Deserialize` implementation so:
/// - AGY camelCase protojson (`conversationId`, `hookEventName`, `toolCall.{id,name,args}`,
///   `workspacePaths`, `terminationReason`, ...) is normalized automatically;
/// - Colliding aliases (e.g. `type` + `hook_event_name`, or `conversationId` + `session_id`)
///   never trigger serde duplicate-field 422 rejections;
/// - Non-string `error`/`message` objects are stringified safely instead of 422.
#[derive(Debug, Clone, Serialize)]
pub struct HookInput {
    pub session_id: String,
    pub hook_event_name: String,
    pub tool_name: Option<String>,
    pub tool_input: Option<HashMap<String, serde_json::Value>>,
    pub tool_response: Option<HashMap<String, serde_json::Value>>,
    pub permission_data: Option<PermissionData>,
    pub notification_data: Option<NotificationData>,
    pub cwd: Option<String>,
    /// Elicitation / AskUserQuestion / Pi ask_user / AGY ask_question questions
    pub questions: Option<Vec<ElicitationQuestion>>,
    /// Stop / turn_end / agent_end / AGY terminationReason
    pub stop_reason: Option<String>,
    pub message_count: Option<u32>,
    /// Optional top-level prompt (Claude Code UserPromptSubmit / Pi input text)
    pub prompt: Option<String>,
    /// Optional top-level message (Claude Code Notification / Pi Agent log)
    pub message: Option<String>,
    /// Optional top-level notification_type
    pub notification_type: Option<String>,
    /// Optional top-level error (PostToolUseFailure / AGY PostToolUse error / Pi tool_result error)
    pub error: Option<String>,
    /// Optional client/source identifier (e.g. "claude-cli", "pi-agent", "agy-cli")
    pub client: Option<String>,
    /// Extra fields preserved for display and extensibility (AGY/Pi/Claude custom payloads)
    #[serde(flatten)]
    pub extra: HashMap<String, serde_json::Value>,
}

fn take_non_empty_str(map: &mut serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> Option<String> {
    let mut found = None;
    for key in keys {
        if let Some(val) = map.remove(*key) {
            if found.is_none() {
                if let Some(s) = val.as_str() {
                    if !s.trim().is_empty() {
                        found = Some(s.to_string());
                    }
                }
            }
        }
    }
    found
}

fn peek_non_empty_str(map: &serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(s) = map.get(*key).and_then(|v| v.as_str()) {
            if !s.trim().is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn take_lenient_text(map: &mut serde_json::Map<String, serde_json::Value>, key: &str) -> Option<String> {
    let val = map.remove(key)?;
    match val {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => {
            if s.trim().is_empty() {
                None
            } else {
                Some(s)
            }
        }
        other => Some(truncate_chars(&other.to_string(), 2000)),
    }
}

fn take_object_map(
    map: &mut serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
) -> Option<HashMap<String, serde_json::Value>> {
    for key in keys {
        if matches!(map.get(*key), Some(serde_json::Value::Object(_))) {
            if let Some(serde_json::Value::Object(obj)) = map.remove(*key) {
                return Some(obj.into_iter().collect());
            }
        }
    }
    None
}

impl<'de> Deserialize<'de> for HookInput {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let mut map = match value {
            serde_json::Value::Object(m) => m,
            _ => return Err(serde::de::Error::custom("HookInput must be a JSON object")),
        };

        // Preserve AGY marker keys (`conversationId`, `hookEventName`, `terminationReason`,
        // `toolCall`, `workspacePaths`) in `extra` so agent detection and raw inspection retain them.
        let session_id = take_non_empty_str(&mut map, &["session_id", "sessionId"])
            .or_else(|| peek_non_empty_str(&map, &["conversationId"]))
            .unwrap_or_else(default_session_id);

        let hook_event_name = take_non_empty_str(&mut map, &["hook_event_name", "hook_event", "event"])
            .or_else(|| peek_non_empty_str(&map, &["hookEventName"]))
            .or_else(|| take_non_empty_str(&mut map, &["type"]))
            .ok_or_else(|| serde::de::Error::missing_field("hook_event_name"))?;

        let agy_tool_call = map
            .get("toolCall")
            .or_else(|| map.get("tool_call"))
            .and_then(|v| v.as_object())
            .cloned();

        let tool_name = take_non_empty_str(&mut map, &["tool_name", "toolName"]).or_else(|| {
            agy_tool_call
                .as_ref()
                .and_then(|tc| tc.get("name"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string())
        });

        let tool_input = take_object_map(&mut map, &["tool_input", "input"]).or_else(|| {
            agy_tool_call
                .as_ref()
                .and_then(|tc| tc.get("args"))
                .and_then(|v| v.as_object())
                .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        });

        let tool_response = take_object_map(&mut map, &["tool_response", "result", "details"]);

        let permission_data = match map.get("permission_data") {
            Some(v) if !v.is_null() => match serde_json::from_value::<PermissionData>(v.clone()) {
                Ok(pd) => {
                    map.remove("permission_data");
                    Some(pd)
                }
                Err(_) => None,
            },
            Some(_) => {
                map.remove("permission_data");
                None
            }
            None => None,
        };

        let notification_data = match map.get("notification_data") {
            Some(v) if !v.is_null() => match serde_json::from_value::<NotificationData>(v.clone()) {
                Ok(nd) => {
                    map.remove("notification_data");
                    Some(nd)
                }
                Err(_) => None,
            },
            Some(_) => {
                map.remove("notification_data");
                None
            }
            None => None,
        };

        let cwd = take_non_empty_str(&mut map, &["cwd"]).or_else(|| {
            map.get("workspacePaths")
                .and_then(|v| v.as_array())
                .and_then(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str())
                        .find(|s| !s.trim().is_empty())
                        .map(|s| s.to_string())
                })
        });

        let questions = match map.get("questions") {
            Some(v) if !v.is_null() => match serde_json::from_value::<Vec<ElicitationQuestion>>(v.clone()) {
                Ok(qs) => {
                    map.remove("questions");
                    Some(qs)
                }
                Err(_) => None,
            },
            Some(_) => {
                map.remove("questions");
                None
            }
            None => None,
        };

        let stop_reason = take_non_empty_str(&mut map, &["stop_reason", "stopReason", "termination_reason"])
            .or_else(|| peek_non_empty_str(&map, &["terminationReason"]));

        let message_count = ["message_count", "messageCount"].iter().find_map(|key| {
            map.remove(*key)
                .and_then(|v| v.as_u64())
                .and_then(|n| u32::try_from(n).ok())
        });

        let prompt = take_non_empty_str(&mut map, &["prompt", "text"]);
        let message = take_lenient_text(&mut map, "message");
        let notification_type = take_non_empty_str(&mut map, &["notification_type"]);
        let error = take_lenient_text(&mut map, "error");
        let client = take_non_empty_str(&mut map, &["client", "agent", "agent_kind"]);

        // Clean out explicit null values for standard optional fields if left behind
        for k in ["tool_input", "tool_response", "cwd", "prompt", "notification_type", "client"] {
            if matches!(map.get(k), Some(serde_json::Value::Null)) {
                map.remove(k);
            }
        }

        Ok(HookInput {
            session_id,
            hook_event_name,
            tool_name,
            tool_input,
            tool_response,
            permission_data,
            notification_data,
            cwd,
            questions,
            stop_reason,
            message_count,
            prompt,
            message,
            notification_type,
            error,
            client,
            extra: map.into_iter().collect(),
        })
    }
}

/// Elicitation question structure (for AskUserQuestion)
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ElicitationQuestion {
    pub question: String,
    #[serde(default)]
    pub header: String,
    #[serde(default, alias = "multiSelect", alias = "is_multi_select")]
    pub multi_select: bool,
    #[serde(default)]
    pub options: Vec<ElicitationOption>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ElicitationOption {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// Permission request data
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PermissionData {
    pub tool_name: String,
    pub action: String,
    #[serde(default)]
    pub details: Option<String>,
}

/// Notification data (can be ask or plain notification)
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NotificationData {
    pub message: String,
    #[serde(rename = "type", default)]
    pub notification_type: Option<String>,
    #[serde(default)]
    pub options: Option<Vec<String>>,
}

impl NotificationData {
    pub fn is_ask(&self) -> bool {
        self.notification_type
            .as_deref()
            .map(|t| t.eq_ignore_ascii_case("ask") || t == "elicitation_dialog")
            .unwrap_or(false)
    }
}

/// Output returned to Claude CLI / Pi Agent CLI (camelCase per Claude hooks spec & cc-island)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookOutput {
    /// true = continue execution, false = block/stop
    #[serde(rename = "continue")]
    pub continue_exec: bool,
    /// Decision type: allow | deny | block | ask
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    /// Reason for decision
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Message displayed in CLI UI
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_message: Option<String>,
    /// Suppress hook output in CLI verbose mode
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suppress_output: Option<bool>,
    /// Event-specific output
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hook_specific_output: Option<HookSpecificOutput>,
}

/// Hook-specific output structure (camelCase)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookSpecificOutput {
    pub hook_event_name: String,
    /// Additional context injected into model context
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_context: Option<String>,
    /// PreToolUse: allow | deny | ask | defer
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_decision: Option<String>,
    /// PreToolUse: reason for permission decision
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_decision_reason: Option<String>,
    /// PreToolUse: modified tool input
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_input: Option<serde_json::Value>,
    /// PermissionRequest: decision object {behavior, updatedInput, message, interrupt}
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<DecisionOutput>,
    /// Elicitation: accept | decline | cancel
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// Elicitation: form response payload
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<serde_json::Value>,
}

/// PermissionRequest decision output (camelCase)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionOutput {
    /// allow | deny
    pub behavior: String,
    /// Modified tool input (for AskUserQuestion: questions + answers)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_input: Option<serde_json::Value>,
    /// Message shown when denied
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Whether to interrupt Claude on deny
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interrupt: Option<bool>,
}

/// Output returned to Antigravity (AGY) hooks (protojson camelCase per AGY hooks.json contract).
///
/// Only includes fields valid in AGY hook response schemas so strict protojson parsers
/// never reject unknown fields like Claude's `continue`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyHookOutput {
    /// PreToolUse ("allow" | "deny" | "ask" | "force_ask") or Stop ("continue" | "allow")
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    /// Explanation shown to the user/agent (PreToolUse) or injected on continuation (Stop)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// PreToolUse: temporary permission grants
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_overrides: Option<Vec<String>>,
    /// PreToolUse: shallow argument overwrite
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<serde_json::Value>,
    /// PostToolUse: tool result replacement
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overwrite_result: Option<String>,
    /// SessionStart / PreInvocation / PostInvocation: steps to inject
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inject_steps: Option<Vec<serde_json::Value>>,
    /// PreInvocation / PostInvocation: "terminate" | "force_continue" | ""
    #[serde(skip_serializing_if = "Option::is_none")]
    pub termination_behavior: Option<String>,
}

/// Wire-level JSON response returned by Codebar `/hook*` endpoints.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HookResponse {
    Claude(HookOutput),
    Agy(AgyHookOutput),
}

impl HookResponse {
    pub fn continue_for(input: &HookInput) -> Self {
        if input.infer_agent_kind() == AgentKind::Agy {
            Self::Agy(build_agy_continue_output(&input.hook_event_name))
        } else {
            Self::Claude(build_continue_output())
        }
    }

    pub fn for_user_response(
        input: &HookInput,
        questions: &[ElicitationQuestion],
        response: &UserResponsePayload,
    ) -> Self {
        if input.infer_agent_kind() == AgentKind::Agy {
            Self::Agy(build_agy_hook_output(input, questions, response))
        } else {
            Self::Claude(build_hook_output(input, questions, response))
        }
    }

    pub fn timeout_for(input: &HookInput, timeout_secs: u64) -> Self {
        if input.infer_agent_kind() == AgentKind::Agy {
            Self::Agy(build_agy_timeout_output(&input.hook_event_name, timeout_secs))
        } else {
            Self::Claude(build_timeout_output(&input.hook_event_name, timeout_secs))
        }
    }

    pub fn is_continue(&self) -> bool {
        match self {
            HookResponse::Claude(out) => out.continue_exec,
            HookResponse::Agy(out) => {
                !matches!(out.decision.as_deref(), Some("deny"))
                    && !matches!(out.termination_behavior.as_deref(), Some("terminate"))
            }
        }
    }
}

/// User confirmation payload submitted from the browser UI (or POST /response)
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct UserResponsePayload {
    /// Optional popup_id for /response compatibility
    #[serde(default)]
    pub popup_id: Option<String>,
    /// Decision: "allow" | "deny" | "accept" | "decline" | "cancel"
    #[serde(default)]
    pub decision: Option<String>,
    /// Single free-text answer (optional)
    #[serde(default)]
    pub answer: Option<String>,
    /// Selected/typed answers per question (parallel to questions vec)
    #[serde(default)]
    pub answers: Option<Vec<Vec<String>>>,
    /// Optional user-provided reason or comment
    #[serde(default)]
    pub reason: Option<String>,
}

impl HookInput {
    /// Infer whether this hook event originates from Claude CLI, Pi Agent CLI, or Antigravity (AGY).
    pub fn infer_agent_kind(&self) -> AgentKind {
        // 1. Explicit client/agent field
        if let Some(c) = &self.client {
            if let Some(kind) = AgentKind::from_hint(c) {
                return kind;
            }
        }
        // 2. Explicit source field in extra
        if let Some(src) = self.extra.get("source").and_then(|v| v.as_str()) {
            if let Some(kind) = AgentKind::from_hint(src) {
                return kind;
            }
        }
        // 3. Native Pi Agent snake_case event names
        if matches!(
            self.hook_event_name.as_str(),
            "session_start"
                | "session_shutdown"
                | "input"
                | "before_agent_start"
                | "agent_start"
                | "agent_end"
                | "turn_start"
                | "turn_end"
                | "tool_call"
                | "tool_result"
                | "session_before_compact"
                | "session_compact"
                | "user_bash"
                | "model_select"
                | "ask_user"
                | "permission_request"
                | "elicitation"
                | "confirm"
        ) {
            return AgentKind::Pi;
        }
        // 4. Native Pi Agent payload signatures (toolCallId, turnIndex)
        if self.extra.contains_key("toolCallId") || self.extra.contains_key("turnIndex") {
            return AgentKind::Pi;
        }
        // 5. Native Antigravity (AGY) lifecycle events & protojson payload signatures
        if matches!(
            self.hook_event_name.as_str(),
            "PreInvocation" | "PostInvocation"
        ) || self.has_agy_signature()
        {
            return AgentKind::Agy;
        }
        // 6. Claude Code signatures (transcript_path, permission_mode, PascalCase hook events)
        if self.extra.contains_key("transcript_path")
            || self.extra.contains_key("permission_mode")
            || matches!(
                self.hook_event_name.as_str(),
                "SessionStart"
                    | "SessionEnd"
                    | "UserPromptSubmit"
                    | "PreToolUse"
                    | "PostToolUse"
                    | "PostToolUseFailure"
                    | "PermissionRequest"
                    | "Elicitation"
                    | "AskUserQuestion"
                    | "PreCompact"
                    | "PostCompact"
                    | "SubagentStart"
                    | "SubagentStop"
                    | "Stop"
                    | "Notification"
            )
        {
            return AgentKind::Claude;
        }

        AgentKind::Unknown
    }

    fn has_agy_signature(&self) -> bool {
        const AGY_KEYS: &[&str] = &[
            "conversationId",
            "hookEventName",
            "toolCall",
            "tool_call",
            "workspacePaths",
            "artifactDirectoryPath",
            "lastUserInput",
            "modelName",
            "stepIdx",
            "invocationNum",
            "initialNumSteps",
            "executionNum",
            "terminationReason",
            "fullyIdle",
            "continuationActive",
        ];
        if AGY_KEYS.iter().any(|k| self.extra.contains_key(*k)) {
            return true;
        }
        if let Some(tp) = self.extract_transcript_path() {
            let lower = tp.to_ascii_lowercase();
            if lower.contains("antigravity") {
                return true;
            }
        }
        false
    }

    /// Whether a Pi `tool_result` (or Claude `PostToolUseFailure`) represents an error.
    pub fn is_tool_error(&self) -> bool {
        if self.hook_event_name == "PostToolUseFailure" {
            return true;
        }
        if self.error.as_ref().map(|e| !e.trim().is_empty()).unwrap_or(false) {
            return true;
        }
        self.extra
            .get("isError")
            .or_else(|| self.extra.get("is_error"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// Extract Pi Agent `content` field (string or array of `{type: "text", text: "..."}`).
    pub fn extract_pi_content(&self) -> Option<String> {
        let val = self.extra.get("content")?;
        if let Some(s) = val.as_str() {
            if !s.trim().is_empty() {
                return Some(s.to_string());
            }
        }
        if let Some(arr) = val.as_array() {
            let texts: Vec<&str> = arr
                .iter()
                .filter_map(|item| item.get("text").and_then(|t| t.as_str()))
                .filter(|t| !t.trim().is_empty())
                .collect();
            if !texts.is_empty() {
                return Some(texts.join("\n"));
            }
        }
        None
    }

    /// Whether this hook event requires interactive user confirmation (holding the HTTP request).
    pub fn is_blocking(&self) -> bool {
        let ev = self.hook_event_name.as_str();
        if matches!(
            ev,
            "PermissionRequest"
                | "Elicitation"
                | "AskUserQuestion"
                | "permission_request"
                | "elicitation"
                | "ask_user"
                | "confirm"
        ) {
            return true;
        }
        if ev == "tool_call"
            && matches!(
                self.tool_name.as_deref(),
                Some("ask_user") | Some("AskUserQuestion")
            )
        {
            return true;
        }
        if ev == "Notification" {
            if self
                .notification_data
                .as_ref()
                .map(|n| n.is_ask())
                .unwrap_or(false)
            {
                return true;
            }
            if matches!(
                self.notification_type.as_deref(),
                Some("ask") | Some("elicitation_dialog")
            ) {
                return true;
            }
        }
        // Allow Pi Agent CLI or custom hooks to explicitly request blocking confirmation
        if self
            .extra
            .get("blocking")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return true;
        }
        false
    }

    /// Whether this blocking event should render as an Ask/Questions card instead of a Permission card.
    pub fn is_ask_event(&self) -> bool {
        let ev = self.hook_event_name.as_str();
        if matches!(
            ev,
            "Elicitation" | "AskUserQuestion" | "elicitation" | "ask_user" | "confirm"
        ) {
            return true;
        }
        if matches!(
            ev,
            "PermissionRequest" | "permission_request" | "tool_call" | "PreToolUse"
        ) && matches!(
            self.tool_name.as_deref(),
            Some("AskUserQuestion") | Some("ask_user") | Some("ask_question")
        ) {
            return true;
        }
        if ev == "Notification"
            && (self
                .notification_data
                .as_ref()
                .map(|n| n.is_ask())
                .unwrap_or(false)
                || matches!(
                    self.notification_type.as_deref(),
                    Some("ask") | Some("elicitation_dialog")
                ))
        {
            return true;
        }
        if self.questions.as_ref().map(|q| !q.is_empty()).unwrap_or(false) {
            return true;
        }
        false
    }

    /// Extract normalized questions for AskUserQuestion / Elicitation / ask Notification.
    pub fn extract_questions(&self) -> Vec<ElicitationQuestion> {
        // 1. Direct top-level questions field
        if let Some(qs) = &self.questions {
            if !qs.is_empty() {
                return qs.clone();
            }
        }

        // 2. tool_input.questions (Claude Code AskUserQuestion via PermissionRequest)
        if let Some(ti) = &self.tool_input {
            if let Some(arr) = ti.get("questions").and_then(|v| v.as_array()) {
                let parsed: Vec<ElicitationQuestion> = arr
                    .iter()
                    .map(|q| {
                        let header = q
                            .get("header")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let question = q
                            .get("question")
                            .and_then(|v| v.as_str())
                            .unwrap_or("请选择或确认")
                            .to_string();
                        let multi_select = q
                            .get("multiSelect")
                            .or_else(|| q.get("multi_select"))
                            .or_else(|| q.get("is_multi_select"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let options = q
                            .get("options")
                            .and_then(|v| v.as_array())
                            .map(|opts| {
                                opts.iter()
                                    .map(|o| {
                                        if let Some(s) = o.as_str() {
                                            ElicitationOption {
                                                label: s.to_string(),
                                                description: None,
                                            }
                                        } else {
                                            ElicitationOption {
                                                label: o
                                                    .get("label")
                                                    .and_then(|l| l.as_str())
                                                    .unwrap_or("")
                                                    .to_string(),
                                                description: o
                                                    .get("description")
                                                    .and_then(|d| d.as_str())
                                                    .map(|s| s.to_string()),
                                            }
                                        }
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        ElicitationQuestion {
                            question,
                            header,
                            multi_select,
                            options,
                        }
                    })
                    .collect();
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }

        // 3. Notification ask format
        if let Some(n) = &self.notification_data {
            return vec![ElicitationQuestion {
                header: "确认提示".to_string(),
                question: n.message.clone(),
                multi_select: false,
                options: n
                    .options
                    .as_ref()
                    .map(|opts| {
                        opts.iter()
                            .map(|o| ElicitationOption {
                                label: o.clone(),
                                description: None,
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            }];
        }

        // 4. Fallback using top-level message
        if let Some(msg) = &self.message {
            return vec![ElicitationQuestion {
                header: "确认".to_string(),
                question: msg.clone(),
                multi_select: false,
                options: vec![],
            }];
        }

        vec![]
    }

    /// Extract permission metadata for PermissionRequest confirmation cards.
    pub fn extract_permission_data(&self) -> PermissionData {
        if let Some(pd) = &self.permission_data {
            return pd.clone();
        }

        let tool_name = self
            .tool_name
            .clone()
            .unwrap_or_else(|| self.hook_event_name.clone());

        if let Some(ti) = &self.tool_input {
            let description = ti
                .get("description")
                .or_else(|| ti.get("Description"))
                .or_else(|| ti.get("toolSummary"))
                .or_else(|| ti.get("Role"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string());
            let command = ti
                .get("command")
                .or_else(|| ti.get("CommandLine"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string());
            let file_path = ti
                .get("file_path")
                .or_else(|| ti.get("path"))
                .or_else(|| ti.get("Path"))
                .or_else(|| ti.get("TargetFile"))
                .or_else(|| ti.get("AbsolutePath"))
                .or_else(|| ti.get("DirectoryPath"))
                .or_else(|| ti.get("SearchPath"))
                .or_else(|| ti.get("SearchDirectory"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string());
            let url = ti
                .get("url")
                .or_else(|| ti.get("Url"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string());

            let action = description
                .clone()
                .or_else(|| command.clone())
                .or_else(|| file_path.clone())
                .or_else(|| url.clone())
                .unwrap_or_else(|| {
                    let s = serde_json::to_string(ti).unwrap_or_else(|_| "{}".to_string());
                    truncate_chars(&s, 160)
                });

            let details = if description.is_some() {
                command.or(file_path).or(url)
            } else {
                None
            };

            PermissionData {
                tool_name,
                action,
                details,
            }
        } else {
            PermissionData {
                tool_name,
                action: self
                    .message
                    .clone()
                    .or_else(|| self.extract_agy_last_user_input())
                    .unwrap_or_else(|| "请求执行操作，等待用户确认".to_string()),
                details: None,
            }
        }
    }

    /// Extract project name from cwd, AGY workspacePaths, or tool_input path fallback.
    pub fn extract_project_name(&self) -> String {
        if let Some(cwd) = &self.cwd {
            if let Some(name) = Path::new(cwd).file_name().and_then(|n| n.to_str()) {
                if !name.is_empty() {
                    return name.to_string();
                }
            }
        }
        if let Some(ws) = self
            .extra
            .get("workspacePaths")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.iter().filter_map(|v| v.as_str()).find(|s| !s.trim().is_empty()))
        {
            if let Some(name) = Path::new(ws).file_name().and_then(|n| n.to_str()) {
                if !name.is_empty() {
                    return name.to_string();
                }
            }
        }
        if let Some(ti) = &self.tool_input {
            for key in [
                "file_path",
                "path",
                "Path",
                "TargetFile",
                "AbsolutePath",
                "DirectoryPath",
                "SearchPath",
                "SearchDirectory",
            ] {
                if let Some(path) = ti.get(key).and_then(|v| v.as_str()) {
                    if let Some(name) = Path::new(path).file_name().and_then(|n| n.to_str()) {
                        if !name.is_empty() {
                            return name.to_string();
                        }
                    }
                }
            }
        }
        self.session_id.chars().take(12).collect()
    }

    /// Extract user prompt text if present (top-level or inside tool_input).
    pub fn extract_prompt(&self) -> Option<String> {
        if let Some(p) = &self.prompt {
            if !p.trim().is_empty() {
                return Some(p.clone());
            }
        }
        self.tool_input
            .as_ref()
            .and_then(|ti| ti.get("prompt"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    }

    /// First non-empty string among the given extra-field keys.
    fn extra_str_field(&self, keys: &[&str]) -> Option<String> {
        for key in keys {
            if let Some(v) = self.extra.get(*key).and_then(|v| v.as_str()) {
                let trimmed = v.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        None
    }

    /// Claude Code PreToolUse/PostToolUse 的 `tool_use_id`（Pi 别名 `toolCallId`，AGY 嵌套 `toolCall.id`）。
    /// 同一次工具调用的 Pre/Post 事件凭此精确配对（优先级 1）。
    pub fn extract_tool_use_id(&self) -> Option<String> {
        self.extra_str_field(&["tool_use_id", "toolCallId"])
            .or_else(|| {
                self.extra
                    .get("toolCall")
                    .or_else(|| self.extra.get("tool_call"))
                    .and_then(|v| v.get("id"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
    }

    /// AGY 通用字段：`lastUserInput`。
    pub fn extract_agy_last_user_input(&self) -> Option<String> {
        self.extra_str_field(&["lastUserInput", "last_user_input"])
    }

    /// AGY 通用字段：`modelName`。
    pub fn extract_model_name(&self) -> Option<String> {
        self.extra_str_field(&["modelName", "model_name"])
    }

    /// Stop / SubagentStop 携带的最终 assistant 文本（`last_assistant_message`）。
    /// 官方建议用它而非解析 transcript（transcript 异步写入可能滞后）。
    pub fn extract_assistant_message(&self) -> Option<String> {
        self.extra_str_field(&["last_assistant_message", "lastAssistantMessage"])
    }

    /// Claude Code 通用字段：会话 transcript JSONL 路径（优先级 3 增量叙事源）。
    pub fn extract_transcript_path(&self) -> Option<String> {
        self.extra_str_field(&["transcript_path", "transcriptPath"])
    }

    /// Build a concise human-readable summary for the timeline bubble.
    pub fn build_summary(&self) -> String {
        match self.hook_event_name.as_str() {
            "SessionStart" | "session_start" => match &self.cwd {
                Some(cwd) => format!("会话启动 · {}", cwd),
                None => "会话启动".to_string(),
            },
            "SessionEnd" | "session_shutdown" => "会话结束".to_string(),
            // 优先级 3 合成事件：transcript 增量叙事（模型在工具调用间说的话）
            "AssistantNarrative" => self
                .extract_assistant_message()
                .map(|p| truncate_chars(&p, 180))
                .unwrap_or_else(|| "模型发言".to_string()),
            "UserPromptSubmit" | "input" | "before_agent_start" => self
                .extract_prompt()
                .map(|p| truncate_chars(&p, 240))
                .unwrap_or_else(|| "提交用户提示".to_string()),
            "agent_start" => "Agent 开始处理".to_string(),
            "turn_start" => {
                if let Some(idx) = self.extra.get("turnIndex").and_then(|v| v.as_u64()) {
                    format!("第 {} 轮推理开始", idx + 1)
                } else {
                    "新一轮推理开始".to_string()
                }
            }
            "turn_end" | "agent_end" => {
                let reason = self.stop_reason.as_deref().unwrap_or("completed");
                if self.hook_event_name == "turn_end" {
                    format!("本轮推理结束 ({})", reason)
                } else {
                    format!("Agent 执行完成 ({})", reason)
                }
            }
            "PreToolUse" | "tool_call" => {
                let tool = self.tool_name.as_deref().unwrap_or("Tool");
                let detail = extract_tool_detail(&self.tool_input);
                if detail.is_empty() {
                    format!("调用工具 {}", tool)
                } else {
                    format!("{}: {}", tool, truncate_chars(&detail, 200))
                }
            }
            "PostToolUse" | "tool_result" => {
                let tool = self.tool_name.as_deref().unwrap_or("Tool");
                let out = self
                    .extract_pi_content()
                    .unwrap_or_else(|| extract_tool_response_preview(&self.tool_response));
                if self.is_tool_error() {
                    let err = self
                        .error
                        .clone()
                        .filter(|e| !e.trim().is_empty())
                        .or_else(|| if out.is_empty() { None } else { Some(out) })
                        .unwrap_or_else(|| "工具执行失败".to_string());
                    format!("{} 失败: {}", tool, truncate_chars(&err, 200))
                } else if out.is_empty() {
                    format!("{} 执行完成", tool)
                } else {
                    format!("{} 完成 · {}", tool, truncate_chars(&out, 200))
                }
            }
            "PostToolUseFailure" => {
                let tool = self.tool_name.as_deref().unwrap_or("Tool");
                let err = self
                    .error
                    .clone()
                    .or_else(|| {
                        self.tool_response
                            .as_ref()
                            .and_then(|tr| tr.get("error").or_else(|| tr.get("output")))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                    })
                    .unwrap_or_else(|| "工具执行失败".to_string());
                format!("{} 失败: {}", tool, truncate_chars(&err, 200))
            }
            "user_bash" => {
                let cmd = self
                    .extra
                    .get("command")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| extract_tool_detail(&self.tool_input));
                if cmd.is_empty() {
                    "用户执行 Shell 命令".to_string()
                } else {
                    format!("! {}", truncate_chars(&cmd, 200))
                }
            }
            "model_select" => {
                let model = self
                    .extra
                    .get("model")
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|id| id.as_str())))
                    .unwrap_or("unknown");
                format!("切换模型: {}", model)
            }
            "PermissionRequest" | "permission_request" => {
                if matches!(
                    self.tool_name.as_deref(),
                    Some("AskUserQuestion") | Some("ask_user")
                ) {
                    let qs = self.extract_questions();
                    if let Some(first) = qs.first() {
                        format!("等待用户回答: {}", truncate_chars(&first.question, 120))
                    } else {
                        "等待用户回答问题 (AskUserQuestion)".to_string()
                    }
                } else {
                    let pd = self.extract_permission_data();
                    format!("请求权限 [{}]: {}", pd.tool_name, truncate_chars(&pd.action, 140))
                }
            }
            "Elicitation" | "AskUserQuestion" | "elicitation" | "ask_user" | "confirm" => {
                let qs = self.extract_questions();
                if let Some(first) = qs.first() {
                    format!("等待用户确认: {}", truncate_chars(&first.question, 120))
                } else {
                    format!("等待用户输入 ({})", self.hook_event_name)
                }
            }
            "Notification" => {
                let msg = self
                    .notification_data
                    .as_ref()
                    .map(|n| n.message.as_str())
                    .or(self.message.as_deref())
                    .unwrap_or("系统通知");
                truncate_chars(msg, 220)
            }
            "PreInvocation" => {
                let inv_num = self.extra.get("invocationNum").and_then(|v| v.as_u64());
                let model = self.extract_model_name();
                let user_input = self.extract_agy_last_user_input();
                let prefix = match inv_num {
                    Some(n) if n > 0 => format!("第 {} 次模型调用", n),
                    _ => "模型调用前".to_string(),
                };
                if inv_num.unwrap_or(0) <= 1 {
                    if let Some(ui) = user_input {
                        format!("{} · {}", prefix, truncate_chars(&ui, 180))
                    } else if let Some(m) = model {
                        format!("{} ({})", prefix, m)
                    } else {
                        prefix
                    }
                } else if let Some(m) = model {
                    format!("{} ({})", prefix, m)
                } else {
                    prefix
                }
            }
            "PostInvocation" => {
                let inv_num = self.extra.get("invocationNum").and_then(|v| v.as_u64());
                let model = self.extract_model_name();
                let prefix = match inv_num {
                    Some(n) if n > 0 => format!("第 {} 次模型调用完成", n),
                    _ => "模型调用完成".to_string(),
                };
                if let Some(m) = model {
                    format!("{} ({})", prefix, m)
                } else {
                    prefix
                }
            }
            "Stop" => {
                let reason = self.stop_reason.as_deref().unwrap_or("end_turn");
                if let Some(err) = self.error.as_deref().filter(|e| !e.trim().is_empty()) {
                    format!("响应异常停止 ({}): {}", reason, truncate_chars(err, 160))
                } else if let Some(cnt) = self.message_count {
                    format!("响应完成 ({}, {} 条消息)", reason, cnt)
                } else {
                    let mut text = format!("响应完成 ({})", reason);
                    if self.extra.get("fullyIdle").and_then(|v| v.as_bool()) == Some(false) {
                        text.push_str(" · 后台任务运行中");
                    }
                    if self.extra.get("continuationActive").and_then(|v| v.as_bool()) == Some(true) {
                        text.push_str(" · 续跑中");
                    }
                    text
                }
            }
            "SubagentStart" => {
                let stype = self
                    .extra
                    .get("subagent_type")
                    .or_else(|| self.extra.get("agent_type"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("subagent");
                format!("子代理启动: {}", stype)
            }
            "SubagentStop" => {
                let stype = self
                    .extra
                    .get("subagent_type")
                    .or_else(|| self.extra.get("agent_type"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("subagent");
                format!("子代理结束: {}", stype)
            }
            "PreCompact" | "session_before_compact" => "开始压缩上下文".to_string(),
            "PostCompact" | "session_compact" => "上下文压缩完成".to_string(),
            other => {
                if let Some(msg) = &self.message {
                    format!("{}: {}", other, truncate_chars(msg, 180))
                } else if let Some(tool) = &self.tool_name {
                    format!("{} ({})", other, tool)
                } else {
                    other.to_string()
                }
            }
        }
    }
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut iter = s.chars();
    let taken: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{}…", taken)
    } else {
        taken
    }
}

fn extract_tool_detail(tool_input: &Option<HashMap<String, serde_json::Value>>) -> String {
    let Some(ti) = tool_input else {
        return String::new();
    };
    for key in [
        "command",
        "CommandLine",
        "file_path",
        "path",
        "Path",
        "TargetFile",
        "AbsolutePath",
        "DirectoryPath",
        "SearchPath",
        "SearchDirectory",
        "pattern",
        "Pattern",
        "query",
        "Query",
        "url",
        "Url",
        "description",
        "Description",
        "toolSummary",
        "prompt",
        "Prompt",
        "Role",
        "ToolName",
    ] {
        if let Some(val) = ti.get(key).and_then(|v| v.as_str()) {
            if !val.trim().is_empty() {
                return val.to_string();
            }
        }
    }
    serde_json::to_string(ti).unwrap_or_default()
}

fn extract_tool_response_preview(tool_response: &Option<HashMap<String, serde_json::Value>>) -> String {
    let Some(tr) = tool_response else {
        return String::new();
    };
    for key in ["output", "stdout", "message", "error", "filePath", "result"] {
        if let Some(val) = tr.get(key).and_then(|v| v.as_str()) {
            if !val.trim().is_empty() {
                return val.to_string();
            }
        }
    }
    serde_json::to_string(tr).unwrap_or_default()
}

/// Default non-blocking continue response
pub fn build_continue_output() -> HookOutput {
    HookOutput {
        continue_exec: true,
        decision: None,
        reason: None,
        system_message: None,
        suppress_output: None,
        hook_specific_output: None,
    }
}

/// Build hook output after user confirms/responds in the Web UI (matches cc-island + Claude hooks spec + Pi Agent)
pub fn build_hook_output(
    input: &HookInput,
    questions: &[ElicitationQuestion],
    response: &UserResponsePayload,
) -> HookOutput {
    let event_name = input.hook_event_name.as_str();
    match event_name {
        "PermissionRequest" | "permission_request" => {
            if matches!(
                input.tool_name.as_deref(),
                Some("AskUserQuestion") | Some("ask_user")
            ) {
                build_ask_user_question_permission_output(input, questions, response)
            } else {
                build_permission_request_output(response)
            }
        }
        "Elicitation" | "AskUserQuestion" | "elicitation" | "ask_user" | "confirm" => {
            build_elicitation_output(event_name, questions, response)
        }
        "tool_call"
            if matches!(
                input.tool_name.as_deref(),
                Some("AskUserQuestion") | Some("ask_user")
            ) =>
        {
            build_elicitation_output(event_name, questions, response)
        }
        "Notification" => build_notification_output(questions, response),
        _ => build_default_blocking_output(event_name, questions, response),
    }
}

fn build_permission_request_output(response: &UserResponsePayload) -> HookOutput {
    let behavior = match response.decision.as_deref() {
        Some("allow") | Some("accept") => "allow".to_string(),
        _ => "deny".to_string(),
    };
    let allow = behavior == "allow";
    let deny_msg = if !allow {
        Some(
            response
                .reason
                .clone()
                .filter(|r| !r.trim().is_empty())
                .unwrap_or_else(|| "用户通过 Codebar 拒绝了该操作".to_string()),
        )
    } else {
        None
    };

    HookOutput {
        continue_exec: allow,
        decision: None,
        reason: None,
        system_message: None,
        suppress_output: None,
        hook_specific_output: Some(HookSpecificOutput {
            hook_event_name: "PermissionRequest".to_string(),
            additional_context: None,
            permission_decision: None,
            permission_decision_reason: None,
            updated_input: None,
            decision: Some(DecisionOutput {
                behavior,
                updated_input: None,
                message: deny_msg,
                interrupt: None,
            }),
            action: None,
            content: None,
        }),
    }
}

fn build_ask_user_question_permission_output(
    input: &HookInput,
    questions: &[ElicitationQuestion],
    response: &UserResponsePayload,
) -> HookOutput {
    if matches!(
        response.decision.as_deref(),
        Some("deny") | Some("decline") | Some("cancel")
    ) {
        return HookOutput {
            continue_exec: false,
            decision: None,
            reason: None,
            system_message: None,
            suppress_output: None,
            hook_specific_output: Some(HookSpecificOutput {
                hook_event_name: "PermissionRequest".to_string(),
                additional_context: None,
                permission_decision: None,
                permission_decision_reason: None,
                updated_input: None,
                decision: Some(DecisionOutput {
                    behavior: "deny".to_string(),
                    updated_input: None,
                    message: Some(
                        response
                            .reason
                            .clone()
                            .filter(|r| !r.trim().is_empty())
                            .unwrap_or_else(|| "用户取消了 AskUserQuestion".to_string()),
                    ),
                    interrupt: None,
                }),
                action: None,
                content: None,
            }),
        };
    }

    let updated_input = build_ask_updated_input(&input.tool_input, questions, response);

    HookOutput {
        continue_exec: true,
        decision: None,
        reason: None,
        system_message: None,
        suppress_output: None,
        hook_specific_output: Some(HookSpecificOutput {
            hook_event_name: "PermissionRequest".to_string(),
            additional_context: None,
            permission_decision: None,
            permission_decision_reason: None,
            updated_input: None,
            decision: Some(DecisionOutput {
                behavior: "allow".to_string(),
                updated_input: Some(updated_input),
                message: None,
                interrupt: None,
            }),
            action: None,
            content: None,
        }),
    }
}

fn build_ask_updated_input(
    tool_input: &Option<HashMap<String, serde_json::Value>>,
    questions: &[ElicitationQuestion],
    response: &UserResponsePayload,
) -> serde_json::Value {
    let mut updated = serde_json::Map::new();

    if let Some(orig_q) = tool_input.as_ref().and_then(|ti| ti.get("questions")).cloned() {
        updated.insert("questions".to_string(), orig_q);
    }

    let answers_map = build_answers_map(questions, response);
    if !answers_map.is_empty() {
        updated.insert("answers".to_string(), serde_json::Value::Object(answers_map));
    }

    serde_json::Value::Object(updated)
}

fn build_answers_map(
    questions: &[ElicitationQuestion],
    response: &UserResponsePayload,
) -> serde_json::Map<String, serde_json::Value> {
    let mut map = serde_json::Map::new();
    if let Some(answers_arr) = &response.answers {
        for (i, selected) in answers_arr.iter().enumerate() {
            if let Some(q) = questions.get(i) {
                let value = if q.multi_select && selected.len() > 1 {
                    serde_json::Value::Array(
                        selected
                            .iter()
                            .map(|s| serde_json::Value::String(s.clone()))
                            .collect(),
                    )
                } else if let Some(first) = selected.first() {
                    serde_json::Value::String(first.clone())
                } else {
                    serde_json::Value::Null
                };
                map.insert(q.question.clone(), value);
            }
        }
    } else if let Some(single) = &response.answer {
        let key = questions
            .first()
            .map(|q| q.question.clone())
            .unwrap_or_else(|| "answer".to_string());
        map.insert(key, serde_json::Value::String(single.clone()));
    }
    map
}

fn build_answers_summary_text(
    questions: &[ElicitationQuestion],
    response: &UserResponsePayload,
) -> Option<String> {
    if let Some(answers) = &response.answers {
        let mut parts = Vec::new();
        for (i, selected) in answers.iter().enumerate() {
            if selected.is_empty() {
                continue;
            }
            if let Some(q) = questions.get(i) {
                let label = if q.header.is_empty() {
                    q.question.clone()
                } else {
                    format!("{} ({})", q.header, q.question)
                };
                parts.push(format!("- {}: {}", label, selected.join(", ")));
            } else {
                parts.push(format!("- 问题{}: {}", i + 1, selected.join(", ")));
            }
        }
        if !parts.is_empty() {
            return Some(format!("用户选择:\n{}", parts.join("\n")));
        }
    }
    response
        .answer
        .as_ref()
        .filter(|a| !a.trim().is_empty())
        .map(|a| format!("用户回答: {}", a))
}

fn build_elicitation_output(
    event_name: &str,
    questions: &[ElicitationQuestion],
    response: &UserResponsePayload,
) -> HookOutput {
    let is_declined = matches!(
        response.decision.as_deref(),
        Some("deny") | Some("decline") | Some("cancel")
    );
    let action = if is_declined {
        response
            .decision
            .clone()
            .unwrap_or_else(|| "decline".to_string())
    } else {
        "accept".to_string()
    };

    let additional_context = build_answers_summary_text(questions, response);
    let answers_map = build_answers_map(questions, response);
    let content = if !answers_map.is_empty() {
        Some(serde_json::Value::Object(answers_map))
    } else {
        None
    };

    HookOutput {
        continue_exec: !is_declined,
        decision: Some(if is_declined { "block" } else { "allow" }.to_string()),
        reason: Some(if is_declined {
            response
                .reason
                .clone()
                .unwrap_or_else(|| "用户取消输入".to_string())
        } else {
            "用户已通过 Codebar 完成确认".to_string()
        }),
        system_message: Some(if is_declined {
            "用户取消了输入".to_string()
        } else {
            "已通过 Codebar Web UI 收集用户确认".to_string()
        }),
        suppress_output: None,
        hook_specific_output: Some(HookSpecificOutput {
            hook_event_name: event_name.to_string(),
            additional_context,
            permission_decision: None,
            permission_decision_reason: None,
            updated_input: None,
            decision: None,
            action: Some(action),
            content,
        }),
    }
}

fn build_notification_output(
    questions: &[ElicitationQuestion],
    response: &UserResponsePayload,
) -> HookOutput {
    let additional_context = build_answers_summary_text(questions, response);
    HookOutput {
        continue_exec: false,
        decision: Some("block".to_string()),
        reason: Some("外部服务处理用户输入".to_string()),
        system_message: Some("已通过 Codebar Web UI 收集用户选择".to_string()),
        suppress_output: None,
        hook_specific_output: Some(HookSpecificOutput {
            hook_event_name: "Notification".to_string(),
            additional_context,
            permission_decision: None,
            permission_decision_reason: None,
            updated_input: None,
            decision: None,
            action: None,
            content: None,
        }),
    }
}

fn build_default_blocking_output(
    event_name: &str,
    questions: &[ElicitationQuestion],
    response: &UserResponsePayload,
) -> HookOutput {
    let decision = response
        .decision
        .clone()
        .unwrap_or_else(|| "allow".to_string());
    let allow = matches!(decision.as_str(), "allow" | "accept");
    let additional_context = build_answers_summary_text(questions, response);

    HookOutput {
        continue_exec: allow,
        decision: Some(decision.clone()),
        reason: response.reason.clone(),
        system_message: None,
        suppress_output: None,
        hook_specific_output: Some(HookSpecificOutput {
            hook_event_name: event_name.to_string(),
            additional_context,
            permission_decision: Some(decision),
            permission_decision_reason: response.reason.clone(),
            updated_input: None,
            decision: None,
            action: None,
            content: None,
        }),
    }
}

/// Build timeout output when user does not respond within the configured minute-level window.
pub fn build_timeout_output(hook_event_name: &str, timeout_secs: u64) -> HookOutput {
    let reason = format!("等待用户确认超时 ({} 秒)", timeout_secs);
    let decision = if hook_event_name == "PermissionRequest" {
        Some(DecisionOutput {
            behavior: "deny".to_string(),
            updated_input: None,
            message: Some(reason.clone()),
            interrupt: None,
        })
    } else {
        None
    };

    HookOutput {
        continue_exec: false,
        decision: Some("deny".to_string()),
        reason: Some(reason.clone()),
        system_message: Some(format!("操作超时（{} 秒），已自动拒绝", timeout_secs)),
        suppress_output: None,
        hook_specific_output: Some(HookSpecificOutput {
            hook_event_name: hook_event_name.to_string(),
            additional_context: None,
            permission_decision: Some("deny".to_string()),
            permission_decision_reason: Some(reason),
            updated_input: None,
            decision,
            action: if hook_event_name == "Elicitation" {
                Some("cancel".to_string())
            } else {
                None
            },
            content: None,
        }),
    }
}

/// Default non-blocking AGY hook response (protojson compliant, no unknown `continue` field).
pub fn build_agy_continue_output(hook_event_name: &str) -> AgyHookOutput {
    match hook_event_name {
        "PreToolUse" | "Stop" => AgyHookOutput {
            decision: Some("allow".to_string()),
            ..AgyHookOutput::default()
        },
        _ => AgyHookOutput::default(),
    }
}

/// Build AGY hook output after user confirms/responds in the Web UI.
pub fn build_agy_hook_output(
    input: &HookInput,
    questions: &[ElicitationQuestion],
    response: &UserResponsePayload,
) -> AgyHookOutput {
    let is_denied = matches!(
        response.decision.as_deref(),
        Some("deny") | Some("decline") | Some("cancel")
    );
    let user_reason = response
        .reason
        .clone()
        .filter(|r| !r.trim().is_empty())
        .or_else(|| response.answer.clone().filter(|a| !a.trim().is_empty()));

    match input.hook_event_name.as_str() {
        "PreToolUse" => {
            if is_denied {
                AgyHookOutput {
                    decision: Some("deny".to_string()),
                    reason: Some(
                        user_reason
                            .unwrap_or_else(|| "用户通过 Codebar 拒绝了该操作".to_string()),
                    ),
                    ..AgyHookOutput::default()
                }
            } else {
                AgyHookOutput {
                    decision: Some("allow".to_string()),
                    ..AgyHookOutput::default()
                }
            }
        }
        "PreInvocation" | "PostInvocation" => {
            if is_denied {
                let msg = user_reason
                    .unwrap_or_else(|| "用户通过 Codebar 中止了本次模型调用".to_string());
                AgyHookOutput {
                    termination_behavior: Some("terminate".to_string()),
                    inject_steps: Some(vec![serde_json::json!({
                        "errorMessage": { "userMessage": msg }
                    })]),
                    ..AgyHookOutput::default()
                }
            } else if let Some(summary) = build_answers_summary_text(questions, response) {
                AgyHookOutput {
                    inject_steps: Some(vec![serde_json::json!({
                        "systemMessage": { "systemMessage": summary }
                    })]),
                    ..AgyHookOutput::default()
                }
            } else {
                AgyHookOutput::default()
            }
        }
        "Stop" => {
            if is_denied {
                let msg = user_reason
                    .or_else(|| build_answers_summary_text(questions, response))
                    .unwrap_or_else(|| "用户要求继续执行任务".to_string());
                AgyHookOutput {
                    decision: Some("continue".to_string()),
                    reason: Some(msg),
                    ..AgyHookOutput::default()
                }
            } else {
                AgyHookOutput {
                    decision: Some("allow".to_string()),
                    ..AgyHookOutput::default()
                }
            }
        }
        _ => build_agy_continue_output(&input.hook_event_name),
    }
}

/// Build AGY hook timeout output when user does not respond in time.
pub fn build_agy_timeout_output(hook_event_name: &str, timeout_secs: u64) -> AgyHookOutput {
    let reason = format!("等待用户确认超时 ({} 秒)", timeout_secs);
    match hook_event_name {
        "PreToolUse" => AgyHookOutput {
            decision: Some("deny".to_string()),
            reason: Some(reason),
            ..AgyHookOutput::default()
        },
        "PreInvocation" | "PostInvocation" => AgyHookOutput {
            termination_behavior: Some("terminate".to_string()),
            inject_steps: Some(vec![serde_json::json!({
                "errorMessage": { "userMessage": reason }
            })]),
            ..AgyHookOutput::default()
        },
        // Fail-safe on Stop timeout: let the agent stop instead of trapping it in a loop.
        "Stop" => AgyHookOutput {
            decision: Some("allow".to_string()),
            ..AgyHookOutput::default()
        },
        _ => AgyHookOutput::default(),
    }
}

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
    Unknown,
}

impl AgentKind {
    pub fn default_client_name(self) -> &'static str {
        match self {
            AgentKind::Claude => "claude-cli",
            AgentKind::Pi => "pi-agent",
            AgentKind::Unknown => "agent-cli",
        }
    }

    pub fn from_hint(hint: &str) -> Option<Self> {
        let lower = hint.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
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

/// Input from Claude CLI / Pi Agent CLI hook (compatible with cc-island hook_handler.rs & Pi Agent events)
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HookInput {
    #[serde(default = "default_session_id", alias = "sessionId")]
    pub session_id: String,
    #[serde(alias = "event", alias = "hook_event", alias = "type")]
    pub hook_event_name: String,
    #[serde(default, alias = "toolName")]
    pub tool_name: Option<String>,
    #[serde(default, alias = "input")]
    pub tool_input: Option<HashMap<String, serde_json::Value>>,
    #[serde(default, alias = "result", alias = "details")]
    pub tool_response: Option<HashMap<String, serde_json::Value>>,
    #[serde(default)]
    pub permission_data: Option<PermissionData>,
    #[serde(default)]
    pub notification_data: Option<NotificationData>,
    #[serde(default)]
    pub cwd: Option<String>,
    /// Elicitation / AskUserQuestion / Pi ask_user questions
    #[serde(default)]
    pub questions: Option<Vec<ElicitationQuestion>>,
    /// Stop / turn_end / agent_end fields
    #[serde(default, alias = "stopReason")]
    pub stop_reason: Option<String>,
    #[serde(default, alias = "messageCount")]
    pub message_count: Option<u32>,
    /// Optional top-level prompt (Claude Code UserPromptSubmit / Pi input text)
    #[serde(default, alias = "text")]
    pub prompt: Option<String>,
    /// Optional top-level message (Claude Code Notification / Pi Agent log)
    #[serde(default)]
    pub message: Option<String>,
    /// Optional top-level notification_type
    #[serde(default)]
    pub notification_type: Option<String>,
    /// Optional top-level error (PostToolUseFailure / Pi tool_result error)
    #[serde(default)]
    pub error: Option<String>,
    /// Optional client/source identifier (e.g. "claude-cli", "pi-agent", "claude", "pi")
    #[serde(default, alias = "agent", alias = "agent_kind")]
    pub client: Option<String>,
    /// Extra fields preserved for display and extensibility (e.g., Pi Agent CLI custom payloads)
    #[serde(flatten)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Elicitation question structure (for AskUserQuestion)
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ElicitationQuestion {
    pub question: String,
    #[serde(default)]
    pub header: String,
    #[serde(default, alias = "multiSelect")]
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
    /// Infer whether this hook event originates from Claude CLI or Pi Agent CLI.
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
        // 4. Native Pi Agent payload signatures (toolCallId, turnIndex, isError)
        if self.extra.contains_key("toolCallId") || self.extra.contains_key("turnIndex") {
            return AgentKind::Pi;
        }
        // 5. Claude Code signatures (transcript_path, permission_mode, PascalCase hook events)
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
        if matches!(ev, "PermissionRequest" | "permission_request" | "tool_call")
            && matches!(
                self.tool_name.as_deref(),
                Some("AskUserQuestion") | Some("ask_user")
            )
        {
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
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let command = ti
                .get("command")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let file_path = ti
                .get("file_path")
                .or_else(|| ti.get("path"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let url = ti
                .get("url")
                .and_then(|v| v.as_str())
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
                    .unwrap_or_else(|| "请求执行操作，等待用户确认".to_string()),
                details: None,
            }
        }
    }

    /// Extract project name from cwd or file_path fallback.
    pub fn extract_project_name(&self) -> String {
        if let Some(cwd) = &self.cwd {
            if let Some(name) = Path::new(cwd).file_name().and_then(|n| n.to_str()) {
                if !name.is_empty() {
                    return name.to_string();
                }
            }
        }
        if let Some(ti) = &self.tool_input {
            if let Some(path) = ti.get("file_path").and_then(|v| v.as_str()) {
                if let Some(name) = Path::new(path).file_name().and_then(|n| n.to_str()) {
                    return name.to_string();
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

    /// Claude Code PreToolUse/PostToolUse 的 `tool_use_id`（Pi 别名 `toolCallId`）。
    /// 同一次工具调用的 Pre/Post 事件凭此精确配对（优先级 1）。
    pub fn extract_tool_use_id(&self) -> Option<String> {
        self.extra_str_field(&["tool_use_id", "toolCallId"])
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
            "Stop" => {
                let reason = self.stop_reason.as_deref().unwrap_or("end_turn");
                match self.message_count {
                    Some(cnt) => format!("响应完成 ({}, {} 条消息)", reason, cnt),
                    None => format!("响应完成 ({})", reason),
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
    for key in ["command", "file_path", "path", "pattern", "query", "url", "description", "prompt"] {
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

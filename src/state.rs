use std::collections::{HashMap, VecDeque};
use std::hash::BuildHasher;

use serde_json::Value;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, oneshot, watch, Mutex, RwLock};
use uuid::Uuid;

use crate::config::ServerConfig;
use crate::protocol::{
    AgentKind, ElicitationQuestion, HookInput, PermissionData, UserResponsePayload,
};

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// raw 载荷预算：tool_response / tool_input 超限截断为标记 + 预览，
/// 防止单条 SSE 消息与兜底区 jsonTree DOM 因巨型工具输出而撑爆页面。
const RAW_FIELD_BUDGET_BYTES: usize = 32 * 1024;
/// detail 字段预算（字符）。
const DETAIL_BUDGET_CHARS: usize = 4096;
const MAX_REMOTE_NARRATIVES: usize = 20;
const MAX_REMOTE_NARRATIVE_CHARS: usize = 8_000;
const MAX_REMOTE_NARRATIVE_IDS: usize = 1_024;

/// 就地截断 raw 中指定字段：超限时替换为 {_truncated, original_bytes, preview}。
fn cap_raw_field(raw: &mut serde_json::Value, field: &str) {
    let Some(obj) = raw.as_object_mut() else { return };
    let Some(value) = obj.get_mut(field) else { return };
    let serialized = serde_json::to_string(value).unwrap_or_default();
    if serialized.len() > RAW_FIELD_BUDGET_BYTES {
        let preview = crate::protocol::truncate_chars(&serialized, 2048);
        obj.insert(
            field.to_string(),
            serde_json::json!({
                "_truncated": true,
                "original_bytes": serialized.len(),
                "preview": preview,
            }),
        );
    }
}

/// 截断 AGY `toolCall.args`（保留 `id` / `name` 完整，仅在 `args` 超限时截断）。
fn cap_tool_call_args(raw: &mut serde_json::Value, field: &str) {
    let Some(tc) = raw.as_object_mut().and_then(|o| o.get_mut(field)) else {
        return;
    };
    if tc.is_object() {
        cap_raw_field(tc, "args");
    } else {
        cap_raw_field(raw, field);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Active,
    Working,
    WaitingConfirmation,
    Idle,
    Stale,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionKind {
    Ask,
    Permission,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionStatus {
    Pending,
    Resolved,
    Timeout,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InteractionCard {
    pub id: String,
    pub kind: InteractionKind,
    pub status: InteractionStatus,
    pub questions: Vec<ElicitationQuestion>,
    pub permission: Option<PermissionData>,
    pub created_at: u64,
    pub expires_at: u64,
    pub resolved_at: Option<u64>,
    pub response_summary: Option<String>,
    pub response_payload: Option<UserResponsePayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRecord {
    pub id: String,
    pub session_id: String,
    pub hook_event_name: String,
    pub tool_name: Option<String>,
    pub summary: String,
    pub detail: Option<String>,
    pub raw: serde_json::Value,
    pub timestamp: u64,
    pub interaction: Option<InteractionCard>,
    /// 同一次工具调用的配对键（Claude `tool_use_id` / Pi `toolCallId`），优先级 1。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    /// 模型叙事文本（Stop 的 `last_assistant_message` 或 transcript 合成叙事），优先级 2/3。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub session_id: String,
    pub project_name: String,
    pub cwd: Option<String>,
    pub client: String,
    pub agent_type: AgentKind,
    pub status: SessionStatus,
    pub current_tool: Option<String>,
    pub created_at: u64,
    pub last_event_at: u64,
    pub events: Vec<EventRecord>,
}

/// Serializable view of a session including computed aging flags.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionView {
    pub session_id: String,
    pub project_name: String,
    pub cwd: Option<String>,
    pub client: String,
    pub agent_type: AgentKind,
    pub status: SessionStatus,
    pub current_tool: Option<String>,
    pub created_at: u64,
    pub last_event_at: u64,
    pub is_dimmed: bool,
    pub pending_count: usize,
    pub events: Vec<EventRecord>,
}

impl SessionRecord {
    pub fn to_view(&self, now_ms: u64, dim_after_ms: u64) -> SessionView {
        let pending_count = self
            .events
            .iter()
            .filter(|e| {
                e.interaction
                    .as_ref()
                    .map(|c| c.status == InteractionStatus::Pending)
                    .unwrap_or(false)
            })
            .count();

        let is_dimmed = pending_count == 0 && now_ms.saturating_sub(self.last_event_at) >= dim_after_ms;
        let status = if is_dimmed && self.status != SessionStatus::Ended {
            SessionStatus::Stale
        } else {
            self.status
        };

        SessionView {
            session_id: self.session_id.clone(),
            project_name: self.project_name.clone(),
            cwd: self.cwd.clone(),
            client: self.client.clone(),
            agent_type: self.agent_type,
            status,
            current_tool: self.current_tool.clone(),
            created_at: self.created_at,
            last_event_at: self.last_event_at,
            is_dimmed,
            pending_count,
            events: self.events.clone(),
        }
    }
}

/// Server-to-browser real-time SSE event payloads.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RealtimeMessage {
    SessionUpdated {
        session: SessionView,
    },
    EventAdded {
        session_id: String,
        event: EventRecord,
        session_status: SessionStatus,
        last_event_at: u64,
        current_tool: Option<String>,
    },
    InteractionUpdated {
        session_id: String,
        event_id: String,
        interaction: InteractionCard,
        session_status: SessionStatus,
        last_event_at: u64,
    },
    SessionRemoved {
        session_id: String,
        reason: String,
    },
}

struct PendingWaiter {
    session_id: String,
    event_id: String,
    tx: oneshot::Sender<UserResponsePayload>,
}

pub struct InnerState {
    pub sessions: HashMap<String, SessionRecord>,
    waiters: HashMap<String, PendingWaiter>,
    remote_narrative_ids: HashMap<String, VecDeque<u64>>,
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ServerConfig>,
    pub started_at: u64,
    pub inner: Arc<RwLock<InnerState>>,
    pub tx: broadcast::Sender<RealtimeMessage>,
    /// transcript 增量读取器（优先级 3：PreToolUse 触发的模型叙事收集）。
    /// collect_new 含文件 IO（async），跨 await 持有需 tokio Mutex。
    pub transcript: Arc<Mutex<crate::transcript::TranscriptTailer>>,
    shutdown_tx: watch::Sender<bool>,
}

impl AppState {
    pub fn new(config: ServerConfig) -> Self {
        let (tx, _) = broadcast::channel(512);
        let (shutdown_tx, _) = watch::channel(false);
        Self {
            config: Arc::new(config),
            started_at: now_millis(),
            inner: Arc::new(RwLock::new(InnerState {
                sessions: HashMap::new(),
                waiters: HashMap::new(),
                remote_narrative_ids: HashMap::new(),
            })),
            tx,
            transcript: Arc::new(Mutex::new(crate::transcript::TranscriptTailer::new())),
            shutdown_tx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<RealtimeMessage> {
        self.tx.subscribe()
    }

    /// 优先级 3：从 transcript 增量收集"模型叙事"，合成为 AssistantNarrative 事件输入。
    /// 仅当输入携带 transcript_path（Claude Code 通用字段）时生效；
    /// 任何失败静默返回空集，绝不影响 hook 主流程（Constitution II）。
    pub async fn collect_narrative_inputs(&self, source: &HookInput) -> Vec<HookInput> {
        let Some(path) = source.extract_transcript_path() else {
            return Vec::new();
        };
        let narratives = {
            let mut tailer = self.transcript.lock().await;
            tailer.collect_new(&path).await
        };
        narratives
            .into_iter()
            .filter_map(|n| synthetic_narrative_input(source, &n.text))
            .collect()
    }

    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    pub fn is_shutting_down(&self) -> bool {
        *self.shutdown_tx.borrow()
    }

    /// Initiate graceful shutdown:
    /// 1. Notify all SSE streams & background tasks to terminate cleanly.
    /// 2. Release all in-flight blocking hook waiters so clients receive clean HTTP responses.
    pub async fn begin_shutdown(&self) -> usize {
        self.shutdown_tx.send_replace(true);
        let now = now_millis();
        let mut guard = self.inner.write().await;
        let waiter_ids: Vec<String> = guard.waiters.keys().cloned().collect();
        let count = waiter_ids.len();

        for id in waiter_ids {
            if let Some(waiter) = guard.waiters.remove(&id) {
                if let Some(session) = guard.sessions.get_mut(&waiter.session_id) {
                    if let Some(ev) = session.events.iter_mut().find(|e| e.id == waiter.event_id) {
                        if let Some(card) = ev.interaction.as_mut() {
                            if card.status == InteractionStatus::Pending {
                                card.status = InteractionStatus::Cancelled;
                                card.resolved_at = Some(now);
                                card.response_summary = Some("服务端正在优雅关闭".to_string());
                            }
                        }
                    }
                    if session.status == SessionStatus::WaitingConfirmation {
                        session.status = SessionStatus::Idle;
                    }
                }
                // Dropping waiter.tx immediately wakes the blocked HTTP handler
            }
        }
        count
    }

    fn broadcast(&self, msg: RealtimeMessage) {
        let _ = self.tx.send(msg);
    }

    /// Record a non-blocking hook event and return the created EventRecord.
    pub async fn record_event(&self, input: &HookInput) -> EventRecord {
        let mut guard = self.inner.write().await;
        self.record_event_locked(&mut guard, input)
    }

    pub(crate) async fn record_remote_event(&self, input: &HookInput, narratives: Option<Value>) {
        let mut guard = self.inner.write().await;
        let agent_kind = input.infer_agent_kind();
        if input.hook_event_name == "PreToolUse"
            && matches!(agent_kind, AgentKind::Claude | AgentKind::Agy)
        {
            if let Some(Value::Array(items)) = narratives {
                for item in items.iter().take(MAX_REMOTE_NARRATIVES) {
                    let (Some(id), Some(text)) = (
                        item.get("id").and_then(Value::as_str),
                        item.get("text").and_then(Value::as_str),
                    ) else {
                        continue;
                    };
                    let text = text.trim();
                    if id.trim().is_empty() || text.is_empty() {
                        continue;
                    }
                    // Hash client-controlled IDs so memory stays bounded independently of ID size.
                    let id = guard.remote_narrative_ids.hasher().hash_one(id);
                    let seen = guard.remote_narrative_ids.entry(input.session_id.clone()).or_default();
                    if seen.contains(&id) {
                        continue;
                    }
                    let text: String = text.chars().take(MAX_REMOTE_NARRATIVE_CHARS).collect();
                    if let Some(mut narrative) = synthetic_narrative_input(input, &text) {
                        narrative
                            .client
                            .get_or_insert_with(|| agent_kind.default_client_name().to_string());
                        if seen.len() == MAX_REMOTE_NARRATIVE_IDS {
                            seen.pop_front();
                        }
                        seen.push_back(id);
                        self.record_event_locked(&mut guard, &narrative);
                    }
                }
            }
        }
        self.record_event_locked(&mut guard, input);
    }

    fn record_event_locked(&self, guard: &mut InnerState, input: &HookInput) -> EventRecord {
        let now = now_millis();
        let event = build_event_record(input, now, None);

        // If SessionEnd / Pi session_shutdown arrives, cancel any pending waiters for this session
        if matches!(
            input.hook_event_name.as_str(),
            "SessionEnd" | "session_shutdown"
        ) {
            cancel_session_waiters_locked(guard, &input.session_id, now, "会话已结束", &self.tx);
        }

        let is_new_session = !guard.sessions.contains_key(&input.session_id);
        let session = ensure_session_locked(guard, input, now);

        session.last_event_at = now;
        update_session_status_for_event(session, input);
        push_event_capped(session, event.clone(), self.config.max_events_per_session);

        if is_new_session {
            let view = session.to_view(now, self.config.dim_after_secs * 1000);
            self.broadcast(RealtimeMessage::SessionUpdated { session: view });
        } else {
            let status = session.status;
            let current_tool = session.current_tool.clone();
            self.broadcast(RealtimeMessage::EventAdded {
                session_id: input.session_id.clone(),
                event: event.clone(),
                session_status: status,
                last_event_at: now,
                current_tool,
            });
        }

        event
    }

    /// Record a blocking event (AskUserQuestion / PermissionRequest / Elicitation / ask Notification),
    /// register a oneshot waiter, and return (interaction_id, event_id, questions, receiver).
    pub async fn register_blocking_event(
        &self,
        input: &HookInput,
    ) -> (
        String,
        String,
        Vec<ElicitationQuestion>,
        oneshot::Receiver<UserResponsePayload>,
    ) {
        let now = now_millis();
        let interaction_id = Uuid::new_v4().to_string();
        let expires_at = now + self.config.wait_timeout_secs * 1000;

        let is_ask = input.is_ask_event();
        let questions = if is_ask {
            input.extract_questions()
        } else {
            vec![]
        };
        let permission = if !is_ask {
            Some(input.extract_permission_data())
        } else {
            None
        };

        let card = InteractionCard {
            id: interaction_id.clone(),
            kind: if is_ask {
                InteractionKind::Ask
            } else {
                InteractionKind::Permission
            },
            status: InteractionStatus::Pending,
            questions: questions.clone(),
            permission,
            created_at: now,
            expires_at,
            resolved_at: None,
            response_summary: None,
            response_payload: None,
        };

        let event = build_event_record(input, now, Some(card));
        let event_id = event.id.clone();
        let (tx, rx) = oneshot::channel();

        let mut guard = self.inner.write().await;
        // Shutdown publishes its flag before taking this lock to drain waiters.
        if self.is_shutting_down() {
            return (interaction_id, event_id, questions, rx);
        }
        let is_new_session = !guard.sessions.contains_key(&input.session_id);
        let session = ensure_session_locked(&mut guard, input, now);

        session.last_event_at = now;
        session.status = SessionStatus::WaitingConfirmation;
        session.current_tool = input.tool_name.clone();
        push_event_capped(session, event.clone(), self.config.max_events_per_session);

        let view_if_new = if is_new_session {
            Some(session.to_view(now, self.config.dim_after_secs * 1000))
        } else {
            None
        };
        let status = session.status;
        let current_tool = session.current_tool.clone();

        guard.waiters.insert(
            interaction_id.clone(),
            PendingWaiter {
                session_id: input.session_id.clone(),
                event_id: event_id.clone(),
                tx,
            },
        );
        drop(guard);

        if let Some(view) = view_if_new {
            self.broadcast(RealtimeMessage::SessionUpdated { session: view });
        } else {
            self.broadcast(RealtimeMessage::EventAdded {
                session_id: input.session_id.clone(),
                event,
                session_status: status,
                last_event_at: now,
                current_tool,
            });
        }

        (interaction_id, event_id, questions, rx)
    }

    /// Resolve a pending interaction when the user confirms/responds from the browser UI.
    pub async fn resolve_interaction(
        &self,
        interaction_id: &str,
        payload: UserResponsePayload,
    ) -> Result<String, String> {
        let now = now_millis();
        let mut guard = self.inner.write().await;

        let waiter = guard
            .waiters
            .remove(interaction_id)
            .ok_or_else(|| "待确认事件不存在、已处理或已超时".to_string())?;

        let summary_text = format_response_summary(&payload);
        let mut updated_card: Option<InteractionCard> = None;
        let mut new_session_status = SessionStatus::Active;

        if let Some(session) = guard.sessions.get_mut(&waiter.session_id) {
            session.last_event_at = now;
            if let Some(ev) = session.events.iter_mut().find(|e| e.id == waiter.event_id) {
                if let Some(card) = ev.interaction.as_mut() {
                    card.status = InteractionStatus::Resolved;
                    card.resolved_at = Some(now);
                    card.response_summary = Some(summary_text.clone());
                    card.response_payload = Some(payload.clone());
                    updated_card = Some(card.clone());
                }
            }
            let still_pending = session.events.iter().any(|e| {
                e.interaction
                    .as_ref()
                    .map(|c| c.status == InteractionStatus::Pending)
                    .unwrap_or(false)
            });
            if !still_pending {
                session.status = SessionStatus::Active;
            }
            new_session_status = session.status;
        }

        drop(guard);

        // Wake up the waiting HTTP /hook handler
        let _ = waiter.tx.send(payload);

        if let Some(card) = updated_card {
            self.broadcast(RealtimeMessage::InteractionUpdated {
                session_id: waiter.session_id.clone(),
                event_id: waiter.event_id,
                interaction: card,
                session_status: new_session_status,
                last_event_at: now,
            });
        }

        Ok(summary_text)
    }

    /// Mark an interaction as timed out or cancelled (e.g., timeout elapsed or HTTP client dropped).
    pub async fn mark_interaction_ended(
        &self,
        interaction_id: &str,
        status: InteractionStatus,
        summary: &str,
    ) {
        let now = now_millis();
        let mut guard = self.inner.write().await;

        // Only update if waiter is still registered (prevents overwriting Resolved)
        let Some(waiter) = guard.waiters.remove(interaction_id) else {
            return;
        };

        let mut updated_card: Option<InteractionCard> = None;
        let mut new_session_status = SessionStatus::Idle;

        if let Some(session) = guard.sessions.get_mut(&waiter.session_id) {
            if let Some(ev) = session.events.iter_mut().find(|e| e.id == waiter.event_id) {
                if let Some(card) = ev.interaction.as_mut() {
                    if card.status == InteractionStatus::Pending {
                        card.status = status;
                        card.resolved_at = Some(now);
                        card.response_summary = Some(summary.to_string());
                        updated_card = Some(card.clone());
                    }
                }
            }
            let still_pending = session.events.iter().any(|e| {
                e.interaction
                    .as_ref()
                    .map(|c| c.status == InteractionStatus::Pending)
                    .unwrap_or(false)
            });
            if !still_pending && session.status == SessionStatus::WaitingConfirmation {
                session.status = SessionStatus::Idle;
            }
            new_session_status = session.status;
        }

        let last_event_at = guard
            .sessions
            .get(&waiter.session_id)
            .map(|s| s.last_event_at)
            .unwrap_or(now);

        drop(guard);

        if let Some(card) = updated_card {
            self.broadcast(RealtimeMessage::InteractionUpdated {
                session_id: waiter.session_id,
                event_id: waiter.event_id,
                interaction: card,
                session_status: new_session_status,
                last_event_at,
            });
        }
    }

    /// List all sessions sorted by most recent activity first.
    pub async fn list_sessions(&self) -> Vec<SessionView> {
        let now = now_millis();
        let dim_after_ms = self.config.dim_after_secs * 1000;
        let guard = self.inner.read().await;
        let mut list: Vec<SessionView> = guard
            .sessions
            .values()
            .map(|s| s.to_view(now, dim_after_ms))
            .collect();
        list.sort_by(|a, b| b.last_event_at.cmp(&a.last_event_at));
        list
    }

    /// Get a single session view.
    pub async fn get_session(&self, session_id: &str) -> Option<SessionView> {
        let now = now_millis();
        let dim_after_ms = self.config.dim_after_secs * 1000;
        let guard = self.inner.read().await;
        guard
            .sessions
            .get(session_id)
            .map(|s| s.to_view(now, dim_after_ms))
    }

    /// Manually delete a session.
    pub async fn delete_session(&self, session_id: &str) -> bool {
        let now = now_millis();
        let mut guard = self.inner.write().await;
        cancel_session_waiters_locked(&mut guard, session_id, now, "会话已被手动移除", &self.tx);
        let removed = guard.sessions.remove(session_id).is_some();
        guard.remote_narrative_ids.remove(session_id);
        drop(guard);
        if removed {
            self.broadcast(RealtimeMessage::SessionRemoved {
                session_id: session_id.to_string(),
                reason: "manual".to_string(),
            });
        }
        removed
    }

    /// 一键清空所有会话：单次写锁内取消全部等待中的确认 waiter 并移除全部会话，
    /// 随后逐个广播 SessionRemoved（复用现有客户端协议，无需新增 SSE 事件类型）。
    pub async fn clear_sessions(&self) -> usize {
        let now = now_millis();
        let mut guard = self.inner.write().await;
        let session_ids: Vec<String> = guard.sessions.keys().cloned().collect();
        for id in &session_ids {
            cancel_session_waiters_locked(&mut guard, id, now, "会话已被手动清空", &self.tx);
        }
        guard.sessions.clear();
        guard.remote_narrative_ids.clear();
        drop(guard);
        for id in &session_ids {
            self.broadcast(RealtimeMessage::SessionRemoved {
                session_id: id.clone(),
                reason: "manual".to_string(),
            });
        }
        session_ids.len()
    }

    /// Health stats snapshot.
    pub async fn stats(&self) -> (usize, usize) {
        let guard = self.inner.read().await;
        (guard.sessions.len(), guard.waiters.len())
    }

    /// Run one aging/reaping sweep:
    /// - Marks sessions inactive >= dim_after_secs as Stale (dimmed)
    /// - Removes sessions inactive >= expire_after_secs (unless actively waiting on an in-flight HTTP request)
    pub async fn sweep_sessions(&self) {
        let now = now_millis();
        let dim_after_ms = self.config.dim_after_secs * 1000;
        let expire_after_ms = self.config.expire_after_secs * 1000;

        let mut removed_ids: Vec<String> = Vec::new();
        let mut dimmed_views: Vec<SessionView> = Vec::new();

        {
            let mut guard = self.inner.write().await;

            // Collect sessions that have active in-flight waiters
            let active_waiter_sessions: std::collections::HashSet<String> = guard
                .waiters
                .values()
                .map(|w| w.session_id.clone())
                .collect();

            for (sid, session) in guard.sessions.iter_mut() {
                if active_waiter_sessions.contains(sid) {
                    continue;
                }
                let idle_ms = now.saturating_sub(session.last_event_at);
                if idle_ms >= expire_after_ms {
                    removed_ids.push(sid.clone());
                } else if idle_ms >= dim_after_ms
                    && session.status != SessionStatus::Stale
                    && session.status != SessionStatus::Ended
                {
                    session.status = SessionStatus::Stale;
                    dimmed_views.push(session.to_view(now, dim_after_ms));
                }
            }

            for sid in &removed_ids {
                guard.sessions.remove(sid);
                guard.remote_narrative_ids.remove(sid);
            }
        }

        for view in dimmed_views {
            tracing::info!("Session dimmed after inactivity: {}", view.session_id);
            self.broadcast(RealtimeMessage::SessionUpdated { session: view });
        }

        for sid in removed_ids {
            tracing::info!("Session expired and removed after inactivity: {}", sid);
            self.broadcast(RealtimeMessage::SessionRemoved {
                session_id: sid,
                reason: "expired".to_string(),
            });
        }
    }

    /// Spawn the background session reaper task (exits cleanly on shutdown signal).
    pub fn spawn_reaper(&self) -> tokio::task::JoinHandle<()> {
        let state = self.clone();
        let interval_secs = self.config.reaper_interval_secs.max(1);
        let mut shutdown_rx = self.subscribe_shutdown();
        tokio::spawn(async move {
            let mut ticker =
                tokio::time::interval(std::time::Duration::from_secs(interval_secs));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                        state.sweep_sessions().await;
                    }
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            tracing::debug!("Session reaper exiting on shutdown");
                            break;
                        }
                    }
                }
            }
        })
    }
}

/// 优先级 3：把一条 transcript 叙事合成为 AssistantNarrative 合成事件的 HookInput。
/// 复用来源事件的 session 上下文；文本放入 last_assistant_message 以复用同一条
/// 提取路径（EventRecord.assistant_message）。解析失败返回 None（静默跳过）。
fn synthetic_narrative_input(source: &HookInput, text: &str) -> Option<HookInput> {
    serde_json::from_value(serde_json::json!({
        "session_id": source.session_id,
        "hook_event_name": "AssistantNarrative",
        "client": source.client,
        "cwd": source.cwd,
        "last_assistant_message": text,
        "source": "transcript",
    }))
    .ok()
}

fn ensure_session_locked<'a>(    guard: &'a mut InnerState,
    input: &HookInput,
    now: u64,
) -> &'a mut SessionRecord {
    let inferred_kind = input.infer_agent_kind();
    guard
        .sessions
        .entry(input.session_id.clone())
        .and_modify(|s| {
            if let Some(cwd) = &input.cwd {
                if s.cwd.is_none() || input.hook_event_name == "CwdChanged" {
                    s.cwd = Some(cwd.clone());
                    s.project_name = input.extract_project_name();
                }
            }
            if let Some(client) = &input.client {
                if !client.trim().is_empty() {
                    s.client = client.clone();
                }
            }
            if s.agent_type == AgentKind::Unknown && inferred_kind != AgentKind::Unknown {
                s.agent_type = inferred_kind;
                if s.client == "agent-cli" {
                    s.client = inferred_kind.default_client_name().to_string();
                }
            } else if inferred_kind != AgentKind::Unknown && input.client.is_some() {
                s.agent_type = inferred_kind;
            }
        })
        .or_insert_with(|| {
            let client = infer_client(input, inferred_kind);
            SessionRecord {
                session_id: input.session_id.clone(),
                project_name: input.extract_project_name(),
                cwd: input.cwd.clone(),
                client,
                agent_type: inferred_kind,
                status: SessionStatus::Active,
                current_tool: input.tool_name.clone(),
                created_at: now,
                last_event_at: now,
                events: Vec::new(),
            }
        })
}

fn infer_client(input: &HookInput, kind: AgentKind) -> String {
    if let Some(c) = &input.client {
        if !c.trim().is_empty() {
            return c.clone();
        }
    }
    if let Some(src) = input.extra.get("source").and_then(|v| v.as_str()) {
        if !src.trim().is_empty() {
            return src.to_string();
        }
    }
    kind.default_client_name().to_string()
}

fn update_session_status_for_event(session: &mut SessionRecord, input: &HookInput) {
    match input.hook_event_name.as_str() {
        "SessionStart" | "session_start" => {
            session.status = SessionStatus::Active;
            session.current_tool = None;
        }
        "SessionEnd" | "session_shutdown" => {
            session.status = SessionStatus::Ended;
            session.current_tool = None;
        }
        "UserPromptSubmit"
        | "PreInvocation"
        | "input"
        | "before_agent_start"
        | "agent_start"
        | "turn_start" => {
            session.status = SessionStatus::Working;
            session.current_tool = None;
        }
        "PreToolUse" | "tool_call" => {
            session.status = SessionStatus::Working;
            session.current_tool = input.tool_name.clone();
        }
        "user_bash" => {
            session.status = SessionStatus::Working;
            session.current_tool = Some("bash".to_string());
        }
        "PostToolUse" | "PostToolUseFailure" | "PostInvocation" | "tool_result" => {
            session.status = SessionStatus::Active;
            session.current_tool = None;
        }
        "Stop" | "turn_end" | "agent_end" => {
            session.status = SessionStatus::Idle;
            session.current_tool = None;
        }
        _ => {
            if session.status == SessionStatus::Stale {
                session.status = SessionStatus::Active;
            }
        }
    }
}

fn push_event_capped(session: &mut SessionRecord, event: EventRecord, max_events: usize) {
    session.events.push(event);
    if max_events > 0 && session.events.len() > max_events {
        let excess = session.events.len() - max_events;
        session.events.drain(0..excess);
    }
}

fn build_event_record(
    input: &HookInput,
    timestamp: u64,
    interaction: Option<InteractionCard>,
) -> EventRecord {
    let summary = input.build_summary();
    let detail = extract_event_detail(input).map(|d| crate::protocol::truncate_chars(&d, DETAIL_BUDGET_CHARS));
    let mut raw = serde_json::to_value(input).unwrap_or(serde_json::Value::Null);
    cap_raw_field(&mut raw, "tool_response");
    cap_raw_field(&mut raw, "tool_input");
    cap_tool_call_args(&mut raw, "toolCall");
    cap_tool_call_args(&mut raw, "tool_call");

    EventRecord {
        id: Uuid::new_v4().to_string(),
        session_id: input.session_id.clone(),
        hook_event_name: input.hook_event_name.clone(),
        tool_name: input.tool_name.clone(),
        summary,
        detail,
        raw,
        timestamp,
        interaction,
        tool_use_id: input.extract_tool_use_id(),
        assistant_message: input.extract_assistant_message(),
    }
}

fn extract_event_detail(input: &HookInput) -> Option<String> {
    match input.hook_event_name.as_str() {
        "UserPromptSubmit" | "input" | "before_agent_start" => input.extract_prompt(),
        "PreInvocation" => input
            .extract_agy_last_user_input()
            .or_else(|| input.extract_model_name()),
        "PostInvocation" => input.extract_model_name(),
        "PreToolUse" | "tool_call" => input.tool_input.as_ref().and_then(|ti| {
            [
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
                "toolSummary",
                "Description",
            ]
            .iter()
            .find_map(|k| {
                ti.get(*k)
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.to_string())
            })
            .or_else(|| serde_json::to_string_pretty(ti).ok())
        }),
        "PostToolUse" | "tool_result" => input
            .extract_pi_content()
            .or_else(|| input.error.clone())
            .or_else(|| {
                input.tool_response.as_ref().and_then(|tr| {
                    tr.get("output")
                        .or_else(|| tr.get("stdout"))
                        .or_else(|| tr.get("message"))
                        .or_else(|| tr.get("error"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| serde_json::to_string_pretty(tr).ok())
                })
            }),
        "PostToolUseFailure" => input.error.clone().or_else(|| {
            input
                .tool_response
                .as_ref()
                .and_then(|tr| serde_json::to_string_pretty(tr).ok())
        }),
        "Stop" => input
            .error
            .clone()
            .or_else(|| input.extract_assistant_message()),
        "user_bash" => input
            .extra
            .get("command")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        "Notification" => input
            .notification_data
            .as_ref()
            .map(|n| n.message.clone())
            .or_else(|| input.message.clone()),
        _ => input.message.clone(),
    }
}

fn format_response_summary(payload: &UserResponsePayload) -> String {
    if let Some(answers) = &payload.answers {
        let flat: Vec<String> = answers
            .iter()
            .filter(|a| !a.is_empty())
            .map(|a| a.join(", "))
            .collect();
        if !flat.is_empty() {
            return format!("已确认回复: {}", flat.join(" | "));
        }
    }
    if let Some(ans) = &payload.answer {
        if !ans.trim().is_empty() {
            return format!("已回复: {}", ans.trim());
        }
    }
    match payload.decision.as_deref() {
        Some("allow") | Some("accept") => "已允许继续执行".to_string(),
        Some("deny") | Some("decline") | Some("cancel") => match &payload.reason {
            Some(r) if !r.trim().is_empty() => format!("已拒绝: {}", r.trim()),
            _ => "已拒绝".to_string(),
        },
        _ => "已提交确认".to_string(),
    }
}

fn cancel_session_waiters_locked(
    guard: &mut InnerState,
    session_id: &str,
    now: u64,
    reason: &str,
    tx: &broadcast::Sender<RealtimeMessage>,
) {
    let waiter_ids: Vec<String> = guard
        .waiters
        .iter()
        .filter(|(_, w)| w.session_id == session_id)
        .map(|(id, _)| id.clone())
        .collect();

    for id in waiter_ids {
        if let Some(waiter) = guard.waiters.remove(&id) {
            if let Some(session) = guard.sessions.get_mut(&waiter.session_id) {
                if let Some(ev) = session.events.iter_mut().find(|e| e.id == waiter.event_id) {
                    if let Some(card) = ev.interaction.as_mut() {
                        card.status = InteractionStatus::Cancelled;
                        card.resolved_at = Some(now);
                        card.response_summary = Some(reason.to_string());
                        let _ = tx.send(RealtimeMessage::InteractionUpdated {
                            session_id: waiter.session_id.clone(),
                            event_id: waiter.event_id.clone(),
                            interaction: card.clone(),
                            session_status: session.status,
                            last_event_at: now,
                        });
                    }
                }
            }
            // Dropping waiter.tx wakes up rx with RecvError
        }
    }
}

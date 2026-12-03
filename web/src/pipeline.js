// Codebar FR-4 统一渲染管线 ①: 决策/状态提取 + tool 识别（BRD-002）。
// 纯函数，无 DOM 依赖；所有未知字段必须优雅穿透（NFR-5）。

const DENY_WORDS = ['deny', 'denied', 'block', 'blocked', 'reject', 'rejected'];
const ALLOW_WORDS = ['allow', 'allowed', 'approve', 'approved', 'approval'];
const ASK_WORDS = ['ask'];

const PROMPT_EVENTS = new Set(['UserPromptSubmit', 'input', 'before_agent_start']);
const LIFECYCLE_EVENTS = new Set([
  'SessionStart', 'SessionEnd', 'Stop', 'PreCompact', 'PostCompact',
  'session_start', 'session_shutdown', 'session_before_compact', 'session_compact',
  'turn_start', 'turn_end', 'agent_start', 'agent_end', 'model_select',
]);
const NOTIFICATION_EVENTS = new Set(['Notification', 'Elicitation']);
const PERMISSION_EVENTS = new Set(['PermissionRequest']);
const ASSISTANT_EVENTS = new Set(['AssistantNarrative']);
const TOOL_EVENTS = new Set([
  'PreToolUse', 'PostToolUse', 'PostToolUseFailure', 'tool_call', 'tool_result', 'user_bash',
]);

function normalizeVerdict(value) {
  const v = String(value || '').toLowerCase();
  if (!v) return null;
  if (DENY_WORDS.some((w) => v.includes(w))) return 'deny';
  if (ALLOW_WORDS.some((w) => v.includes(w))) return 'allow';
  if (ASK_WORDS.some((w) => v.includes(w))) return 'ask';
  return null;
}

/**
 * 决策提取（FR-2.1）：扫描所有已知决策字段路径。
 * @returns {{verdict: 'allow'|'deny'|'ask', reason: string|null}|null}
 */
export function extractDecision(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const hso = raw.hookSpecificOutput || raw.hook_specific_output || null;
  const verdict =
    normalizeVerdict(raw.decision) ||
    normalizeVerdict(raw.permission_decision) ||
    normalizeVerdict(raw.permissionDecision) ||
    normalizeVerdict(hso?.permissionDecision) ||
    normalizeVerdict(hso?.permission_decision);
  if (!verdict) return null;
  const reason =
    raw.reason ??
    raw.permission_decision_reason ??
    raw.permissionDecisionReason ??
    hso?.permissionDecisionReason ??
    hso?.permission_decision_reason ??
    null;
  return { verdict, reason: reason == null ? null : String(reason) };
}

/**
 * 错误状态提取（FR-4.4）。
 * @returns {string|null} 错误文本；isError 布尔标记返回占位文本
 */
export function extractError(raw) {
  if (!raw || typeof raw !== 'object') return null;
  if (typeof raw.error === 'string' && raw.error.trim()) return raw.error;
  if (raw.isError === true || raw.is_error === true) return 'Tool 执行失败 (isError)';
  return null;
}

/**
 * tool 路由键（FR-2.2），含 mcp__server__method 拆解。
 * @returns {{key: 'bash'|'edit'|'read'|'grep'|'task'|'web'|'mcp'|null, mcp: {server: string, method: string}|null}}
 */
export function parseToolKey(toolName) {
  const name = String(toolName || '').trim();
  if (!name) return { key: null, mcp: null };
  const mcpMatch = name.match(/^mcp__([^_]+(?:__[^_]+)*)__([sS]+)$/);
  // mcp__<server>__<method>: server 段可能含下划线，method 为最后一段
  if (name.startsWith('mcp__')) {
    const rest = name.slice(5);
    const idx = rest.lastIndexOf('__');
    if (idx > 0) {
      return { key: 'mcp', mcp: { server: rest.slice(0, idx), method: rest.slice(idx + 2) } };
    }
  }
  void mcpMatch;
  switch (name) {
    case 'Bash': return { key: 'bash', mcp: null };
    case 'Edit': case 'Write': case 'MultiEdit': case 'NotebookEdit':
      return { key: 'edit', mcp: null };
    case 'Read': return { key: 'read', mcp: null };
    case 'Grep': case 'Glob': return { key: 'grep', mcp: null };
    case 'Task': case 'Agent': return { key: 'task', mcp: null };
    case 'WebFetch': case 'WebSearch': return { key: 'web', mcp: null };
    default: return { key: null, mcp: null };
  }
}

function eventKind(hookEventName, toolKey) {
  const name = String(hookEventName || '');
  if (PROMPT_EVENTS.has(name)) return 'prompt';
  if (ASSISTANT_EVENTS.has(name)) return 'assistant';
  if (LIFECYCLE_EVENTS.has(name)) return 'lifecycle';
  if (NOTIFICATION_EVENTS.has(name)) return 'notification';
  if (PERMISSION_EVENTS.has(name)) return 'permission';
  if (TOOL_EVENTS.has(name) || toolKey || name.toLowerCase().includes('tool')) return 'tool';
  return 'other';
}

/** 依序取第一个非空字符串字段（NFR-5：非字符串/缺失一律穿透为 null）。 */
function strField(...values) {
  for (const v of values) {
    if (typeof v === 'string' && v.trim()) return v;
  }
  return null;
}

/**
 * 管线①: 将 EventRecord 归一为渲染视图。
 * 未知事件/字段全部保留在 raw 中，由兜底区处理（NFR-5）。
 */
export function extractEventView(ev) {
  // P0: 畸形 SSE 消息（缺 event/null）安全穿透为空视图，不抛 TypeError
  const e = ev && typeof ev === 'object' ? ev : {};
  const raw = (e.raw && typeof e.raw === 'object' && e.raw) || {};
  const { key, mcp } = parseToolKey(e.tool_name || raw.tool_name);
  const decision = extractDecision(raw);
  const errorText = extractError(raw);
  const isError = Boolean(errorText) ||
    String(e.hook_event_name || '') === 'PostToolUseFailure';
  const kind = eventKind(e.hook_event_name, key);
  return {
    id: e.id,
    hookEvent: e.hook_event_name || 'Event',
    toolName: e.tool_name || null,
    summary: e.summary || '',
    detail: e.detail || null,
    timestamp: e.timestamp,
    interaction: e.interaction || null,
    kind,
    decision,
    isError,
    errorText: errorText || (isError ? 'Tool 执行失败' : null),
    toolKey: key,
    mcp,
    // 优先级 1: Pre/Post 配对键（服务端已提升；raw 为兼容回退）
    toolUseId: strField(e.tool_use_id, raw.tool_use_id, raw.toolCallId),
    // 优先级 2/3: 模型叙事文本（Stop 结论 / transcript 合成事件）
    assistantMessage: strField(e.assistant_message, raw.last_assistant_message),
    transcriptPath: typeof raw.transcript_path === 'string' ? raw.transcript_path : null,
    raw,
  };
}

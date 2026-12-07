// Codebar FR-4 统一渲染管线 ①: 决策/状态提取 + tool 识别（BRD-002）。
// 纯函数，无 DOM 依赖；所有未知字段必须优雅穿透（NFR-5）。

const DENY_WORDS = ['deny', 'denied', 'block', 'blocked', 'reject', 'rejected'];
const ALLOW_WORDS = ['allow', 'allowed', 'approve', 'approved', 'approval'];
const ASK_WORDS = ['ask'];

const PROMPT_EVENTS = new Set(['UserPromptSubmit', 'input', 'before_agent_start']);
const LIFECYCLE_EVENTS = new Set([
  'SessionStart', 'SessionEnd', 'Stop', 'PreCompact', 'PostCompact',
  'PreInvocation', 'PostInvocation',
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
  // Claude: mcp__<server>__<method>
  if (name.startsWith('mcp__')) {
    const rest = name.slice(5);
    const idx = rest.lastIndexOf('__');
    if (idx > 0) {
      return { key: 'mcp', mcp: { server: rest.slice(0, idx), method: rest.slice(idx + 2) } };
    }
  }
  // AGY: mcp_<server>_<method> (single underscore; method may contain underscores)
  if (name.startsWith('mcp_')) {
    const rest = name.slice(4);
    const idx = rest.indexOf('_');
    if (idx > 0 && idx < rest.length - 1) {
      return { key: 'mcp', mcp: { server: rest.slice(0, idx), method: rest.slice(idx + 1) } };
    }
  }
  if (name === 'call_mcp_tool') {
    return { key: 'mcp', mcp: null };
  }
  switch (name) {
    case 'Bash': case 'bash': case 'run_command': case 'command_status': case 'send_command_input':
      return { key: 'bash', mcp: null };
    case 'Edit': case 'Write': case 'MultiEdit': case 'NotebookEdit':
    case 'edit_file': case 'write_file': case 'write_to_file':
    case 'replace_file_content': case 'multi_replace_file_content':
      return { key: 'edit', mcp: null };
    case 'Read': case 'read_file': case 'view_file': case 'view_file_outline':
    case 'view_code_item': case 'list_dir':
      return { key: 'read', mcp: null };
    case 'Grep': case 'Glob': case 'grep_search': case 'find_by_name':
      return { key: 'grep', mcp: null };
    case 'Task': case 'Agent': case 'invoke_subagent': case 'define_subagent': case 'run_workflow':
      return { key: 'task', mcp: null };
    case 'WebFetch': case 'WebSearch': case 'search_web': case 'read_url_content':
      return { key: 'web', mcp: null };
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
  const agyCall = (raw.toolCall && typeof raw.toolCall === 'object' && raw.toolCall)
    || (raw.tool_call && typeof raw.tool_call === 'object' && raw.tool_call)
    || null;
  const resolvedToolName = strField(e.tool_name, raw.tool_name, agyCall?.name);
  const { key, mcp } = parseToolKey(resolvedToolName);
  const decision = extractDecision(raw);
  const errorText = extractError(raw);
  const isError = Boolean(errorText) ||
    String(e.hook_event_name || '') === 'PostToolUseFailure';
  const kind = eventKind(e.hook_event_name, key);
  return {
    id: e.id,
    hookEvent: e.hook_event_name || 'Event',
    toolName: resolvedToolName,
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
    // 优先级 1: Pre/Post 配对键（服务端已提升；raw 为兼容回退，含 AGY toolCall.id）
    toolUseId: strField(e.tool_use_id, raw.tool_use_id, raw.toolCallId, agyCall?.id),
    // 优先级 2/3: 模型叙事文本（Stop 结论 / transcript 合成事件）
    assistantMessage: strField(e.assistant_message, raw.last_assistant_message, raw.lastAssistantMessage),
    transcriptPath: strField(raw.transcript_path, raw.transcriptPath),
    raw,
  };
}

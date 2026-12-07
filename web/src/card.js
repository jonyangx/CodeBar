// Codebar FR-2 第 2 层事件卡（右侧抽屉）: 决策区置顶 + tool 定向主体 + 载荷预算 + 兜底区。

import { h, textEl, kvRow } from './ui.js';
import { statusBadge, eventColor } from './colors.js';
import { renderToolBody } from './renderers/index.js';
import { renderPayloadSection } from './payload-dom.js';
import { renderJsonTree } from './jsonTree.js';
import { markdownToggleBlock } from './md-render.js';
import { formatTime, truncateId, escapeHtml } from './util.js';

/** 结构化渲染已消费的 raw 顶层字段；其余进入兜底区（FR-2.3） */
const RESERVED_KEYS = new Set([
  'tool_input', 'tool_response', 'decision', 'reason',
  'permission_decision', 'permissionDecision',
  'permission_decision_reason', 'permissionDecisionReason',
  'hookSpecificOutput', 'hook_specific_output',
  'transcript_path', 'transcriptPath', 'session_id', 'sessionId', 'hook_event_name', 'event', 'type',
  'tool_name', 'toolName', 'cwd', 'prompt', 'text', 'message',
  'notification_type', 'isError', 'is_error', 'error', 'stop_reason', 'stopReason',
  'message_count', 'messageCount', 'client', 'agent', 'agent_kind',
  'permission_data', 'notification_data', 'questions',
  // 优先级 1/2/3 提升字段：结构化渲染已消费，不再落入兜底区
  'tool_use_id', 'toolCallId', 'last_assistant_message', 'lastAssistantMessage',
  // AGY protojson 通用字段
  'conversationId', 'hookEventName', 'toolCall', 'tool_call',
  'workspacePaths', 'artifactDirectoryPath', 'modelName', 'lastUserInput',
  'stepIdx', 'invocationNum', 'initialNumSteps', 'executionNum',
  'terminationReason', 'fullyIdle', 'continuationActive',
]);

function fallbackSection(view) {
  const rest = {};
  for (const [k, v] of Object.entries(view.raw || {})) {
    if (!RESERVED_KEYS.has(k)) rest[k] = v;
  }
  const keys = Object.keys(rest);
  const wrap = h('details', 'raw-json fallback-section');
  const summary = h('summary');
  summary.textContent = keys.length > 0 ? `原始 JSON（${keys.length} 个未结构化字段）` : '原始 JSON';
  wrap.appendChild(summary);
  wrap.appendChild(renderJsonTree(view.raw));
  return wrap;
}

function decisionBlock(view) {
  if (!view.decision && !view.errorText) return null;
  let el;
  if (view.decision) {
    el = h('div', `decision-block d-${view.decision.verdict}`);
    const verdict = { allow: 'ALLOW · 允许', deny: 'DENY · 已拒绝', ask: 'ASK · 待确认' }[view.decision.verdict];
    el.appendChild(textEl('div', 'decision-verdict', verdict));
    if (view.decision.reason) el.appendChild(textEl('div', 'decision-reason', view.decision.reason));
  } else {
    el = h('div', 'decision-block d-deny error-block');
    el.appendChild(textEl('div', 'decision-verdict', 'ERROR · 执行失败'));
    el.appendChild(textEl('div', 'decision-reason', view.errorText));
  }
  return el;
}

function kindBody(view) {
  // FR-4.1 Notification / FR-4.2 生命周期 / FR-4.3 prompt / FR-2.2 tool
  if (view.kind === 'notification') {
    const el = h('div', 'tool-body');
    const msg = view.raw?.message ?? view.raw?.notification_data?.message ?? view.summary;
    if (msg) {
      const bubble = h('div', 'msg-bubble msg-text');
      bubble.textContent = String(msg);
      el.appendChild(bubble);
    }
    const ntype = view.raw?.notification_type ?? view.raw?.notification_data?.notification_type;
    if (ntype) el.appendChild(kvRow('类型', String(ntype)));
    return el;
  }
  if (view.kind === 'assistant') {
    // 优先级 3: transcript 增量叙事 —— 正文即事件主主体
    const el = h('div', 'tool-body');
    const bubble = h('div', 'msg-bubble msg-text');
    bubble.textContent = view.assistantMessage || view.summary || '';
    el.appendChild(bubble);
    return el;
  }
  if (view.kind === 'lifecycle' || view.kind === 'other') {
    const el = h('div', 'tool-body');
    // 优先级 2: Stop 携带 last_assistant_message 时，结论文本为主体
    if (view.assistantMessage) {
      const bubble = h('div', 'msg-bubble msg-text assistant-bubble');
      bubble.textContent = view.assistantMessage;
      el.appendChild(bubble);
    } else {
      const bubble = h('div', 'lifecycle-text');
      bubble.textContent = view.summary || view.hookEvent;
      el.appendChild(bubble);
    }
    if (view.hookEvent === 'PreInvocation' && view.raw?.lastUserInput) {
      const promptBubble = h('div', 'msg-bubble msg-prompt');
      promptBubble.textContent = String(view.raw.lastUserInput);
      el.appendChild(promptBubble);
    }
    if (view.raw?.modelName) el.appendChild(kvRow('模型', String(view.raw.modelName)));
    if (view.raw?.invocationNum != null) el.appendChild(kvRow('调用序号', String(view.raw.invocationNum)));
    if (view.raw?.initialNumSteps != null) el.appendChild(kvRow('初始步数', String(view.raw.initialNumSteps)));
    if (view.raw?.executionNum != null) el.appendChild(kvRow('执行轮次', String(view.raw.executionNum)));
    if (view.raw?.stop_reason) el.appendChild(kvRow('stop_reason', String(view.raw.stop_reason)));
    else if (view.raw?.terminationReason) el.appendChild(kvRow('terminationReason', String(view.raw.terminationReason)));
    if (view.raw?.fullyIdle != null) el.appendChild(kvRow('fullyIdle', String(view.raw.fullyIdle)));
    if (view.raw?.continuationActive === true) el.appendChild(kvRow('continuationActive', 'true'));
    if (view.raw?.message_count != null) el.appendChild(kvRow('消息数', String(view.raw.message_count)));
    return el;
  }
  if (view.kind === 'prompt') {
    const el = h('div', 'tool-body');
    const bubble = h('div', 'msg-bubble msg-prompt');
    bubble.textContent = String((view.raw?.prompt ?? view.raw?.text ?? view.summary) || '');
    el.appendChild(bubble);
    return el;
  }
  // tool / permission: 走定向渲染器
  return renderToolBody(view);
}

/**
 * 构建事件卡内容（不含抽屉壳）。
 * @param {object} view - extractEventView 产出
 */
export function buildEventCardContent(view) {
  const wrap = h('div', 'evcard');

  // 头部
  const head = h('div', 'evcard-head');
  const color = eventColor(view);
  const title = h('div', 'evcard-title');
  title.appendChild(textEl('span', `tl-marker ${color.cls}`, color.marker));
  title.appendChild(textEl('span', 'evcard-event', view.hookEvent));
  if (view.toolName) title.appendChild(textEl('span', 'ev-tag tool', view.toolName));
  if (view.mcp) title.appendChild(textEl('span', 'ev-tag sub', `${view.mcp.server} · ${view.mcp.method}`));
  // FR-1.6: 配对完成标记
  if (view.post) title.appendChild(textEl('span', 'ev-tag sub', `↳ ${view.post.hookEvent} 已合并`));
  const badge = statusBadge(view);
  if (badge) title.appendChild(textEl('span', `tl-badge b-${badge.toLowerCase()}`, badge));
  const close = textEl('button', 'evcard-close', '✕');
  head.append(title, close);
  wrap.appendChild(head);

  // FR-2.1 决策区置顶 / FR-4.4 错误置顶
  const dec = decisionBlock(view);
  if (dec) wrap.appendChild(dec);

  // 主体区
  const body = kindBody(view);
  if (body) wrap.appendChild(body);

  // FR-3 载荷区（FR-1.6: 配对行用 Post 的 tool_response —— Pre 本身没有输出）
  const payloadView = view.post
    ? { ...view, raw: { ...view.raw, tool_response: view.post.raw?.tool_response ?? view.raw?.tool_response } }
    : view;
  const payload = renderPayloadSection(payloadView);
  if (payload) wrap.appendChild(payload);

  // FR-2.3 兜底区
  wrap.appendChild(fallbackSection(view));

  // FR-2.4 元信息行
  const meta = h('div', 'evcard-meta');
  meta.appendChild(textEl('span', 'evcard-meta-item', `session ${truncateId(view.raw?.session_id, 12)}`));
  meta.appendChild(textEl('span', 'evcard-meta-item', formatTime(view.timestamp)));
  if (view.toolUseId) {
    meta.appendChild(textEl('span', 'evcard-meta-item', `call ${truncateId(view.toolUseId, 14)}`));
  }
  if (view.transcriptPath) {
    meta.appendChild(textEl('span', 'evcard-meta-item', `transcript ${escapeHtml(view.transcriptPath)}`));
  }
  wrap.appendChild(meta);

  return { wrap, closeBtn: close };
}

/**
 * 抽屉控制器。
 */
export function createDrawer({ overlayEl, drawerEl, dialog }) {
  function close() {
    if (dialog) {
      if (dialog.open) dialog.close();
      return;
    }
    drawerEl.classList.remove('open');
    overlayEl.classList.remove('show');
  }

  if (!dialog) {
    overlayEl.addEventListener('click', close);
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && drawerEl.classList.contains('open')) close();
    });
  }

  function bindCloseButton(button) {
    button.setAttribute('aria-label', '关闭事件详情');
    if (dialog) button.autofocus = true;
    button.addEventListener('click', close);
  }

  function open(view) {
    drawerEl.innerHTML = '';
    try {
      const { wrap, closeBtn } = buildEventCardContent(view);
      drawerEl.appendChild(wrap);
      bindCloseButton(closeBtn);
    } catch (err) {
      // P0: 载荷畸形炸掉事件卡时降级为原始 JSON，抽屉仍可打开/关闭
      console.error('[card] 事件卡渲染失败，已降级:', err);
      renderFallbackCard(err, view);
    }
    if (dialog) {
      dialog.showModal();
      dialog.scrollTop = 0;
    } else {
      drawerEl.classList.add('open');
      overlayEl.classList.add('show');
    }
  }

  function renderFallbackCard(err, view) {
    const wrap = h('div', 'evcard');
    const head = h('div', 'evcard-head');
    head.appendChild(textEl('span', 'evcard-event', '⚠ 事件卡渲染失败'));
    const closeBtn = textEl('button', 'evcard-close', '✕');
    head.appendChild(closeBtn);
    wrap.appendChild(head);
    const box = h('div', 'decision-block d-deny');
    box.appendChild(textEl('div', 'decision-verdict', '载荷畸形导致结构化渲染失败，已降级为原始 JSON'));
    box.appendChild(textEl('div', 'decision-reason', String((err && err.message) || err)));
    wrap.appendChild(box);
    const pre = h('pre', 'code-pre');
    try {
      pre.textContent = JSON.stringify(view?.raw ?? {}, null, 2);
    } catch {
      pre.textContent = '[对象无法序列化]';
    }
    wrap.appendChild(pre);
    drawerEl.appendChild(wrap);
    bindCloseButton(closeBtn);
  }

  return { open, close };
}

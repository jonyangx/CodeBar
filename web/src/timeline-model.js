// Codebar FR-1.4 连续同类折叠 + FR-1.5 组合过滤器 + FR-1.6 Pre/Post 配对（BRD-002）。

const GROUP_MIN = 3;

const PRE_PAIR_EVENTS = new Set(['PreToolUse', 'tool_call']);
export const POST_PAIR_EVENTS = new Set(['PostToolUse', 'PostToolUseFailure', 'tool_result']);

/**
 * FR-1.6 Pre/Post 配对：同一次工具调用的 PreToolUse 与 PostToolUse/
 * PostToolUseFailure 凭 tool_use_id（Pi 为 toolCallId 别名，管线已归一）合并为
 * 单行 —— Post 内嵌进 Pre 视图（v.post），未决的 Pre 标记 v.pending（RUN 徽标）。
 * 借鉴 ccglass 的 agent-loop 配对思路：一行读作一次完整的工具调用。
 * 纯函数；找不到匹配 Pre 的 Post 独立成行（NFR-5 兜底），交互卡片行不参与。
 */
export function pairToolEvents(views) {
  const out = [];
  const open = new Map(); // toolUseId -> out 中未决 Pre 视图的下标
  for (const v of views) {
    if (v.interaction || !v.toolUseId) {
      out.push(v);
      continue;
    }
    if (PRE_PAIR_EVENTS.has(v.hookEvent)) {
      open.set(v.toolUseId, out.length);
      out.push({ ...v, pending: true, post: null });
      continue;
    }
    if (POST_PAIR_EVENTS.has(v.hookEvent)) {
      const idx = open.get(v.toolUseId);
      if (idx == null) {
        out.push(v); // 无匹配 Pre（服务重启等）→ 独立成行
        continue;
      }
      const pre = out[idx];
      pre.post = v;
      pre.pending = false;
      // 合并状态：Post 的错误 / 决策优先呈现
      if (v.isError) {
        pre.isError = true;
        pre.errorText = v.errorText || pre.errorText;
      }
      if (v.decision) pre.decision = v.decision;
      continue; // Post 已并入 Pre，不再独立成行
    }
    out.push(v);
  }
  return out;
}

/**
 * 将事件视图流折叠为段: [{type:'single', view}] | [{type:'group', key, count, events}]。
 * 交互确认卡片、prompt、lifecycle 等特殊行永不折叠。
 */
export function groupEvents(events, { minGroup = GROUP_MIN } = {}) {
  const segments = [];
  let run = [];
  let runKey = null;

  const flush = () => {
    if (run.length === 0) return;
    if (run.length >= minGroup) {
      segments.push({ type: 'group', key: runKey, count: run.length, events: run });
    } else {
      for (const v of run) segments.push({ type: 'single', view: v });
    }
    run = [];
    runKey = null;
  };

  for (const v of events) {
    const groupable =
      !v.interaction && (v.kind === 'tool' || v.kind === 'other' || v.kind === 'notification');
    const key = groupable ? `${v.hookEvent}::${v.toolName || ''}` : null;
    if (groupable && key === runKey) {
      run.push(v);
    } else {
      flush();
      if (groupable) {
        run = [v];
        runKey = key;
      } else {
        segments.push({ type: 'single', view: v });
      }
    }
  }
  flush();
  return segments;
}

/**
 * FR-1.5 组合过滤器。
 * @param {Array} views - extractEventView 产出
 * @param {{denyOnly?: boolean, tool?: string, keyword?: string, timeRangeSecs?: number, nowMs?: number}} filters
 */
export function applyFilters(views, filters = {}) {
  const { denyOnly, tool, keyword, timeRangeSecs, nowMs } = filters;
  const toolLower = tool ? String(tool).trim().toLowerCase() : null;
  const kwLower = keyword ? String(keyword).trim().toLowerCase() : null;
  const minTs = timeRangeSecs && nowMs ? nowMs - timeRangeSecs * 1000 : null;
  return views.filter((v) => {
    if (denyOnly && v.decision?.verdict !== 'deny') return false;
    if (toolLower) {
      const tn = String(v.toolName || v.hookEvent || '').toLowerCase();
      if (!tn.includes(toolLower)) return false;
    }
    if (kwLower) {
      const hay = [
        v.summary || '',
        v.hookEvent || '',
        JSON.stringify(v.raw?.tool_input || v.raw?.toolCall?.args || {}),
        // 配对行把 Post 的 tool_response 也纳入关键词检索
        v.post ? JSON.stringify(v.post.raw?.tool_response ?? v.post.raw?.tool_input ?? {}) : '',
      ].join(' ').toLowerCase();
      if (!hay.includes(kwLower)) return false;
    }
    if (minTs != null && Number(v.timestamp) < minTs) return false;
    return true;
  });
}

// Codebar FR-1.4 连续同类折叠 + FR-1.5 组合过滤器（纯逻辑，BRD-002）。

const GROUP_MIN = 3;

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
      const hay = `${v.summary || ''} ${v.hookEvent || ''} ${JSON.stringify(v.raw?.tool_input || {})}`.toLowerCase();
      if (!hay.includes(kwLower)) return false;
    }
    if (minTs != null && Number(v.timestamp) < minTs) return false;
    return true;
  });
}

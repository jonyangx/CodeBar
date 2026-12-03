// Codebar §5 事件颜色映射（BRD-002）。
// 决策色（红/黄）优先级高于工具类别色（FR-5.1）。

/**
 * @param {object} view - pipeline.extractEventView 产出的事件视图
 * @returns {{cls: string, marker: string, label: string}}
 */
export function eventColor(view) {
  if (!view) return { cls: 'c-unknown', marker: '○', label: '未知' };
  if (view.decision?.verdict === 'deny' || view.isError) {
    return { cls: 'c-deny', marker: '▲', label: view.decision?.verdict === 'deny' ? 'DENY' : 'ERR' };
  }
  if (view.decision?.verdict === 'ask') {
    return { cls: 'c-ask', marker: '●', label: 'ASK' };
  }
  switch (view.kind) {
    case 'prompt':
      return { cls: 'c-prompt', marker: '●', label: 'PROMPT' };
    case 'assistant':
      return { cls: 'c-assistant', marker: '✎', label: 'AI' };
    case 'lifecycle':
      return { cls: 'c-lifecycle', marker: '●', label: 'LIFE' };
    case 'notification':
      return { cls: 'c-ask', marker: '▲', label: 'NOTIFY' };
    case 'permission':
      return { cls: 'c-ask', marker: '▲', label: 'ASK' };
    default:
      break;
  }
  switch (view.toolKey) {
    case 'bash': return { cls: 'c-bash', marker: '●', label: 'BASH' };
    case 'edit': return { cls: 'c-edit', marker: '●', label: 'EDIT' };
    case 'read': case 'grep': return { cls: 'c-read', marker: '●', label: 'READ' };
    case 'web': return { cls: 'c-web', marker: '●', label: 'WEB' };
    case 'task': return { cls: 'c-task', marker: '●', label: 'TASK' };
    case 'mcp': return { cls: 'c-task', marker: '●', label: 'MCP' };
    default: return { cls: 'c-unknown', marker: '○', label: 'EVT' };
  }
}

/** 状态徽标文本（FR-1.1）。pending = PreToolUse 已发出、PostToolUse 未回填（FR-1.6 配对）。 */
export function statusBadge(view) {
  if (view.decision?.verdict === 'deny') return 'DENY';
  if (view.isError) return 'ERROR';
  if (view.decision?.verdict === 'ask') return 'ASK';
  if (view.pending) return 'RUN';
  if (view.decision?.verdict === 'allow') return 'ALLOW';
  return null;
}

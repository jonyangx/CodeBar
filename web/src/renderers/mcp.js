// Codebar FR-2.2 mcp__* 渲染: server 名 + method（去前缀）+ 参数摘要表。

import { h, textEl, kvRow } from '../ui.js';

export function renderMcp(view) {
  const mcp = view.mcp || parseMcp(view.toolName);
  if (!mcp) return null;
  const el = h('div', 'tool-body');
  el.appendChild(kvRow('MCP Server', mcp.server));
  el.appendChild(kvRow('Method', mcp.method));

  const input = view.raw?.tool_input || {};
  const keys = Object.keys(input);
  if (keys.length > 0) {
    const table = h('div', 'kv-table');
    table.appendChild(textEl('div', 'code-label', '参数'));
    for (const k of keys) {
      const v = input[k];
      const row = h('div', 'kv-row');
      row.appendChild(textEl('span', 'kv-label', k));
      const val = textEl('span', 'kv-value');
      const str = typeof v === 'string' ? v : JSON.stringify(v);
      val.textContent = str.length > 300 ? `${str.slice(0, 300)}…` : str;
      row.appendChild(val);
      table.appendChild(row);
    }
    el.appendChild(table);
  }
  return el;
}

function parseMcp(name) {
  const n = String(name || '');
  if (!n.startsWith('mcp__')) return null;
  const rest = n.slice(5);
  const idx = rest.lastIndexOf('__');
  if (idx <= 0) return null;
  return { server: rest.slice(0, idx), method: rest.slice(idx + 2) };
}

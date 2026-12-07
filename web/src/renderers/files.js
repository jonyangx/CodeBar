// Codebar FR-2.2 Read / Grep / Glob 渲染: 路径/模式 + 命中列表。

import { h, textEl, kvRow, codeBlock } from '../ui.js';
import { budgetInfo } from '../payload.js';
import { capText } from '../util.js';

export function renderRead(view) {
  const input = view.raw?.tool_input || view.raw?.toolCall?.args || {};
  const path = typeof input.file_path === 'string'
    ? input.file_path
    : typeof input.Path === 'string'
      ? input.Path
      : typeof input.AbsolutePath === 'string'
        ? input.AbsolutePath
        : typeof input.DirectoryPath === 'string'
          ? input.DirectoryPath
          : null;
  if (!path) return null;
  const el = h('div', 'tool-body');
  el.appendChild(kvRow('文件', path));
  const start = input.offset ?? input.StartLine;
  if (start != null) el.appendChild(kvRow('起始行', String(start)));
  if (input.limit != null) el.appendChild(kvRow('读取行数', String(input.limit)));
  if (input.EndLine != null) el.appendChild(kvRow('结束行', String(input.EndLine)));
  return el;
}

export function renderGrep(view) {
  const input = view.raw?.tool_input || view.raw?.toolCall?.args || {};
  const pattern = input.pattern ?? input.Pattern ?? input.query ?? input.Query;
  if (pattern == null) return null;
  const el = h('div', 'tool-body');
  const isGlob = view.toolName === 'Glob' || view.toolName === 'find_by_name';
  el.appendChild(codeBlock(String(pattern), 'bash', isGlob ? 'Glob 模式' : '匹配模式'));
  const scope = input.path || input.SearchPath || input.SearchDirectory;
  if (scope) el.appendChild(kvRow('范围', String(scope)));
  const glob = input.glob || (Array.isArray(input.Includes) ? input.Includes.join(', ') : input.Includes);
  if (glob) el.appendChild(kvRow('文件过滤', String(glob)));
  if (input.output_mode) el.appendChild(kvRow('输出模式', String(input.output_mode)));

  // 命中列表（FR-2.2 Grep）: PostToolUse 的 tool_response 内容按行呈现
  const resp = view.raw?.tool_response;
  const text = typeof resp === 'string' ? resp : typeof resp?.content === 'string' ? resp.content : null;
  if (text) {
    const info = budgetInfo(text);
    const hits = h('div', 'grep-hits');
    hits.appendChild(textEl('div', 'code-label', `命中（${info.lines} 行）`));
    const list = h('div', 'grep-list');
    const lines = info.oversized ? text.split('\n').slice(0, 50) : text.split('\n');
    for (const line of lines) {
      const item = h('div', 'grep-hit');
      item.textContent = capText(line, 1000);
      list.appendChild(item);
    }
    if (info.oversized) list.appendChild(textEl('div', 'grep-more', `… 其余命中请在下方响应载荷区展开`));
    hits.appendChild(list);
    el.appendChild(hits);
  }
  return el;
}

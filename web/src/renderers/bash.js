// Codebar FR-2.2 Bash 渲染: 命令代码块（Shiki）+ cwd + 后台标记。

import { h, textEl, kvRow, codeBlock } from '../ui.js';

export function renderBash(view) {
  const input = view.raw?.tool_input || {};
  const cmd = typeof input.command === 'string' ? input.command : null;
  if (!cmd) return null;

  const el = h('div', 'tool-body');
  el.appendChild(codeBlock(cmd, 'bash', '命令'));
  if (view.raw?.cwd) el.appendChild(kvRow('cwd', view.raw.cwd));
  if (input.description) el.appendChild(kvRow('说明', input.description));
  if (input.run_in_background) {
    el.appendChild(kvRow('执行方式', '后台运行 (run_in_background)'));
  }
  if (input.timeout) el.appendChild(kvRow('超时', `${input.timeout}ms`));
  return el;
}

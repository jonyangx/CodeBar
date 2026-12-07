// Codebar FR-2.2 Bash 渲染: 命令代码块（Shiki）+ cwd + 后台标记。

import { h, textEl, kvRow, codeBlock } from '../ui.js';

export function renderBash(view) {
  const input = view.raw?.tool_input || view.raw?.toolCall?.args || {};
  const cmd = typeof input.command === 'string'
    ? input.command
    : typeof input.CommandLine === 'string'
      ? input.CommandLine
      : null;
  if (!cmd) return null;

  const el = h('div', 'tool-body');
  el.appendChild(codeBlock(cmd, 'bash', '命令'));
  if (view.raw?.cwd) el.appendChild(kvRow('cwd', view.raw.cwd));
  const desc = input.description || input.toolSummary || input.Description;
  if (desc) el.appendChild(kvRow('说明', desc));
  if (input.run_in_background || input.IsDaemon) {
    el.appendChild(kvRow('执行方式', input.IsDaemon ? '后台守护进程 (IsDaemon)' : '后台运行 (run_in_background)'));
  }
  if (input.BypassSandbox) {
    el.appendChild(kvRow('沙箱', 'BypassSandbox = true'));
  }
  const timeout = input.timeout ?? input.WaitMsBeforeAsync;
  if (timeout != null) el.appendChild(kvRow('超时', `${timeout}ms`));
  return el;
}

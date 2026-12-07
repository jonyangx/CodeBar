// Codebar FR-2.2 Task/Agent 与 WebFetch/WebSearch 渲染。

import { h, textEl, kvRow, codeBlock } from '../ui.js';
import { capText } from '../util.js';

export function renderTask(view) {
  const input = view.raw?.tool_input || view.raw?.toolCall?.args || {};
  const agentType = input.subagent_type || input.TypeName || input.Name || view.raw?.agent_type;
  const prompt = typeof input.prompt === 'string'
    ? input.prompt
    : typeof input.Prompt === 'string'
      ? input.Prompt
      : (view.raw?.prompt ?? null);
  const description = input.description || input.Description || input.Role;
  if (agentType == null && prompt == null && description == null) return null;

  const el = h('div', 'tool-body');
  if (agentType) el.appendChild(kvRow('Agent 类型', String(agentType)));
  if (description) el.appendChild(kvRow('子任务描述', String(description)));

  // prompt 首段 + 按需展开全文
  if (prompt) {
    const firstPara = capText(String(prompt).split(/\n\s*\n/)[0], 5000);
    const block = h('div', 'task-prompt');
    block.appendChild(textEl('div', 'code-label', 'Prompt'));
    const p = textEl('div', 'task-prompt-text', firstPara);
    block.appendChild(p);
    if (firstPara.length < String(prompt).length) {
      const btn = textEl('button', 'btn btn-ghost', '展开全文');
      const full = textEl('div', 'task-prompt-full', String(prompt));
      full.hidden = true;
      btn.addEventListener('click', () => {
        full.hidden = !full.hidden;
        p.hidden = !full.hidden;
        btn.textContent = full.hidden ? '展开全文' : '收起';
      });
      block.append(btn, full);
    }
    el.appendChild(block);
  }
  return el;
}

export function renderWeb(view) {
  const input = view.raw?.tool_input || view.raw?.toolCall?.args || {};
  const url = input.url || input.Url || null;
  const primary = url || input.query || input.Query || null;
  if (primary == null) return null;
  const el = h('div', 'tool-body');
  const label = url ? 'URL' : '查询';
  el.appendChild(kvRow(label, String(primary)));
  if (input.prompt) el.appendChild(kvRow('提取要求', String(input.prompt)));
  if (input.domain) el.appendChild(kvRow('优先域名', String(input.domain)));
  if (input.allowed_domains?.length) el.appendChild(kvRow('限定域名', input.allowed_domains.join(', ')));
  if (input.blocked_domains?.length) el.appendChild(kvRow('排除域名', input.blocked_domains.join(', ')));
  return el;
}

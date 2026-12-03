// Codebar FR-2.2 Edit/Write/NotebookEdit 渲染: 文件路径 + 行级 diff（不以 JSON 显示，AC-2）。

import { computeLineDiff } from '../diff.js';
import { h, textEl, kvRow, diffView } from '../ui.js';

function oneEditRow(edit, index) {
  const box = h('div', 'edit-box');
  if (index > 0 || Array.isArray(edit)) box.appendChild(textEl('div', 'edit-index', `编辑 #${index + 1}`));
  const oldStr = typeof edit.old_string === 'string' ? edit.old_string : '';
  const newStr = typeof edit.new_string === 'string' ? edit.new_string : '';
  if (edit.old_string != null || edit.new_string != null) {
    box.appendChild(diffView(computeLineDiff(oldStr, newStr), null));
    if (edit.replace_all) box.appendChild(kvRow('replace_all', 'true（全部替换）'));
  } else if (typeof edit.content === 'string') {
    // Write 工具: 直接写全文，按新增 diff 呈现
    box.appendChild(diffView(computeLineDiff('', edit.content), null));
  } else {
    box.appendChild(textEl('pre', 'code-block code-pre', JSON.stringify(edit, null, 2)));
  }
  return box;
}

export function renderEdit(view) {
  const input = view.raw?.tool_input || {};
  const filePath = input.file_path || input.notebook_path || null;
  const edits = Array.isArray(input.edits)
    ? input.edits
    : (input.old_string != null || input.new_string != null || input.content != null ? [input] : []);

  if (!filePath && edits.length === 0) return null;

  const el = h('div', 'tool-body');
  if (filePath) el.appendChild(kvRow('文件', filePath));
  if (input.description) el.appendChild(kvRow('说明', input.description));
  edits.forEach((edit, i) => el.appendChild(oneEditRow(edit, i)));
  return el;
}

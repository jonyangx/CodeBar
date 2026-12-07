// Codebar FR-2.2 Edit/Write/NotebookEdit 渲染: 文件路径 + 行级 diff（不以 JSON 显示，AC-2）。

import { computeLineDiff } from '../diff.js';
import { h, textEl, kvRow, diffView } from '../ui.js';

function oneEditRow(edit, index) {
  const box = h('div', 'edit-box');
  if (index > 0 || Array.isArray(edit)) box.appendChild(textEl('div', 'edit-index', `编辑 #${index + 1}`));
  const oldVal = edit.old_string ?? edit.Target ?? edit.TargetContent;
  const newVal = edit.new_string ?? edit.Replacement ?? edit.ReplacementContent;
  const contentVal = edit.content ?? edit.Content ?? edit.CodeContent;
  const oldStr = typeof oldVal === 'string' ? oldVal : '';
  const newStr = typeof newVal === 'string' ? newVal : '';
  if (oldVal != null || newVal != null) {
    box.appendChild(diffView(computeLineDiff(oldStr, newStr), null));
    if (edit.replace_all || edit.AllowMultiple) box.appendChild(kvRow('replace_all', 'true（全部替换）'));
  } else if (typeof contentVal === 'string') {
    // Write / write_file 工具: 直接写全文，按新增 diff 呈现
    box.appendChild(diffView(computeLineDiff('', contentVal), null));
  } else {
    box.appendChild(textEl('pre', 'code-block code-pre', JSON.stringify(edit, null, 2)));
  }
  return box;
}

export function renderEdit(view) {
  const input = view.raw?.tool_input || view.raw?.toolCall?.args || {};
  const filePath = input.file_path || input.notebook_path || input.Path || input.TargetFile || null;
  const rawEdits = Array.isArray(input.edits)
    ? input.edits
    : Array.isArray(input.Edits)
      ? input.Edits
      : Array.isArray(input.ReplacementChunks)
        ? input.ReplacementChunks
        : null;
  const hasSingleEdit =
    input.old_string != null || input.new_string != null || input.content != null ||
    input.Target != null || input.Replacement != null || input.Content != null ||
    input.TargetContent != null || input.ReplacementContent != null || input.CodeContent != null;
  const edits = rawEdits || (hasSingleEdit ? [input] : []);

  if (!filePath && edits.length === 0) return null;

  const el = h('div', 'tool-body');
  if (filePath) el.appendChild(kvRow('文件', filePath));
  const desc = input.description || input.Description;
  if (desc) el.appendChild(kvRow('说明', desc));
  edits.forEach((edit, i) => el.appendChild(oneEditRow(edit, i)));
  return el;
}

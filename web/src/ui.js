// Codebar DOM 辅助: 轻量 element 构建器 + 通用小组件（FR-2 事件卡共用）。

import { escapeHtml, capText } from './util.js';
import { highlightInto } from './highlight.js';

export function h(tag, cls, html) {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (html != null) el.innerHTML = html;
  return el;
}

export function textEl(tag, cls, text) {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  el.textContent = text ?? '';
  return el;
}

/** KV 行（FR-2.2 各渲染器共用的小元信息行） */
export function kvRow(label, value) {
  const row = h('div', 'kv-row');
  row.appendChild(textEl('span', 'kv-label', label));
  const val = textEl('span', 'kv-value');
  val.textContent = value == null ? '' : String(value);
  row.appendChild(val);
  return row;
}

/**
 * 代码块（Shiki 异步高亮，失败降级纯文本 —— 边界处理）。
 * @param {string} code
 * @param {'bash'|'json'|'diff'|'markdown'} lang
 */
export function codeBlock(code, lang, label) {
  const wrap = h('div', 'code-block');
  if (label) wrap.appendChild(textEl('div', 'code-label', label));
  const pre = h('pre', 'code-pre');
  const codeEl = h('code');
  pre.appendChild(codeEl);
  wrap.appendChild(pre);
  highlightInto(codeEl, code, lang);
  return wrap;
}

/** 行级 diff 视图（FR-2.2 Edit/Write，AC-2） */
export function diffView(diffResult, label) {
  const wrap = h('div', 'diff-view');
  if (label) wrap.appendChild(textEl('div', 'code-label', label));
  for (const line of diffResult.lines) {
    const row = h('div', `diff-line d-${line.type}`);
    row.appendChild(textEl('span', 'diff-sign', line.type === 'add' ? '+' : line.type === 'del' ? '-' : ' '));
    // 单行封顶: 防止巨型单行（如压缩 JSON）把 diff DOM 撑爆
    row.appendChild(textEl('span', 'diff-text', capText(line.text, 2000)));
    wrap.appendChild(row);
  }
  if (diffResult.truncated) {
    wrap.appendChild(textEl('div', 'diff-truncated', '… 差异块过大，已整块呈现（未做行级对齐）'));
  }
  return wrap;
}

/** HTML 文本安全渲染辅助（等价 escapeHtml，模板用） */
export { escapeHtml };

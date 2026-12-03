// Codebar FR-2.3 兜底 JSON 树（A1: 手写 vanilla 实现，懒渲染 NFR-2）。
// 未知字段统一折叠为可展开 JSON 树；深层子节点首次展开时才构建。

import { h, textEl } from './ui.js';

function previewOf(value) {
  if (Array.isArray(value)) return `Array(${value.length})`;
  if (value && typeof value === 'object') {
    const keys = Object.keys(value);
    return `{${keys.length} keys}`;
  }
  if (typeof value === 'string') return `"${value.length > 60 ? `${value.slice(0, 60)}…` : value}"`;
  return String(value);
}

function primitiveEl(value) {
  let cls = 'jt-num';
  let text = String(value);
  if (typeof value === 'string') { cls = 'jt-str'; text = `"${value}"`; }
  else if (typeof value === 'boolean') { cls = 'jt-bool'; }
  else if (value === null || value === undefined) { cls = 'jt-null'; text = 'null'; }
  return textEl('span', `jt-val ${cls}`, text);
}

function nodeEl(key, value, depth) {
  const wrap = h('div', 'jt-node');
  const isBranch = value && typeof value === 'object';

  if (!isBranch) {
    wrap.appendChild(textEl('span', 'jt-key', key == null ? '·' : `${key}:`));
    wrap.appendChild(primitiveEl(value));
    return wrap;
  }

  const head = h('div', 'jt-head jt-toggle');
  head.appendChild(textEl('span', 'jt-arrow', '▸'));
  head.appendChild(textEl('span', 'jt-key', key == null ? '·' : `${key}:`));
  head.appendChild(textEl('span', 'jt-preview', previewOf(value)));
  wrap.appendChild(head);

  const body = h('div', 'jt-children');
  body.hidden = true;
  wrap.appendChild(body);

  let built = false;
  head.addEventListener('click', () => {
    const isOpen = !body.hidden;
    if (!isOpen && !built) {
      for (const [k, v] of Object.entries(value)) {
        body.appendChild(nodeEl(k, v, depth + 1));
      }
      built = true;
    }
    body.hidden = isOpen;
    wrap.classList.toggle('jt-open', !isOpen);
    head.querySelector('.jt-arrow').textContent = isOpen ? '▸' : '▾';
    const preview = head.querySelector('.jt-preview');
    preview.hidden = !isOpen;
  });

  // 顶层默认展开一层
  if (depth === 0) head.click();
  return wrap;
}

/**
 * 渲染可折叠 JSON 树。
 * @param {*} value 任意 JSON 值
 * @returns {HTMLElement}
 */
export function renderJsonTree(value) {
  const root = h('div', 'json-tree');
  root.appendChild(nodeEl(null, value, 0));
  return root;
}

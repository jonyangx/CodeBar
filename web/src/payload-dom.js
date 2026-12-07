// Codebar FR-3 第 3 层载荷渲染: 预算控制 + content 气泡 + Markdown 切换 + 一键复制。
// 服务于事件卡的 tool_response 等巨型字段（BRD-002）。

import { budgetInfo, buildJqCommand, isContentArray } from './payload.js';
import { isMarkdownFieldValue, looksLikeMarkdown } from './markdown.js';
import { markdownToggleBlock } from './md-render.js';
import { renderJsonTree } from './jsonTree.js';
import { h, textEl, kvRow, codeBlock } from './ui.js';
import { fmtBytes, copyText, capText } from './util.js';

function copyButton(label, getText) {
  const btn = textEl('button', 'btn btn-ghost copy-btn', label);
  btn.addEventListener('click', async () => {
    let text;
    try {
      text = getText();
    } catch (err) {
      // P0: 巨型载荷 JSON.stringify 可抛 RangeError，点击不崩、给出提示
      console.error('[payload] 复制内容生成失败:', err);
      btn.textContent = '✗ 内容过大，无法复制';
      setTimeout(() => { btn.textContent = label; }, 1500);
      return;
    }
    btn.textContent = await copyText(text) ? '✓ 已复制' : '✗ 复制失败';
    setTimeout(() => { btn.textContent = label; }, 1200);
  });
  return btn;
}

/** FR-3.4: content 数组 → 消息气泡（P0: 项数/单条文本/图片数量三重封顶，防 DOM 炸弹） */
const MAX_BUBBLE_ITEMS = 30;
const MAX_BUBBLE_IMAGES = 8;

function contentBubbles(arr) {
  const wrap = h('div', 'msg-bubbles');
  const items = arr.slice(0, MAX_BUBBLE_ITEMS);
  let images = 0;
  for (const item of items) {
    if (!item || typeof item !== 'object') continue;
    if (item.type === 'text') {
      const bubble = h('div', 'msg-bubble msg-text');
      bubble.textContent = capText(item.text);
      wrap.appendChild(bubble);
    } else if (item.type === 'image') {
      const bubble = h('div', 'msg-bubble msg-image');
      const src = item.source?.data && item.source?.media_type
        ? `data:${item.source.media_type};base64,${item.source.data}`
        : item.url || item.src;
      if (images < MAX_BUBBLE_IMAGES && src && typeof src === 'string' && src.length < 5_000_000) {
        images++;
        const img = h('img', 'msg-img');
        img.src = src;
        img.alt = 'image';
        bubble.textContent = '';
        bubble.appendChild(img);
      } else {
        bubble.textContent = '🖼 image（过大或数量超限，未加载）';
      }
      wrap.appendChild(bubble);
    }
  }
  if (arr.length > items.length) {
    wrap.appendChild(textEl('div', 'payload-note', `… 其余 ${arr.length - items.length} 项未展示，可在原始 JSON 兜底区查看`));
  }
  return wrap;
}

/** 单值渲染: 预算折叠（FR-3.1/3.2）+ 按需展开 */
function valueWithBudget(el, info) {
  const wrap = h('div', 'payload-value');
  if (!info.oversized) {
    wrap.appendChild(el);
    return wrap;
  }
  const head = h('div', 'payload-summary');
  head.appendChild(textEl('span', 'payload-size', `${fmtBytes(info.bytes)} · ${info.lines} 行`));
  head.appendChild(textEl('span', 'payload-first-line', info.firstLine));
  const btn = textEl('button', 'btn btn-ghost', '展开全文');
  btn.addEventListener('click', () => {
    wrap.appendChild(el); // 懒构建: 展开时才挂载大内容（NFR-2）
    btn.remove();
    head.remove();
  });
  wrap.append(head, btn);
  return wrap;
}

function readMdDefault(view) {
  // AC-10: file_path / Path 以 .md 结尾的 Read / read_file 结果默认按 Markdown
  const ti = view.raw?.tool_input || view.raw?.toolCall?.args || {};
  const p = ti.file_path || ti.Path || ti.AbsolutePath;
  return view.toolKey === 'read' && typeof p === 'string' && p.toLowerCase().endsWith('.md');
}

/**
 * 载荷区渲染（FR-3）。无 tool_response 时返回 null。
 * @param {object} view - pipeline.extractEventView 产出
 */
export function renderPayloadSection(view) {
  const resp = view.raw?.tool_response;
  if (resp === undefined || resp === null) return null;

  const section = h('div', 'payload-section');
  section.appendChild(textEl('div', 'sec-title', '响应载荷'));

  // FR-3.4 content 数组 —— P0: 与字符串/对象分支一样纳入预算，超限默认折叠
  if (isContentArray(resp)) {
    section.appendChild(valueWithBudget(contentBubbles(resp), budgetInfo(resp)));
    section.appendChild(textEl('div', 'payload-note', `content 数组 · ${resp.length} 项`));
    appendCopyRow(section, resp);
    return section;
  }

  // 字符串载荷
  if (typeof resp === 'string') {
    if (looksLikeMarkdown(resp) || readMdDefault(view)) {
      section.appendChild(markdownToggleBlock(resp, { defaultMarkdown: readMdDefault(view) }));
    } else {
      const info = budgetInfo(resp);
      section.appendChild(valueWithBudget(codeBlock(resp, 'bash', null), info));
    }
    appendCopyRow(section, resp);
    return section;
  }

  // 对象载荷: 白名单字段走 Markdown（FR-3.5），其余字段逐个预算渲染
  const info = budgetInfo(resp);
  const fieldsEl = h('div', 'payload-fields');
  for (const [k, v] of Object.entries(resp)) {
    if (v === undefined || v === null) continue;
    if (typeof v === 'string' && isMarkdownFieldValue(k, v)) {
      fieldsEl.appendChild(markdownToggleBlock(v));
      continue;
    }
    const fi = budgetInfo(v);
    const item = h('div', 'payload-field');
    item.appendChild(textEl('div', 'payload-field-name', k));
    if (typeof v === 'object') {
      item.appendChild(valueWithBudget(renderJsonTree(v), fi));
    } else {
      item.appendChild(valueWithBudget(codeBlock(String(v), 'bash', null), fi));
    }
    fieldsEl.appendChild(item);
  }
  section.appendChild(valueWithBudget(fieldsEl, info));
  appendCopyRow(section, resp);
  return section;
}

function appendCopyRow(section, value) {
  const row = h('div', 'copy-row');
  row.appendChild(copyButton('复制原始 JSON', () => JSON.stringify(value, null, 2)));
  row.appendChild(copyButton('复制等价 jq 命令', () => buildJqCommand(value)));
  section.appendChild(row);
}

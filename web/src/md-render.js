// Codebar FR-3.5 Markdown DOM 渲染（marked + DOMPurify 净化）+「原文/Markdown」切换。
// 检测逻辑在 markdown.js（可单测）；本模块只做安全渲染与交互。

import { marked } from 'marked';
import DOMPurify from 'dompurify';
import { h, textEl } from './ui.js';
import { highlightInto } from './highlight.js';
import { looksLikeMarkdown } from './markdown.js';

marked.setOptions({ breaks: true, gfm: true });

// P0: 超大文本同步执行 marked.parse + DOMPurify 会冻结主线程，超限只渲染预览
const MAX_MD_RENDER_CHARS = 262_144; // 256KB

/** Markdown → 净化 HTML（XSS 净化强制，FR-3.5；解析异常降级为原文 pre，P0） */
export function renderMarkdownHtml(text) {
  try {
    const rawHtml = marked.parse(text);
    return DOMPurify.sanitize(rawHtml, { USE_PROFILES: { html: true } });
  } catch (err) {
    console.error('[md] Markdown 解析失败，降级为原文:', err);
    const pre = document.createElement('pre');
    pre.textContent = String(text ?? '');
    return pre.outerHTML;
  }
}

/**
 * 带「原文/Markdown」切换的渲染块（D9）。
 * @param {string} text
 * @param {{defaultMarkdown?: boolean}} opts
 */
export function markdownToggleBlock(text, { defaultMarkdown } = {}) {
  const str = typeof text === 'string' ? text : String(text ?? '');
  const overLimit = str.length > MAX_MD_RENDER_CHARS;
  const useMd = !overLimit && (defaultMarkdown ?? looksLikeMarkdown(str));
  const wrap = h('div', 'md-block');

  const toggle = h('div', 'toggle-seg');
  const btnMd = textEl('button', 'seg-btn', 'Markdown');
  const btnRaw = textEl('button', 'seg-btn', '原文');
  toggle.append(btnMd, btnRaw);

  const body = h('div', 'md-body');
  const rawBody = h('pre', 'code-block code-pre md-raw');
  const rawCode = h('code');
  rawBody.appendChild(rawCode);

  const show = (md) => {
    btnMd.classList.toggle('seg-active', md);
    btnRaw.classList.toggle('seg-active', !md);
    if (md) {
      if (overLimit) {
        body.innerHTML = `<div class="payload-note">⚠ 内容过大（${str.length} 字符），仅渲染前 ${MAX_MD_RENDER_CHARS} 字符</div>` +
          renderMarkdownHtml(str.slice(0, MAX_MD_RENDER_CHARS));
      } else {
        body.innerHTML = renderMarkdownHtml(str);
      }
      // 围栏代码块走 Shiki 高亮（FR-3.5）
      body.querySelectorAll('pre code').forEach((codeEl) => {
        const cls = String(codeEl.className || '');
        const m = cls.match(/language-([\w-]+)/);
        highlightInto(codeEl, codeEl.textContent, m ? m[1] : 'bash');
      });
      body.hidden = false;
      rawBody.hidden = true;
    } else if (overLimit) {
      // 超限原文不做 Shiki 高亮（highlight.js 内部同样有封顶，这里直接置文本）
      rawCode.textContent = str;
      rawBody.hidden = false;
      body.hidden = true;
    } else {
      highlightInto(rawCode, str, 'markdown');
      rawBody.hidden = false;
      body.hidden = true;
    }
  };
  btnMd.addEventListener('click', () => show(true));
  btnRaw.addEventListener('click', () => show(false));

  wrap.append(toggle, body, rawBody);
  show(useMd);
  return wrap;
}

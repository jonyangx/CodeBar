// Codebar FR-3.5 Markdown DOM 渲染（marked + DOMPurify 净化）+「原文/Markdown」切换。
// 检测逻辑在 markdown.js（可单测）；本模块只做安全渲染与交互。

import { marked } from 'marked';
import DOMPurify from 'dompurify';
import { h, textEl } from './ui.js';
import { highlightInto } from './highlight.js';
import { looksLikeMarkdown } from './markdown.js';

marked.setOptions({ breaks: true, gfm: true });

/** Markdown → 净化 HTML（XSS 净化强制，FR-3.5） */
export function renderMarkdownHtml(text) {
  const rawHtml = marked.parse(text);
  return DOMPurify.sanitize(rawHtml, { USE_PROFILES: { html: true } });
}

/**
 * 带「原文/Markdown」切换的渲染块（D9）。
 * @param {string} text
 * @param {{defaultMarkdown?: boolean}} opts
 */
export function markdownToggleBlock(text, { defaultMarkdown } = {}) {
  const useMd = defaultMarkdown ?? looksLikeMarkdown(text);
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
      body.innerHTML = renderMarkdownHtml(text);
      // 围栏代码块走 Shiki 高亮（FR-3.5）
      body.querySelectorAll('pre code').forEach((codeEl) => {
        const cls = String(codeEl.className || '');
        const m = cls.match(/language-([\w-]+)/);
        highlightInto(codeEl, codeEl.textContent, m ? m[1] : 'bash');
      });
      body.hidden = false;
      rawBody.hidden = true;
    } else {
      highlightInto(rawCode, text, 'markdown');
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

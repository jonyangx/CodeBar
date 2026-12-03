// Codebar Shiki 封装（A2: fine-grained bundle 控制体积）。
// 异步初始化；失败时静默降级为纯文本代码块（Phase 3 边界处理）。

import { createHighlighterCore } from 'shiki/core';
import { createJavaScriptRegexEngine } from 'shiki/engine/javascript';

let highlighterPromise = null;

function ensureHighlighter() {
  if (!highlighterPromise) {
    highlighterPromise = createHighlighterCore({
      themes: [import('shiki/themes/github-dark.mjs')],
      langs: [
        import('shiki/langs/bash.mjs'),
        import('shiki/langs/json.mjs'),
        import('shiki/langs/diff.mjs'),
        import('shiki/langs/markdown.mjs'),
      ],
      engine: createJavaScriptRegexEngine({ tolerant: true }),
    }).catch((err) => {
      highlighterPromise = null;
      throw err;
    });
  }
  return highlighterPromise;
}

const LANG_ALIASES = {
  sh: 'bash', shell: 'bash', zsh: 'bash', console: 'bash',
  md: 'markdown', js: 'json', javascript: 'json',
};

function mapLang(lang) {
  const l = String(lang || '').toLowerCase();
  return LANG_ALIASES[l] || l;
}

const SUPPORTED = new Set(['bash', 'json', 'diff', 'markdown']);

// P0: Shiki codeToHtml 是同步 CPU 密集操作，超大文本直接跳过高亮保持纯文本，
// 防止"展开全文"巨型载荷时主线程冻结数秒。
const MAX_HIGHLIGHT_CHARS = 512_000;

/**
 * 填充代码块: 先以纯文本立即可读，Shiki 就绪后替换为高亮 HTML。
 */
export function highlightInto(codeEl, code, lang) {
  codeEl.textContent = code;
  const mapped = mapLang(lang);
  if (!SUPPORTED.has(mapped)) return;
  if (code.length > MAX_HIGHLIGHT_CHARS) return; // 超大文本: 保持纯文本降级
  ensureHighlighter()
    .then((hl) => {
      try {
        codeEl.innerHTML = hl.codeToHtml(code, { lang: mapped, theme: 'github-dark' });
        codeEl.classList.add('hl-ready');
      } catch {
        /* 保持纯文本 */
      }
    })
    .catch(() => {
      /* Shiki 初始化失败: 保持纯文本降级 */
    });
}

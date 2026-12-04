// Codebar 通用工具（自 static/index.html 移植）。

export function escapeHtml(str) {
  if (str === null || str === undefined) return '';
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

export function formatTime(ms) {
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return '--:--:--.---';
  const pad = (n, l = 2) => String(n).padStart(l, '0');
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`;
}

/**
 * 超长文本截断（DOM 炸弹防护，P0）:
 * 单个 DOM 节点文本封顶，防止畸形巨型载荷把渲染/布局拖死。
 */
export function capText(str, max = 20000) {
  const s = String(str ?? '');
  return s.length > max ? `${s.slice(0, max)}\n…[已截断，共 ${s.length} 字符]` : s;
}

export function formatDuration(secs) {
  secs = Math.max(0, Math.floor(secs));
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  if (m === 0) return `${s}s`;
  return `${m}m ${String(s).padStart(2, '0')}s`;
}

export function truncateId(s, n = 10) {
  const str = String(s || '');
  return str.length > n ? `${str.slice(0, n)}…` : str;
}

export function fmtBytes(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(2)} MB`;
}

export async function copyText(text) {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch { /* Try the selection-based fallback when clipboard access is denied. */ }

  const focused = document.activeElement;
  // The page behind a modal dialog is inert, so select text inside the dialog.
  const parent = focused?.closest('dialog[open]') || document.body;
  const textarea = document.createElement('textarea');
  textarea.value = text;
  textarea.readOnly = true;
  textarea.style.position = 'fixed';
  textarea.style.opacity = '0';
  parent.appendChild(textarea);
  try {
    textarea.select();
    return document.execCommand('copy') === true;
  } catch {
    return false;
  } finally {
    textarea.remove();
    focused?.focus({ preventScroll: true });
  }
}

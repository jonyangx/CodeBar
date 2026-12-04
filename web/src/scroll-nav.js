// Codebar 时间线悬浮导航条: 置顶/回底、用户提问锚点跳转、拖拽快速定位。
// 挂载在 .main（position:relative）内，常规与全屏模式下同样可用。

const ICON_TOP = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19V5"/><path d="m5 12 7-7 7 7"/></svg>';
const ICON_BOTTOM = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14"/><path d="m19 12-7 7-7-7"/></svg>';
const ICON_PREV = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m17 11-5-5-5 5"/><path d="m17 18-5-5-5 5"/></svg>';
const ICON_NEXT = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m7 13 5 5 5-5"/><path d="m7 6 5 5 5-5"/></svg>';

const MIN_THUMB = 24; // 拖块最小高度，保证可抓取

export function createScrollNav({ scrollEl, anchorSelector = '[data-anchor="prompt"]' }) {
  const root = document.createElement('div');
  root.className = 'scroll-nav';
  root.hidden = true;
  root.innerHTML = `
    <button class="sn-btn" data-act="top" title="回到顶部 (Home)">${ICON_TOP}</button>
    <button class="sn-btn" data-act="prev" title="上一条用户提问">${ICON_PREV}</button>
    <div class="sn-track" title="拖动快速定位">
      <div class="sn-thumb"></div>
    </div>
    <button class="sn-btn" data-act="next" title="下一条用户提问">${ICON_NEXT}</button>
    <button class="sn-btn" data-act="bottom" title="回到底部 (End)">${ICON_BOTTOM}</button>
  `;
  scrollEl.parentElement.appendChild(root);

  const $thumb = root.querySelector('.sn-thumb');
  const $track = root.querySelector('.sn-track');

  let dragging = false;

  const maxScroll = () => scrollEl.scrollHeight - scrollEl.clientHeight;
  const scrollable = () => scrollEl.scrollHeight > scrollEl.clientHeight + 4;

  /** 同步拖块位置/高度与整体显隐（内容不足一屏时隐藏整条） */
  function refresh() {
    if (root.hidden) return;
    root.classList.toggle('no-scroll', !scrollable());
    const max = maxScroll();
    const ratio = max > 0 ? Math.min(1, Math.max(0, scrollEl.scrollTop / max)) : 0;
    const trackH = $track.clientHeight;
    const contentH = scrollEl.scrollHeight || 1;
    const thumbH = Math.max(MIN_THUMB, Math.round(trackH * Math.min(1, scrollEl.clientHeight / contentH)));
    $thumb.style.height = `${thumbH}px`;
    $thumb.style.top = `${Math.round(ratio * Math.max(0, trackH - thumbH))}px`;
  }

  function setVisible(v) {
    root.hidden = !v;
    if (v) refresh();
  }

  function jumpTo(y, smooth = true) {
    const reducedMotion = import.meta.env.MODE === 'android' && matchMedia('(prefers-reduced-motion: reduce)').matches;
    scrollEl.scrollTo({ top: Math.max(0, y), behavior: smooth && !reducedMotion ? 'smooth' : 'auto' });
  }

  // 行的 offsetTop 相对定位祖先 .main，需扣除滚动容器自身偏移换算为容器内坐标
  const rowTopInScroll = (row) => row.offsetTop - scrollEl.offsetTop;

  /** 在锚点行（默认用户提问气泡）之间跳转: dir -1 向上 / 1 向下 */
  function jumpAnchor(dir) {
    const rows = Array.from(scrollEl.querySelectorAll(anchorSelector));
    if (!rows.length) return;
    const top = scrollEl.scrollTop;
    // 当前锚点 = 视口上缘之上（含）的最后一条
    let idx = -1;
    for (let i = 0; i < rows.length; i++) {
      if (rowTopInScroll(rows[i]) <= top + 4) idx = i;
      else break;
    }
    const target = dir > 0
      ? rows[Math.min(rows.length - 1, idx + 1)]
      : rows[idx <= 0 ? 0 : idx - 1];
    jumpTo(rowTopInScroll(target) - 12);
  }

  root.querySelectorAll('.sn-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      const act = btn.getAttribute('data-act');
      if (act === 'top') jumpTo(0);
      else if (act === 'bottom') { scrollEl.scrollTop = scrollEl.scrollHeight; refresh(); }
      else if (act === 'prev') jumpAnchor(-1);
      else if (act === 'next') jumpAnchor(1);
    });
  });

  // ---- 轨道点击/拖拽定位 ----
  function posToScroll(clientY) {
    const rect = $track.getBoundingClientRect();
    const thumbH = parseFloat($thumb.style.height) || MIN_THUMB;
    const t = Math.min(1, Math.max(0, (clientY - rect.top - thumbH / 2) / Math.max(1, rect.height - thumbH)));
    return t * maxScroll();
  }

  $track.addEventListener('pointerdown', (e) => {
    if (!scrollable()) return;
    dragging = true;
    scrollEl._navDragging = true; // 让位给追底滚动（见 main.js scrollTimelineToBottom）
    $track.setPointerCapture(e.pointerId);
    scrollEl.scrollTop = posToScroll(e.clientY);
    refresh();
    e.preventDefault();
  });
  $track.addEventListener('pointermove', (e) => {
    if (!dragging) return;
    scrollEl.scrollTop = posToScroll(e.clientY);
    refresh();
  });
  const endDrag = (e) => {
    if (!dragging) return;
    dragging = false;
    scrollEl._navDragging = false;
    try { $track.releasePointerCapture(e.pointerId); } catch { /* 已释放 */ }
  };
  $track.addEventListener('pointerup', endDrag);
  $track.addEventListener('pointercancel', endDrag);

  scrollEl.addEventListener('scroll', refresh, { passive: true });

  return { root, refresh, setVisible };
}

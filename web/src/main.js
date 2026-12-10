// Codebar 应用入口: 状态/SSE/侧栏/会话头（自 static/index.html 移植），
// 事件流替换为 FR-1 时间线 + FR-2 事件卡抽屉（BRD-002）。

import './style.css';
import { createTimeline } from './timeline.js';
import { createDrawer } from './card.js';
import { createScrollNav } from './scroll-nav.js';
import { extractEventView } from './pipeline.js';
import { escapeHtml, formatTime, formatDuration } from './util.js';
import { setupAndroidShell } from './android.js';

const isAndroid = import.meta.env.MODE === 'android';
if (isAndroid) import('./android.css');

const state = {
  sessions: new Map(),
  selectedId: null,
  dimAfterSecs: 300,
  expireAfterSecs: 480,
  waitTimeoutSecs: 300,
  // 与服务端 max_events_per_session 对齐（/api/sessions 下发，兜底 500）
  maxEventsPerSession: 500,
  clockOffsetMs: 0,
  jumpSessionId: null,
  sidebarCollapsed: localStorage.getItem('codebar.sidebarCollapsed') === '1',
};

const $sessionList = document.getElementById('session-list');
const $sessionCount = document.getElementById('session-count');
const $globalPendingBadge = document.getElementById('global-pending-badge');
const $sessionHeader = document.getElementById('session-header');
const $emptyState = document.getElementById('empty-state');
const $pendingBanner = document.getElementById('pending-banner');
const $pendingBannerText = document.getElementById('pending-banner-text');
const $pendingJumpBtn = document.getElementById('pending-jump-btn');
const $connDot = document.getElementById('conn-dot');
const $connText = document.getElementById('conn-text');
const $peekDot = document.getElementById('peek-dot');
const $peekStatus = document.getElementById('peek-status');
const $rulePill = document.getElementById('rule-pill');
const $curlHint = document.getElementById('curl-hint');
const $workspace = document.getElementById('workspace');
const $railPending = document.getElementById('rail-pending');
const $railDots = document.getElementById('rail-dots');
const $btnClearSessions = document.getElementById('btn-clear-sessions');
const $drawerOverlay = document.getElementById('drawer-overlay');
const $drawer = document.getElementById('drawer');

const FS_MAX_ICON = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M8 3H5a2 2 0 0 0-2 2v3"/><path d="M21 8V5a2 2 0 0 0-2-2h-3"/><path d="M3 16v3a2 2 0 0 0 2 2h3"/><path d="M16 21h3a2 2 0 0 0 2-2v-3"/></svg>';
const FS_MIN_ICON = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M8 3v3a2 2 0 0 1-2 2H3"/><path d="M21 8h-3a2 2 0 0 1-2-2V3"/><path d="M3 16h3a2 2 0 0 1 2 2v3"/><path d="M16 21v-3a2 2 0 0 1 2-2h3"/></svg>';

/* ---- P0 全局异常网: 任何漏网脚本异常/未处理 Promise 拒绝不再静默 ---- */
let pageErrorMarked = false;
// 连接状态单一出口：顶栏 pill 与折叠细条同步更新。
function setConnState(dotClass, text) {
  $connDot.className = dotClass;
  $connText.textContent = text;
  $peekDot.className = dotClass;
  $peekStatus.textContent = text;
}
function markPageError(reason) {
  console.error('[page] 未捕获异常:', reason);
  if (pageErrorMarked) return;
  pageErrorMarked = true;
  setConnState('dot err', '页面发生脚本异常，部分渲染可能受影响');
}
window.addEventListener('error', (e) => markPageError(e.error || e.message));
window.addEventListener('unhandledrejection', (e) => markPageError(e.reason));

function serverNow() {
  return Date.now() + state.clockOffsetMs;
}

const android = isAndroid ? setupAndroidShell() : null;
const $timeline = document.getElementById('timeline');
const timeline = createTimeline({
  container: $timeline,
  filterBar: document.getElementById('filter-bar'),
  serverNow,
  onSelectEvent: (view) => drawer.open(view),
  // 过滤器/增量更新改变内容高度后，同步导航条拖块位置
  onRender: () => scrollNav.refresh(),
});
const drawer = createDrawer({ overlayEl: $drawerOverlay, drawerEl: $drawer, dialog: android?.eventDialog });
const scrollNav = createScrollNav({ scrollEl: $timeline });
if (isAndroid) new ResizeObserver(scrollNav.refresh).observe($timeline);

$curlHint.textContent = `curl -X POST ${location.origin}/hook \\
  -H "Content-Type: application/json" \\
  -d '{"session_id":"demo-1","hook_event_name":"SessionStart","cwd":"/workspace/demo"}'`;

$pendingJumpBtn.addEventListener('click', () => {
  if (state.jumpSessionId && state.sessions.has(state.jumpSessionId)) {
    selectSession(state.jumpSessionId);
  }
});

/* ---- 侧栏折叠 / 全屏（移植） ---- */
const $sidebarToggle = document.getElementById('sidebar-toggle');
const $sidebarCollapse = document.getElementById('sidebar-collapse');
const $railExpand = document.getElementById('rail-expand');
const $fullscreenBtn = document.getElementById('fullscreen-btn');

function applySidebarState() {
  $workspace.classList.toggle('collapsed', state.sidebarCollapsed);
  $sidebarToggle.textContent = state.sidebarCollapsed ? '»' : '«';
  $sidebarToggle.title = state.sidebarCollapsed ? '展开侧栏 (S)' : '折叠侧栏 (S)';
  localStorage.setItem('codebar.sidebarCollapsed', state.sidebarCollapsed ? '1' : '0');
}

function toggleSidebar() {
  state.sidebarCollapsed = !state.sidebarCollapsed;
  applySidebarState();
}

function isFullscreen() {
  return Boolean(document.fullscreenElement || document.webkitFullscreenElement);
}

function toggleFullscreen() {
  if (isFullscreen()) {
    const exit = document.exitFullscreen || document.webkitExitFullscreen;
    if (exit) exit.call(document);
  } else {
    const req = document.documentElement.requestFullscreen || document.documentElement.webkitRequestFullscreen;
    if (req) {
      const p = req.call(document.documentElement);
      if (p && typeof p.catch === 'function') p.catch(() => {});
    }
  }
}

function updateFullscreenBtn() {
  const on = isFullscreen();
  $fullscreenBtn.innerHTML = on ? FS_MIN_ICON : FS_MAX_ICON;
  $fullscreenBtn.title = on ? '退出全屏 (F)' : '进入全屏 (F)';
}

if (!isAndroid) {
  $sidebarToggle.addEventListener('click', toggleSidebar);
  $sidebarCollapse.addEventListener('click', toggleSidebar);
  $railExpand.addEventListener('click', toggleSidebar);
  $fullscreenBtn.addEventListener('click', toggleFullscreen);
  document.addEventListener('fullscreenchange', updateFullscreenBtn);
  document.addEventListener('webkitfullscreenchange', updateFullscreenBtn);
  applySidebarState();
  updateFullscreenBtn();
}

document.addEventListener('keydown', (e) => {
  const t = e.target;
  if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable)) return;
  if (e.metaKey || e.ctrlKey || e.altKey) return;
  if (isAndroid && t?.closest?.('dialog[open]')) return;
  const k = e.key.toLowerCase();
  if (!isAndroid && k === 's') toggleSidebar();
  else if (!isAndroid && k === 'f') toggleFullscreen();
  else if (k === 'home') scrollTimelineToEdge('top');
  else if (k === 'end') scrollTimelineToEdge('bottom');
});

function scrollTimelineToEdge(edge) {
  if ($timeline.style.display === 'none') return;
  const reducedMotion = isAndroid && matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (edge === 'top') $timeline.scrollTo({ top: 0, behavior: reducedMotion ? 'auto' : 'smooth' });
  else scrollTimelineToBottom();
}

/* ---- 会话工具（移植） ---- */
function detectAgentType(s) {
  if (s && (s.agent_type === 'claude' || s.agent_type === 'pi' || s.agent_type === 'agy')) return s.agent_type;
  const c = String((s && s.client) || '').toLowerCase();
  if (c === 'agy' || c.startsWith('agy-') || c.startsWith('agy_') || c.includes('antigravity')) return 'agy';
  if (c === 'pi' || c.startsWith('pi-') || c.includes('pi-agent') || c.includes('pi_agent')) return 'pi';
  if (c.includes('claude')) return 'claude';
  return 'unknown';
}

function renderAgentBadge(s) {
  const kind = detectAgentType(s);
  if (kind === 'claude') return `<span class="badge badge-claude">Claude</span>`;
  if (kind === 'pi') return `<span class="badge badge-pi">Pi Agent</span>`;
  if (kind === 'agy') return `<span class="badge badge-agy">AGY</span>`;
  return `<span class="badge badge-client">${escapeHtml((s && s.client) || 'cli')}</span>`;
}

function countPending(session) {
  if (!session || !session.events) return 0;
  return session.events.filter((e) => e.interaction && e.interaction.status === 'pending').length;
}

function isSessionDimmed(session) {
  if (!session) return false;
  if (countPending(session) > 0) return false;
  const idleSecs = (serverNow() - session.last_event_at) / 1000;
  return idleSecs >= state.dimAfterSecs;
}

function sortedSessions() {
  return Array.from(state.sessions.values()).sort((a, b) => b.last_event_at - a.last_event_at);
}

// SSE 突发（叙事+Pre+Post 同帧到达）时合并侧栏重绘：每帧最多渲染一次
let sidebarRenderQueued = false;
function scheduleSidebarRender() {
  if (sidebarRenderQueued) return;
  sidebarRenderQueued = true;
  requestAnimationFrame(() => {
    sidebarRenderQueued = false;
    renderSidebar();
  });
}

/* ---- 数据流（移植） ---- */
async function fetchInitialSnapshot() {
  try {
    const res = await fetch('/api/sessions');
    if (!res.ok) return;
    const data = await res.json();
    state.dimAfterSecs = data.dim_after_secs ?? 300;
    state.expireAfterSecs = data.expire_after_secs ?? 480;
    state.waitTimeoutSecs = data.wait_timeout_secs ?? 300;
    state.maxEventsPerSession = data.max_events_per_session ?? 500;
    if (data.server_time) state.clockOffsetMs = data.server_time - Date.now();
    $rulePill.textContent = `静默变灰 ${formatDuration(state.dimAfterSecs)} · 自动移除 ${formatDuration(state.expireAfterSecs)} · 等待超时 ${formatDuration(state.waitTimeoutSecs)}`;

    state.sessions.clear();
    for (const s of data.sessions || []) state.sessions.set(s.session_id, s);

    if (state.selectedId && !state.sessions.has(state.selectedId)) state.selectedId = null;
    if (!state.selectedId && state.sessions.size > 0) state.selectedId = sortedSessions()[0].session_id;

    renderAll();
  } catch (err) {
    console.error('Failed to fetch sessions:', err);
  }
}

function connectSSE() {
  let hasConnectedOnce = false;
  const es = new EventSource('/api/events');
  es.onopen = () => {
    setConnState('dot ok', '实时已连接');
    if (hasConnectedOnce) fetchInitialSnapshot();
    hasConnectedOnce = true;
  };
  es.addEventListener('shutdown', () => {
    setConnState('dot warn', '服务重启/关闭中，等待重连…');
  });
  es.onerror = () => {
    setConnState('dot err', '连接断开，重连中…');
  };
  es.onmessage = (evt) => {
    try {
      handleRealtimeMessage(JSON.parse(evt.data));
    } catch (e) {
      console.error('Bad SSE payload:', e);
    }
  };
}

function handleRealtimeMessage(msg) {
  switch (msg.type) {
    case 'session_updated': {
      // P0: 畸形消息（缺 session）直接丢弃，防 phantom 会话
      if (!msg.session || msg.session.session_id == null) return;
      const s = msg.session;
      state.sessions.set(s.session_id, s);
      if (!state.selectedId) state.selectedId = s.session_id;
      scheduleSidebarRender();
      if (state.selectedId === s.session_id) renderActiveSession(false);
      updatePendingBanner();
      break;
    }
    case 'event_added': {
      const s = state.sessions.get(msg.session_id);
      if (!s) { fetchInitialSnapshot(); return; }
      // P0: 缺 event 的畸形消息丢弃（下游 extractEventView 会炸）
      if (!msg.event || typeof msg.event !== 'object') return;
      s.events.push(msg.event);
      // 与服务端 FIFO 对齐：客户端 events 数组同样封顶，防长时间会话内存无界增长
      if (state.maxEventsPerSession > 0 && s.events.length > state.maxEventsPerSession) {
        s.events.splice(0, s.events.length - state.maxEventsPerSession);
        // 触头裁剪影响全量视图：当前会话做一次整帧重绘对齐 DOM
        if (state.selectedId === msg.session_id) {
          renderActiveSession(false);
        }
      }
      s.status = msg.session_status;
      s.last_event_at = msg.last_event_at;
      s.current_tool = msg.current_tool;
      s.is_dimmed = false;

      scheduleSidebarRender();
      if (state.selectedId === msg.session_id) {
        renderSessionHeader(s);
        timeline.appendEvent(msg.event);
        scrollTimelineToBottom();
        scrollNav.refresh();
      }
      updatePendingBanner();
      break;
    }
    case 'interaction_updated': {
      const s = state.sessions.get(msg.session_id);
      if (!s) return;
      if (!msg.interaction || typeof msg.interaction !== 'object') return;
      s.status = msg.session_status;
      s.last_event_at = msg.last_event_at;
      const ev = s.events.find((e) => e.id === msg.event_id);
      if (ev) ev.interaction = msg.interaction;
      scheduleSidebarRender();
      if (state.selectedId === msg.session_id) {
        renderSessionHeader(s);
        if (ev) timeline.replaceEvent(ev);
      }
      updatePendingBanner();
      break;
    }
    case 'session_removed': {
      state.sessions.delete(msg.session_id);
      if (state.selectedId === msg.session_id) {
        const list = sortedSessions();
        state.selectedId = list.length > 0 ? list[0].session_id : null;
      }
      renderAll();
      break;
    }
  }
}

function selectSession(sessionId) {
  state.selectedId = sessionId;
  drawer.close();
  if (android?.sessionsDialog.open) android.sessionsDialog.close();
  renderSidebar();
  renderActiveSession(true);
  updatePendingBanner();
}

async function clearAllSessions() {
  try {
    await fetch('/api/sessions', { method: 'DELETE' });
    // UI 更新由服务端逐会话广播的 session_removed 驱动
  } catch (e) {
    console.error(e);
  }
}

/* ---- 一键清空所有会话：确认弹窗 ----
 * 不用 window.confirm：Android WebView 未设置 WebChromeClient，原生弹窗会被静默吞掉。 */
let clearConfirmResolve = null;
function setupClearConfirmDialog() {
  const dialog = document.createElement('dialog');
  dialog.className = 'clear-confirm-dialog';
  dialog.innerHTML = `
    <div class="cc-title">清空所有会话？</div>
    <div class="cc-text">将移除全部 <b class="cc-count">0</b> 个会话及其待确认事件，此操作不可撤销。</div>
    <div class="cc-actions">
      <button type="button" class="btn btn-ghost" data-cc="cancel">取消</button>
      <button type="button" class="btn btn-danger" data-cc="confirm">清空</button>
    </div>`;
  document.body.appendChild(dialog);
  dialog.querySelector('[data-cc="cancel"]').addEventListener('click', () => dialog.close());
  dialog.querySelector('[data-cc="confirm"]').addEventListener('click', () => {
    if (clearConfirmResolve) { clearConfirmResolve(true); clearConfirmResolve = null; }
    dialog.close();
  });
  dialog.addEventListener('close', () => {
    if (clearConfirmResolve) { clearConfirmResolve(false); clearConfirmResolve = null; }
  });
  return dialog;
}
const clearConfirmDialog = setupClearConfirmDialog();

async function onClearSessionsClick() {
  const count = state.sessions.size;
  if (count === 0 || clearConfirmDialog.open) return;
  clearConfirmDialog.querySelector('.cc-count').textContent = String(count);
  clearConfirmDialog.showModal();
  const ok = await new Promise((resolve) => { clearConfirmResolve = resolve; });
  if (ok) await clearAllSessions();
}

$btnClearSessions.addEventListener('click', onClearSessionsClick);

function renderAll() {
  renderSidebar();
  renderActiveSession(true);
  updatePendingBanner();
}

function updatePendingBanner() {
  let totalPending = 0;
  let otherPendingSession = null;

  for (const s of state.sessions.values()) {
    const p = countPending(s);
    totalPending += p;
    if (p > 0 && s.session_id !== state.selectedId && !otherPendingSession) otherPendingSession = s;
  }

  if (totalPending > 0) {
    $globalPendingBadge.style.display = 'inline-flex';
    $globalPendingBadge.textContent = `${totalPending} 待确认`;
    $railPending.style.display = 'grid';
    $railPending.textContent = String(totalPending);
  } else {
    $globalPendingBadge.style.display = 'none';
    $railPending.style.display = 'none';
  }

  if (otherPendingSession) {
    state.jumpSessionId = otherPendingSession.session_id;
    $pendingBannerText.textContent = `会话「${otherPendingSession.project_name}」有待用户确认事件，HTTP 请求正在等待响应`;
    $pendingBanner.classList.add('show');
  } else {
    state.jumpSessionId = null;
    $pendingBanner.classList.remove('show');
  }
}

function renderSidebar() {
  const list = sortedSessions();
  $sessionCount.textContent = String(list.length);
  // 无会话时隐藏一键清空入口
  $btnClearSessions.style.display = list.length > 0 ? '' : 'none';

  $railDots.innerHTML = list.map((s) => {
    const kind = detectAgentType(s);
    const pending = countPending(s);
    const dim = isSessionDimmed(s);
    const cls = [
      'rail-dot',
      kind === 'pi' ? 'pi' : kind === 'claude' ? 'claude' : kind === 'agy' ? 'agy' : 'unknown',
      s.session_id === state.selectedId ? 'active' : '',
      pending > 0 ? 'pending' : (dim ? 'dim' : ''),
    ].filter(Boolean).join(' ');
    const hint = pending > 0 ? ` · ${pending} 待确认` : '';
    return `<div class="${cls}" data-rail-session="${escapeHtml(s.session_id)}" title="${escapeHtml(s.project_name)}${hint}"></div>`;
  }).join('');
  $railDots.querySelectorAll('[data-rail-session]').forEach((el) => {
    el.addEventListener('click', () => selectSession(el.getAttribute('data-rail-session')));
  });

  if (list.length === 0) {
    $sessionList.innerHTML = `<div style="padding:24px 12px;text-align:center;color:var(--text-dim);font-size:12.5px;">暂无活跃会话</div>`;
    return;
  }

  $sessionList.innerHTML = list.map((s) => {
    const pending = countPending(s);
    const dimmed = isSessionDimmed(s);
    const active = s.session_id === state.selectedId;
    const kind = detectAgentType(s);
    const agentCls = kind === 'claude' ? 'agent-claude' : kind === 'pi' ? 'agent-pi' : kind === 'agy' ? 'agent-agy' : '';
    const dotClass = pending > 0 ? 'warn' : dimmed ? 'dim' : (s.status === 'ended' ? 'dim' : 'ok');
    const idleSecs = Math.max(0, (serverNow() - s.last_event_at) / 1000);
    const remainDelete = Math.max(0, state.expireAfterSecs - idleSecs);
    const timerLabel = dimmed
      ? `已静默 ${formatDuration(idleSecs)} · ${formatDuration(remainDelete)} 后移除`
      : `${formatDuration(idleSecs)} 前`;

    const itemTag = isAndroid ? 'button' : 'div';
    const attributes = isAndroid ? `type="button" aria-current="${active}"` : '';
    return `
      <${itemTag} class="session-item ${agentCls} ${active ? 'active' : ''} ${pending > 0 ? 'has-pending' : ''} ${dimmed ? 'dimmed' : ''}"
           ${attributes} data-session-item="${escapeHtml(s.session_id)}">
        <span class="session-item-top">
          <span class="session-name">
            <span class="dot ${dotClass}"></span>
            <span title="${escapeHtml(s.project_name)}">${escapeHtml(s.project_name)}</span>
          </span>
          ${pending > 0
            ? `<span class="badge badge-pending">待确认 ${pending}</span>`
            : dimmed
              ? `<span class="badge badge-dim">静默</span>`
              : `<span class="badge badge-count">${s.events.length}</span>`
          }
        </span>
        <span class="session-meta">
          <span class="session-id-short" title="${escapeHtml(s.session_id)}">${escapeHtml(s.session_id)}</span>
          ${renderAgentBadge(s)}
        </span>
        <span class="session-meta" style="margin-top:4px;">
          <span data-timer-session="${escapeHtml(s.session_id)}">${timerLabel}</span>
          <span>${escapeHtml(statusLabel(s, dimmed))}</span>
        </span>
      </${itemTag}>
    `;
  }).join('');

  $sessionList.querySelectorAll('[data-session-item]').forEach((el) => {
    el.addEventListener('click', () => selectSession(el.getAttribute('data-session-item')));
  });
}

function statusLabel(s, dimmed) {
  if (countPending(s) > 0) return '等待确认';
  if (dimmed) return '已变灰';
  switch (s.status) {
    case 'working': return s.current_tool ? `运行 ${s.current_tool}` : '处理中';
    case 'active': return '活跃';
    case 'idle': return '空闲';
    case 'ended': return '已结束';
    case 'stale': return '已静默';
    default: return s.status || '';
  }
}

function renderActiveSession(scrollBottom) {
  const s = state.selectedId ? state.sessions.get(state.selectedId) : null;
  if (!s) {
    $sessionHeader.style.display = 'none';
    document.getElementById('filter-bar').style.display = 'none';
    document.getElementById('timeline').style.display = 'none';
    $emptyState.style.display = 'flex';
    scrollNav.setVisible(false);
    return;
  }

  $emptyState.style.display = 'none';
  $sessionHeader.style.display = 'flex';
  document.getElementById('filter-bar').style.display = 'flex';
  document.getElementById('timeline').style.display = 'flex';
  scrollNav.setVisible(true);

  renderSessionHeader(s);

  const dimmed = isSessionDimmed(s);
  document.getElementById('timeline').classList.toggle('dimmed', dimmed);
  timeline.setEvents(s.events);
  if (scrollBottom) scrollTimelineToBottom();
}

function renderSessionHeader(s) {
  const dimmed = isSessionDimmed(s);
  const pending = countPending(s);
  const dotClass = pending > 0 ? 'warn' : dimmed ? 'dim' : 'ok';
  $sessionHeader.classList.toggle('dimmed', dimmed);
  $sessionHeader.innerHTML = `
    <div class="sh-left">
      <div class="sh-title">
        <span class="dot ${dotClass}"></span>
        <span>${escapeHtml(s.project_name)}</span>
        ${renderAgentBadge(s)}
        ${pending > 0 ? `<span class="badge badge-pending">等待用户确认 (${pending})</span>` : ''}
        ${dimmed ? `<span class="badge badge-dim">超过 ${formatDuration(state.dimAfterSecs)} 无事件 · 已变灰</span>` : ''}
      </div>
      <div class="sh-sub">
        <span>session: ${escapeHtml(s.session_id)}</span>
        ${s.cwd ? `<span>cwd: ${escapeHtml(s.cwd)}</span>` : ''}
        <span>事件数: ${s.events.length}</span>
      </div>
    </div>
  `;
}

// 追底滚动: 逐帧把时间线钉在底部，直到内容高度稳定且已贴底。
// 新事件落地后内容仍可能被异步撑高（Shiki 高亮替换纯文本、Post→Pre 并行
// 重建行、折叠组重建），单次 rAF 滚动会停在半空 —— 这里持续追底，
// 保证"有消息必到页脚"（即使消息被折叠进既有组/行）。
let settleRaf = 0;
let settleLastHeight = -1;
function scrollTimelineToBottom() {
  const el = $timeline;
  if (settleRaf) cancelAnimationFrame(settleRaf);
  settleLastHeight = -1;
  const tick = () => {
    settleRaf = 0;
    if (el._navDragging) return; // 导航条拖拽定位期间不抢滚动
    if (isAndroid && el.querySelector('.confirm-card.pending input:focus')) return;
    el.scrollTop = el.scrollHeight;
    const h = el.scrollHeight;
    if (h === settleLastHeight && el.scrollTop + el.clientHeight >= h - 2) return;
    settleLastHeight = h;
    settleRaf = requestAnimationFrame(tick);
  };
  settleRaf = requestAnimationFrame(tick);
}

// 平滑秒级 tick（移植: 变灰过渡、卡片倒计时，不触碰交互表单）
setInterval(() => {
  const now = serverNow();
  for (const s of state.sessions.values()) {
    const dimmed = isSessionDimmed(s);
    const idleSecs = Math.max(0, (now - s.last_event_at) / 1000);
    const remainDelete = Math.max(0, state.expireAfterSecs - idleSecs);

    const itemEl = $sessionList.querySelector(`[data-session-item="${CSS.escape(s.session_id)}"]`);
    if (itemEl) itemEl.classList.toggle('dimmed', dimmed);
    const timerEl = $sessionList.querySelector(`[data-timer-session="${CSS.escape(s.session_id)}"]`);
    if (timerEl) {
      timerEl.textContent = dimmed
        ? `已静默 ${formatDuration(idleSecs)} · ${formatDuration(remainDelete)} 后移除`
        : `${formatDuration(idleSecs)} 前`;
    }

    if (state.selectedId === s.session_id) {
      $sessionHeader.classList.toggle('dimmed', dimmed);
      document.getElementById('timeline').classList.toggle('dimmed', dimmed);
    }
  }
  document.querySelectorAll('[data-timer-card]').forEach((el) => {
    const exp = Number(el.getAttribute('data-expires-at'));
    const remain = Math.max(0, Math.ceil((exp - now) / 1000));
    el.textContent = `等待确认 · 剩余 ${formatDuration(remain)}`;
  });
}, 1000);

fetchInitialSnapshot();
connectSSE();

function modalFor(content, className, label) {
  const dialog = document.createElement('dialog');
  dialog.className = `android-dialog ${className}`;
  dialog.setAttribute('aria-label', label);
  content.before(dialog);
  dialog.appendChild(content);
  dialog.addEventListener('click', (event) => {
    if (event.target !== dialog) return;
    const { left, top, right, bottom } = dialog.getBoundingClientRect();
    if (event.clientX < left || event.clientX > right || event.clientY < top || event.clientY > bottom) {
      dialog.close();
    }
  });
  return dialog;
}

export function setupAndroidShell() {
  const toggle = document.getElementById('sidebar-toggle');
  const sidebar = document.getElementById('sidebar');
  const close = document.getElementById('sidebar-collapse');
  const sessionsDialog = modalFor(sidebar, 'android-sessions', '会话');
  sessionsDialog.id = 'sessions-dialog';
  toggle.textContent = '会话';
  toggle.removeAttribute('title');
  toggle.setAttribute('aria-controls', sessionsDialog.id);
  toggle.setAttribute('aria-haspopup', 'dialog');
  toggle.setAttribute('aria-expanded', 'false');
  close.textContent = '关闭';
  close.removeAttribute('title');
  close.setAttribute('aria-label', '关闭会话列表');
  close.autofocus = true;
  toggle.addEventListener('click', () => {
    toggle.focus({ preventScroll: true });
    sessionsDialog.showModal();
    toggle.setAttribute('aria-expanded', 'true');
  });
  close.addEventListener('click', () => sessionsDialog.close());
  sessionsDialog.addEventListener('close', () => {
    toggle.setAttribute('aria-expanded', 'false');
  });

  const eventDialog = modalFor(document.getElementById('drawer'), 'android-event', '事件详情');
  eventDialog.id = 'event-dialog';

  const openNative = (method) => window.codebarAndroid?.[method]?.();
  for (const id of ['settings-btn', 'peek-settings']) {
    document.getElementById(id)?.addEventListener('click', () => openNative('openSettings'));
  }
  for (const id of ['home-btn', 'peek-home']) {
    document.getElementById(id)?.addEventListener('click', () => openNative('backToControls'));
  }

  // 顶部栏折叠：收起后仅留一条细条（连接状态 + 展开 + 主页/设置），给时间线腾出空间。
  const topbar = document.getElementById('topbar');
  const STORAGE_KEY = 'codebar.topbarCollapsed';
  const setCollapsed = (collapsed) => {
    document.body.classList.toggle('topbar-collapsed', collapsed);
    try {
      localStorage.setItem(STORAGE_KEY, collapsed ? '1' : '0');
    } catch {
      /* 隐私模式等 localStorage 不可用时仅本次生效 */
    }
  };
  let stored = null;
  try {
    stored = localStorage.getItem(STORAGE_KEY);
  } catch {
    stored = null;
  }
  // 首次使用默认收起（手机屏幕信息密度优先），之后记住用户选择。
  setCollapsed(stored !== '0');
  document.getElementById('topbar-collapse')?.addEventListener('click', () => setCollapsed(true));
  document.getElementById('topbar-expand')?.addEventListener('click', () => setCollapsed(false));
  topbar?.addEventListener('click', (event) => {
    // 顶部栏露出时点击空白区域也可收起，按钮交互不受影响。
    const target = event.target;
    if (target instanceof Element && target.closest('button, input, select, textarea, a, label')) return;
    setCollapsed(true);
  });

  // 筛选收进左侧抽屉：平时只留一条细边把手，点开侧向滑出，不占正文空间。
  const filters = document.getElementById('filter-bar');
  filters.classList.add('filter-drawer');
  const filterScrim = document.createElement('div');
  filterScrim.className = 'drawer-overlay filter-scrim';
  document.body.appendChild(filterScrim);
  const setFilterOpen = (open) => {
    document.body.classList.toggle('filter-open', open);
    filterRail.setAttribute('aria-expanded', String(open));
  };
  const filterRail = document.createElement('button');
  filterRail.type = 'button';
  filterRail.className = 'filter-rail';
  filterRail.textContent = '筛选';
  filterRail.setAttribute('aria-controls', filters.id);
  filterRail.setAttribute('aria-expanded', 'false');
  document.body.appendChild(filterRail);
  filterRail.addEventListener('click', () => setFilterOpen(!document.body.classList.contains('filter-open')));
  filterScrim.addEventListener('click', () => setFilterOpen(false));
  // 抽屉右上角的明确关闭按钮：浮在面板外侧，展开时可见。
  const filterClose = document.createElement('button');
  filterClose.type = 'button';
  filterClose.className = 'filter-close';
  filterClose.textContent = '✕';
  filterClose.setAttribute('aria-label', '收起筛选');
  document.body.appendChild(filterClose);
  filterClose.addEventListener('click', () => setFilterOpen(false));

  window.codebarAndroidBack = () => {
    if (document.body.classList.contains('filter-open')) {
      setFilterOpen(false);
      return true;
    }
    const focusedDialog = document.activeElement?.closest('dialog[open]');
    const dialog = focusedDialog === sessionsDialog || focusedDialog === eventDialog
      ? focusedDialog
      : eventDialog.open ? eventDialog : sessionsDialog;
    if (!dialog.open) return false;
    dialog.close();
    return true;
  };

  return { sessionsDialog, eventDialog };
}

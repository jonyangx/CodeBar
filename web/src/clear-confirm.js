// 一键清空会话确认弹窗: <dialog> 状态机。
// 不用 window.confirm —— Android WebView 未设置 WebChromeClient，原生
// confirm/alert 会被静默吞掉。独立模块便于对 resolver 交接做单测。

export function createClearConfirmDialog(doc = document) {
  let pendingResolve = null;

  const dialog = doc.createElement('dialog');
  dialog.className = 'clear-confirm-dialog';
  dialog.innerHTML = `
    <div class="cc-title">清空所有会话？</div>
    <div class="cc-text">将移除全部 <b class="cc-count">0</b> 个会话及其待确认事件，此操作不可撤销。</div>
    <div class="cc-actions">
      <button type="button" class="btn btn-ghost" data-cc="cancel">取消</button>
      <button type="button" class="btn btn-danger" data-cc="confirm">清空</button>
    </div>`;
  doc.body.appendChild(dialog);

  const settle = (value) => {
    if (pendingResolve) {
      pendingResolve(value);
      pendingResolve = null;
    }
  };

  dialog.querySelector('[data-cc="cancel"]').addEventListener('click', () => dialog.close());
  dialog.querySelector('[data-cc="confirm"]').addEventListener('click', () => {
    settle(true);
    dialog.close();
  });
  // Esc / 系统返回键 / 代码 close() 统一走这里：未确认一律视为取消
  dialog.addEventListener('close', () => settle(false));

  return {
    dialog,
    isOpen: () => dialog.open,
    /** 打开确认框并等待用户选择：确认=true；取消/Esc/重复打开=false */
    open(count) {
      if (dialog.open) return Promise.resolve(false);
      dialog.querySelector('.cc-count').textContent = String(count);
      dialog.showModal();
      return new Promise((resolve) => { pendingResolve = resolve; });
    },
  };
}

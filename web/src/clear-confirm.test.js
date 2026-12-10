// @vitest-environment happy-dom
// 清空会话确认弹窗状态机测试: resolver 交接（确认/取消/Esc/重复打开）。

import { describe, it, expect } from 'vitest';
import { createClearConfirmDialog } from './clear-confirm.js';

describe('createClearConfirmDialog', () => {
  it('确认按钮 resolve true 并关闭弹窗', async () => {
    const cc = createClearConfirmDialog();
    const promise = cc.open(3);
    expect(cc.isOpen()).toBe(true);
    expect(cc.dialog.querySelector('.cc-count').textContent).toBe('3');
    cc.dialog.querySelector('[data-cc="confirm"]').click();
    await expect(promise).resolves.toBe(true);
    expect(cc.isOpen()).toBe(false);
  });

  it('取消按钮 resolve false', async () => {
    const cc = createClearConfirmDialog();
    const promise = cc.open(1);
    cc.dialog.querySelector('[data-cc="cancel"]').click();
    await expect(promise).resolves.toBe(false);
  });

  it('直接 close()（模拟 Esc/系统返回键）resolve false', async () => {
    const cc = createClearConfirmDialog();
    const promise = cc.open(5);
    cc.dialog.close();
    await expect(promise).resolves.toBe(false);
  });

  it('重复 open 不重入，立即 resolve false', async () => {
    const cc = createClearConfirmDialog();
    const first = cc.open(2);
    await expect(cc.open(2)).resolves.toBe(false);
    cc.dialog.querySelector('[data-cc="confirm"]').click();
    await expect(first).resolves.toBe(true);
  });

  it('连续多轮使用 resolver 不串扰、不残留', async () => {
    const cc = createClearConfirmDialog();
    const p1 = cc.open(1);
    cc.dialog.querySelector('[data-cc="confirm"]').click();
    await expect(p1).resolves.toBe(true);
    const p2 = cc.open(2);
    cc.dialog.querySelector('[data-cc="cancel"]').click();
    await expect(p2).resolves.toBe(false);
    // 关闭后再点确认不应影响任何已结算的 promise
    cc.dialog.querySelector('[data-cc="confirm"]').click();
    cc.dialog.close();
  });
});

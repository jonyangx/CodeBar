// Codebar FR-2.2 tool 渲染路由表。命中即结构化；未命中返回 null 走兜底区（FR-2.3）。

import { renderBash } from './bash.js';
import { renderEdit } from './edit.js';
import { renderRead, renderGrep } from './files.js';
import { renderTask, renderWeb } from './task.js';
import { renderMcp } from './mcp.js';

/**
 * @param {object} view - pipeline.extractEventView 产出
 * @returns {HTMLElement|null} 结构化主体区；null = 走兜底区
 */
export function renderToolBody(view) {
  try {
    switch (view.toolKey) {
      case 'bash': return renderBash(view);
      case 'edit': return renderEdit(view);
      case 'read': return renderRead(view);
      case 'grep': return renderGrep(view);
      case 'task': return renderTask(view);
      case 'web': return renderWeb(view);
      case 'mcp': return renderMcp(view);
      default: return null;
    }
  } catch {
    // 渲染器异常 → 优雅降级走兜底区（NFR-5）
    return null;
  }
}

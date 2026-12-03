# 实施报告: 001-human-readable-event-rendering

**日期**: 2026-12-03 | **分支**: `feature/001-event-rendering-ui` | **来源 BRD**: [docs/brd/002-human-readable-event-rendering.md](../../../docs/brd/002-human-readable-event-rendering.md)

## 交付内容（M0-M4 全量）

| 里程碑 | 交付物 |
| :--- | :--- |
| M0 构建链 | `web/` Vite 项目（vite-plugin-singlefile → `static/dist/index.html` 431KB 单文件）；`server.rs` 嵌入/调试路径切换；`build.sh` 串联前端构建 |
| M1 渲染管线 | `pipeline.js`（决策/错误提取、tool 路由、视图归一）+ `timeline-model.js` + `card.js` 兜底区（JSON 树） |
| M2 定向渲染 | `renderers/`（bash/edit-diff/read/grep/task/web/mcp）+ `payload-dom.js`（预算折叠、jq 复制）+ `highlight.js`（Shiki 精简包） |
| M3 时间线 | `timeline.js`（色标行、连续折叠 ×N、组合过滤器、增量 append/replace）+ §5 颜色映射 `colors.js` |
| M4 气泡/Markdown | `payload-dom.js` content 数组气泡（image 预览）+ `markdown.js`/`md-render.js` 双条件检测 + DOMPurify 净化 + 原文/Markdown 切换 |

## 关键实现决策

- **A1** JSON 树: 手写 vanilla 懒渲染（`jsonTree.js`），未引入 React（宪法 VII）
- **A2** Shiki: `shiki/core` + JS regex engine（无 wasm 外部文件，可单文件内联），仅 bash/json/diff/markdown 四语言
- **A3** `static/dist/` 与 `web/node_modules` gitignore；debug 构建读磁盘 dist 保留热刷新
- 确认卡片交互原样移植（`interaction.js`，BRD 非目标）
- 增量更新路径保留：`interaction_updated` 仅替换单节点，不整体重绘，避免破坏其他待确认卡片的输入状态

## 验证证据

- 前端 Vitest: **87/87 通过**（6 个测试文件: colors / pipeline / timeline-model / payload / diff / markdown）
- Rust 受影响范围测试（宪法 III 交付验证范围）: integration(5) + pi_agent(5) + hooks_simulation(8) + graceful_shutdown(2) = **20/20 通过**
  - 其中 `test_root_html_and_health_counters` 断言更新: 旧断言耦合单文件实现的函数名，Vite 压缩产物改为稳定字面量（`/api/events`、`id="timeline"`），意图不变
- 发布链路: `./scripts/build.sh` → 2.7MB release 二进制；冒烟通过（`GET /` 内嵌产物、`/health`、deny 事件入库、Markdown Read 事件入库）
- AC 映射: AC-1/3/4/5/6/7/8/10 由单元测试覆盖；AC-2 由 diff 测试覆盖；AC-9 为设计级保障（纯数组过滤 + 懒渲染），未做浏览器实测

## 已知边界

- 浏览器端到端（真实 Shiki 高亮 / DOMPurify 渲染效果）需人工在浏览器验收（AC 全量回归清单见 BRD §9）
- transcript_path 仅透传展示（D4，跳转为 P2）

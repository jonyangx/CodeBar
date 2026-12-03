# 变更记录: Hook 事件消息人性化渲染（三层呈现）

## 变更记录: BRD-002 事件人性化渲染（三层呈现）

**日期**: 2026-12-03
**类型**: [x] 功能增强
**执行方式**: ease:quick-develop（001 号任务，用户确认放宽 <200 行基线，一次实现 M0-M4）
**分支**: `feature/001-event-rendering-ui`

### 需求描述

将 Hook 事件 JSON 载荷渲染为结构化、分区、可扫读的三层呈现（时间线 / 事件卡 / 原始载荷），按 tool 类型定制主体渲染，覆盖 AC-1 ~ AC-10。

### 变更内容

**新增代码**:
- `web/` — Vite 前端项目（`index.html`、`vite.config.js`、`package.json`）
- `web/src/` — 渲染管线（`pipeline.js`）、颜色映射（`colors.js`）、时间线（`timeline.js`、`timeline-model.js`）、事件卡抽屉（`card.js`）、载荷渲染（`payload.js`、`payload-dom.js`）、diff（`diff.js`）、Markdown（`markdown.js`、`md-render.js`）、JSON 树（`jsonTree.js`）、Shiki 封装（`highlight.js`）、tool 渲染器（`renderers/` 7 文件）、确认卡片移植（`interaction.js`）、入口（`main.js`、`style.css`、`ui.js`、`util.js`）

**新增测试**:
- `web/src/*.test.js` — 6 个测试文件 87 个用例（决策提取、tool 路由、颜色优先级、折叠分组、组合过滤、载荷预算、jq 命令、content 数组、行级 diff、Markdown 双条件）

**修改**:
- `src/server.rs` — Release 内嵌路径改为 `static/dist/index.html`；debug 服务指向 `static/dist`
- `scripts/build.sh` — 串联前端构建（npm install/build → cargo build）
- `tests/hooks_simulation_test.rs` — 根路径 HTML 断言适配构建产物（函数名 → 稳定字面量）
- `.gitignore` — 新增 `web/node_modules`、`static/dist`
- `README.md` — 构建链说明、项目结构、三层呈现特性、前端测试说明

### 验证结果

- [x] Vitest 87/87 通过
- [x] Rust 受影响集成测试 20/20 通过
- [x] `./scripts/build.sh` 发布链路冒烟通过（2.7MB 单二进制，内嵌产物可服务）

### 关联信息

- 需求文档: [docs/brd/002-human-readable-event-rendering.md](../brd/002-human-readable-event-rendering.md)
- 过程产物: `.eases/quick/001-human-readable-event-rendering/`、`.ease/qrd/001-context.md`
- 实施报告: `.eases/quick/001-human-readable-event-rendering/report.md`

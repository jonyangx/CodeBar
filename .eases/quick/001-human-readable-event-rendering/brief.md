# Brief: 001-human-readable-event-rendering

**来源**: [docs/brd/002-human-readable-event-rendering.md](../../../docs/brd/002-human-readable-event-rendering.md)
**执行范围**: 一次完整实现 M0-M4（用户已确认放宽小需求基线）

## 需求理解

- **变更点**: Hook 事件消息人性化渲染 —— 引入 Vite 构建链，将 `static/index.html` 重构为模块化前端，实现三层呈现（时间线 / 事件卡 / 原始载荷）+ tool 定向渲染 + Markdown 格式感知
- **验收标准**: AC-1 ~ AC-10（BRD §9）
- **影响范围**:
  - 新增 `web/`（Vite 项目源码）
  - 重构 `static/index.html` → `static/dist/index.html`（构建产物）
  - `src/server.rs`（嵌入路径调整）
  - `scripts/build.sh`（串联前端构建）
- **约束条件**:
  - 宪法 I：单二进制、零运行时依赖（构建期 Node 依赖允许）
  - 宪法 II：未知事件/字段优雅兜底，禁止白屏（NFR-5）
  - 宪法 III：TDD（核心纯逻辑 MUST 先测后写）
  - BRD FR-3.5：Markdown 渲染 MUST 经 XSS 净化
  - 服务端协议零变更（渲染层改造）

## 关键决策（继承 BRD 澄清记录）

| # | 决策 |
| :--- | :--- |
| D1 | Vite + npm 构建链，产物内嵌二进制 |
| D3 | 时间线保持时序，红色高亮表达置顶强度，过滤快速定位 |
| D8 | jq 命令形如 `echo '<json>' \| jq '.tool_response'` |

## 实现层假设（本 Phase 标注，未阻塞设计）

- **A1**: react-json-view → 手写 vanilla 可折叠 JSON 树（BRD 允许同等组件；避免引入 React，符合宪法 VII）
- **A2**: Shiki 采用 fine-grained bundle（bash/json/diff/markdown + 单主题）控制体积
- **A3**: `static/dist/` 加入 gitignore，由 build.sh 生成；debug 构建从磁盘读 dist（保留热刷新体验）

## 风险评估

- **中低**: 服务端仅动资产嵌入路径（`server.rs:33` 与 index_router），协议/状态层零变更
- 主要风险点: Shiki 体积、500 事件渲染性能（NFR-2）→ 以懒渲染 + 载荷预算应对

# Context: 001-human-readable-event-rendering

> Phase 0-3 分析快照，供分支切换后恢复上下文。

## 现状锚点

| 事实 | 位置 |
| :--- | :--- |
| release 内嵌: `include_str!("../static/index.html")` | `src/server.rs:33` |
| debug 磁盘读取: `ServeFile` + `ServeDir` on `static/` | `src/server.rs:70-77` |
| EventRecord.raw = 完整 HookInput JSON（前端渲染数据源） | `src/state.rs:70` |
| HookInput 字段（含 extra flatten + Pi 别名归一化） | `src/protocol.rs:50-93` |
| 现有前端 1667 行 vanilla JS 单文件 | `static/index.html` |
| build.sh 仅 cargo build | `scripts/build.sh` |
| 现有交互: buildInteractionCard 确认卡片必须保留移植 | `static/index.html:1415` |

## 设计（Phase 3 结论）

- Vite 项目 `web/`，vanilla JS 模块；`vite-plugin-singlefile` 产物输出 `static/dist/`
- server.rs: release 内嵌 `static/dist/index.html`；debug ServeDir 指向 `static/dist`
- build.sh: `web npm ci + build` → `cargo build --release`
- 模块: pipeline / timeline / card / payload / markdown / diff / jsonTree / highlight / colors / renderers/*
- 依赖: vite, vite-plugin-singlefile, shiki(fine-grained), marked, dompurify, vitest
- A1 手写 JSON 树（不用 React）；A2 Shiki 精简 langs；A3 dist+node_modules gitignore

## TDD 范围（宪法 III）

纯逻辑模块先行测试（vitest）: pipeline 决策提取/路由、colors 优先级、markdown 双条件检测、
diff LCS、payload 预算与 jq 生成。DOM 胶水层薄、不测。

## 受影响测试

- 前端: 新增 vitest 全量（均为新文件）
- Rust: integration_test / graceful_shutdown_test / pi_agent_test / hooks_simulation_test
  （均引用 build_router；按宪法最终交付验证范围执行受影响文件）

## 验收映射

AC-1 管线+colors+card | AC-2 diff.js | AC-3 payload 预算+jq | AC-4 payload 气泡 |
AC-5 兜底 | AC-6 timeline 折叠 | AC-7 过滤器 | AC-8 Pi 共用管线 | AC-9 懒渲染 |
AC-10 markdown 双条件

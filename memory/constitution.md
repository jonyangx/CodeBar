# Codebar Constitution

## Core Principles

### 0. Project Type Detection (MUST EXECUTE FIRST)

**快速检测项目类型（3 步完成）：**

```bash
IS_JAVA=$( [ -f "pom.xml" ] || [ -f "build.gradle" ] && echo true )
IS_MUMBLE=$( grep -q "mumble-sdk" pom.xml build.gradle 2>/dev/null || \
             grep -rq "MumbleAbstractBaseController\|AbstractSimpleDAO" src/ 2>/dev/null && echo true )
```

| 结果 | 处理 |
|------|------|
| `IS_MUMBLE=true` | **优先调用 `mumblesdk` skill**，所有设计/代码/框架遵循 MumbleSDK 规范 |
| `IS_JAVA=true` | 使用通用 Java 规范 |
| 其他 | 使用对应语言规范 |

本项目判定：**Rust + 原生前端（非 Java / 非 MumbleSDK）**，使用 Rust 语言规范。

### I. Single Binary, Zero Runtime Dependencies (MUST)

- 服务端 MUST 使用纯 Rust 实现，编译为单一可执行二进制，可运行于 Linux / macOS
- 前端资产（HTML/JS/CSS 构建产物）MUST 内嵌进二进制，不允许运行时外部文件依赖
- 允许构建期依赖（Node/Vite/npm），但部署形态必须保持单二进制
- 禁止引入 OpenSSL / C 原生库依赖，保证 musl 静态编译可行

### II. Hook 协议兼容与容错 (MUST)

- 协议 MUST 兼容 Claude CLI Hooks 规范与 Pi Agent CLI 原生事件（字段别名归一化在服务端完成）
- 客户端转发脚本（`scripts/hook-forward.sh`）MUST 采用 fail-open 策略：后端不可达时仅告警并始终 `exit 0`，绝不阻断 CLI 正常流程
- 服务端对未知事件、未知字段 MUST 优雅兼容（透传到扩展字段），禁止报错拒绝

### III. Test-First (NON-NEGOTIABLE)

- Tests written → Tests fail → Then implement
- 协议解析、状态老化等核心逻辑 MUST 有单元测试；HTTP/SSE 行为 MUST 有集成测试（`tests/`）
- 仿真脚本（`scripts/demo-generator.py` 等）作为验收演示资产与测试补充

#### Final Delivery Validation Scope (NON-NEGOTIABLE)

- 最终交付前，禁止执行仓库级全量测试；必须运行与本次变更直接相关、受影响范围内的测试，并按需执行构建、静态检查和回归验证
- 全量测试交由独立 CI 或定时任务在交付后执行，不阻塞本次交付

### IV. Integration Testing

- HTTP API（`/hook`、`/api/*`）与 SSE 推送 MUST 有端到端集成测试覆盖
- 阻塞确认（pending → respond 唤醒）流程 MUST 有并发场景测试
- 优雅停机（SIGTERM 排空）MUST 有专项测试

### V. Observability

- 结构化日志（tracing）；关键路径（hook 接收、确认挂起/唤醒、会话老化）MUST 可追踪
- `GET /health` 提供运行统计

### VI. Versioning & Breaking Changes

- Hook 协议字段变更 MUST 保持向后兼容（新字段可选，旧字段不删）
- 破坏性变更需要迁移说明与 README 更新

### VII. Simplicity

- 单进程内存模型（无外部数据库/消息队列），YAGNI 优先
- 复杂度必须给出理由；能内嵌的不拆服务

### VIII. Relative Paths (NON-NEGOTIABLE)

- 文件和目录的阅读、引用、生成均**必须使用项目相对路径**
- 禁止使用以 `/` 开头的绝对路径（如 `/docs/system/`）
- 正确格式：`docs/domains/`、`memory/constitution.md`、`.eases/`
- 此规则适用于：文档内容、代码注释、配置文件、生成的产出物

## Directory Structure (NON-NEGOTIABLE)

```
memory/
└── constitution.md              # 项目宪章（本文件）

docs/
├── brd/                         # 业务需求文档（BRD 输入）
├── qa/                          # 测试人员专用目录
├── ops/                         # 运维人员专用目录
└── domains/                     # 领域模块文档根目录
    └── [编号]-[module_name]/    # 领域模块（三位编号 + 名称）
        ├── domain-overview.md   # 当前、经确认的领域概览
        ├── domain-alignment.json
        ├── artifacts/           # 工件
        ├── decisions/           # DDR
        └── usecases/            # 用例文档（从 ease-analysis 拆解，带编号）
            └── [编号]-[subdomain]/
                ├── usecase.md
                └── rules.md

.eases/                          # 单次变更的过程与验收证据
└── ${CHANGE_ID}/
    ├── context.json
    ├── flow-1-analyze/
    ├── flow-2-design/
    └── flow-3-implement/
```

## Numbering Rules (NON-NEGOTIABLE)

All directories and files MUST have a 3-digit incremental number prefix:

| Level     | Format                    | Example                 |
| --------- | ------------------------- | ----------------------- |
| Domain    | `[编号]-[module_name]/`   | `001-event-visualization/` |
| Subdomain | `[编号]-[subdomain]/`     | `001-event-timeline/`   |

**Numbering Logic:** scan existing max number + 1; format as 3 digits.

## Commands that Invoke ease-spec

| Command                     | Description  | Lifecycle                          |
| --------------------------- | ------------ | ---------------------------------- |
| `/ease:flow-1-analyze-brd`  | 分析业务需求 | specify → plan → tasks             |
| `/ease:flow-2-design`       | 统一设计     | specify → clarify → plan → framework-code/code-annotation → tasks |
| `/ease:flow-3-implement`    | 实现         | implement + 回写进度               |

### Recommended Workflow

**Business Requirements (BRD)**: `flow-1-analyze-brd` → `flow-2-design` → `flow-3-implement`（三阶段不可跳过设计）

### Phase Content Boundaries (NON-NEGOTIABLE)

- **Phase 1 - BRD (`flow-1-analyze-brd`)**: 只产出领域文档、用例、业务规则及 spec/plan/tasks；禁止生成代码、API 接口定义、DB Schema/DDL、技术架构图。
- **Phase 2 (design)**: 只产出架构设计、详细设计、框架骨架代码（方法体仅允许 TODO 占位）、测试类骨架（方法体仅允许 `fail("TODO")` 占位）。禁止填入业务逻辑。
- **Phase 3 (implement)**: 可自由生成完整的生产代码和测试代码，但范围不得超出 Phase 2 的 tasks.md 与骨架定义的边界。
- **强制执行**：Phase 1/2 的 ease-spec implement 子阶段仅做文档层面确认和骨架完整性验证，不生成实际代码文件。

## Usecases Directory Rules (NON-NEGOTIABLE)

- Usecases MUST be extracted from ease-analysis skill
- Usecases MUST be organized by subdomain with 3-digit numbers
- 每个子领域目录固定包含 `usecase.md` 和 `rules.md` 两个文件

## Governance

- Constitution supersedes all other practices
- Amendments require documentation, approval, migration plan
- All PRs/reviews must verify compliance
- Complexity must be justified
[Always respond in 中文]

**Version**: 1.0.0 | **Ratified**: 2026-12-03 | **Last Amended**: 2026-12-03

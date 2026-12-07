# Codebar

基于 Rust 构建的轻量级 HTTP Web Server，可运行在 Linux / macOS 上，用于接收 **Claude CLI** / **Pi Agent CLI** / **Antigravity (AGY)** 通过 Hooks（HTTP + JSON / Command Hook）推送的本地 Session 与处理事件日志，并在浏览器中以实时气泡流和交互确认卡片的方式进行可视化监控与审批交互。

---

## 核心特性

- **轻量单二进制部署**：纯 Rust + Axum 实现，前端静态页面内嵌在可执行文件中，零外部运行时依赖，适合直接部署到 Linux 服务器或本地开发机。
- **兼容 Claude CLI / Pi Agent CLI / Antigravity (AGY) Hook 协议**：协议兼容 Claude Code Hooks 规范、Pi Agent 原生事件及 Antigravity (`agy`) protojson 生命周期钩子（`SessionStart`、`PreInvocation`、`PreToolUse`、`PostToolUse`、`PostInvocation`、`Stop`），服务端按来源自动区分并输出对应规范的响应载荷。
- **分 Session 实时事件流（三层呈现）**：通过 SSE（Server-Sent Events）实时推送，按 Session 以结构化时间线展示事件（时间 · 色标 · tool · 摘要 · 状态徽标），连续同类事件自动折叠，支持组合过滤器（只看 deny/block、tool 名称、路径/命令关键词、时间范围）；点击任意一行打开事件卡——决策区置顶（allow/deny/ask + 原因）、按 tool 类型定制主体（Bash 命令高亮、Edit 行级 diff、Grep 命中列表、mcp 参数表）、超长 `tool_response` 默认折叠并可一键复制原始 JSON / 等价 jq 命令、Markdown 内容按排版渲染（可切换原文）。
- **工具调用配对与模型叙事（可读性增强）**：
  - 同一次工具调用的 `PreToolUse` 与 `PostToolUse` / `PostToolUseFailure` 凭 `tool_use_id`（Pi 为 `toolCallId`）**合并为单行**：执行中以 `RUN` 徽标脉冲显示，回填后切换为完成 / ERROR / 决策徽标，事件卡内合并展示 Post 的 `tool_response`（借鉴 ccglass 的 agent-loop 配对思路）；
  - **模型叙事气泡**：`Stop` 事件的 `last_assistant_message` 渲染为「✎ 模型结论」气泡；Claude Code 会话还会依据 hook 通用字段 `transcript_path` 增量读取 transcript JSONL，把模型在工具调用之间的正文发言渲染为「✎ 模型发言」气泡（首次接入做有界回填，仅解析 assistant 文本块，子代理条目跳过，任何解析失败静默降级）；
  - 服务端对 `tool_response` / `tool_input` 超过 32KB 的原始载荷自动截断为标记 + 预览，`detail` 截断至 4KB，防止单条 SSE 消息与页面渲染因巨型工具输出膨胀；客户端 `events` 数组与服务端 `max_events_per_session` 对齐封顶。
- **长连接交互确认卡片**：
  - 当收到 `AskUserQuestion`（通过 `PermissionRequest` / `Elicitation` / `AskUserQuestion` 事件）、普通 `PermissionRequest` 权限请求或 `Notification(type="ask")` 等需要用户确认的事件时，HTTP 请求进入挂起等待状态（默认 **5 分钟 / 300 秒**，可通过参数配置为任意分钟级别）。
  - 浏览器页面以高亮交互卡片渲染选项（支持单选、多选、自定义输入、允许/拒绝及倒计时），用户确认后服务端立即唤醒并完成 HTTP 响应，CLI 无缝继续后续处理流程。
- **Session 自动老化与清理**：
  - **5 分钟（300 秒）** 未收到新事件：Session 卡片与事件流自动变灰并显示静默状态。
  - **8 分钟（480 秒）** 未收到新事件：服务端自动清理并通知浏览器从页面中移除。

---

## 项目结构

```text
codebar/
├── Cargo.toml
├── README.md
├── docs/brd/001-init-project.md
├── src/
│   ├── main.rs        # 程序入口、CLI 参数解析与 SIGINT/SIGTERM 优雅退出
│   ├── lib.rs         # 模块导出
│   ├── config.rs      # 服务配置（监听地址、端口、等待超时、变灰/清理时间）
│   ├── protocol.rs    # HookInput / HookOutput / AskUserQuestion / Permission 协议定义
│   ├── state.rs       # Session 状态管理、阻塞等待队列、SSE 广播、定时清理器
│   ├── transcript.rs  # Claude Code transcript JSONL 增量读取（模型叙事，容错降级）
│   └── server.rs      # Axum HTTP 路由与 SSE 接口
├── web/                 # Web UI 源码（Vite + vanilla JS 模块，构建产物内嵌二进制）
│   ├── index.html       # 页面骨架
│   ├── vite.config.js   # 构建配置（single-file 输出到 static/dist）+ Vitest 配置
│   └── src/             # 渲染管线 / 时间线 / 事件卡 / tool 定向渲染器 / 单元测试
├── static/
│   └── dist/            # Vite 构建产物（gitignore，由 build.sh 生成，Release 内嵌）
├── config/
│   ├── claude-hooks.json        # Claude Code CLI Hooks 完整配置模板
│   ├── pi-hooks.json            # Pi Agent CLI Hooks 完整配置模板
│   ├── pi-codebar-extension.ts  # Pi Agent 原生 TypeScript Extension 桥接脚本
│   └── agy-hooks.json           # Antigravity (AGY) hooks.json 完整配置模板
├── hooks/
│   └── hooks.json     # 参考 cc-island 制作的 Hooks 配置模板
├── scripts/
│   ├── build.sh             # Release 编译脚本（输出 bin/codebar）
│   ├── codebar.sh           # 统一服务管理脚本（start/stop/restart/status/logs）
│   ├── start.sh             # 启动脚本
│   ├── stop.sh              # 停止脚本
│   ├── restart.sh           # 重启脚本
│   ├── hook-forward.sh      # 通用 Command Hook 转发脚本（Claude/Pi/AGY，fail-open 始终 exit 0）
│   ├── agy-hook-forward.sh  # Antigravity (AGY) 专用 Command Hook 转发与危险命令审批脚本
│   ├── demo-generator.py    # Claude CLI & 混合场景仿真数据生成器
│   ├── pi-demo-generator.py # Pi Agent 专用原生事件仿真发生器
│   └── agy-demo-generator.py # Antigravity (AGY) 专用原生事件仿真发生器
└── tests/
    └── integration_test.rs # 端到端集成测试
```

---

## 编译构建

### 环境要求

- Rust 工具链（`rustc` / `cargo`，建议 1.75+）
- Node.js（仅构建期需要，建议 20+；用于构建前端产物，运行时零依赖）

### 本地编译（Linux / macOS）

```bash
# 编译 Release 二进制（自动先构建前端产物到 static/dist，再 cargo build），并复制到 ./bin/codebar
./scripts/build.sh
```

> 注意：Release 构建在编译期内嵌 `static/dist/index.html`，因此直接运行
> `cargo build --release` 前必须先执行 `cd web && npm install && npm run build`；
> 推荐统一使用 `./scripts/build.sh`。Debug 构建（`cargo build`）从磁盘读取
> `static/dist/`，前端改动后只需重新 `npm run build` 并刷新浏览器，无需重编译。

### 前端开发与测试

```bash
cd web
npm install
npm run build      # 产物输出到 ../static/dist/index.html（单文件内联 JS/CSS）
npm test           # Vitest 单元测试（渲染管线 / diff / Markdown 检测 / 载荷预算等纯逻辑）
```

### Linux 静态二进制构建（可选）

本项目无 OpenSSL / C 原生库依赖，可在 Linux 上直接编译为 musl 静态二进制：

```bash
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
```

---

## 启动 / 停止 / 重启

### 使用管理脚本（推荐）

```bash
# 启动后台服务（默认监听 0.0.0.0:17527）
./scripts/start.sh

# 查看运行状态与健康检查
./scripts/codebar.sh status

# 实时查看日志
./scripts/codebar.sh logs

# 重启服务
./scripts/restart.sh

# 停止服务（SIGTERM 优雅停止）
./scripts/stop.sh
```

运行时 PID 文件与日志默认保存在 `./run/codebar.pid` 和 `./run/codebar.log`。

### 自定义配置参数

支持通过环境变量或 CLI 参数调整监听端口、确认等待超时（分钟级）和 Session 老化时间：

| CLI 参数 | 环境变量 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `--host` | `CODEBAR_HOST` | `0.0.0.0` | 绑定地址 |
| `-p, --port` | `CODEBAR_PORT` | `17527` | 监听端口 |
| `--wait-timeout-secs` | `CODEBAR_WAIT_TIMEOUT_SECS` | `300` | 用户确认等待超时（秒），默认 5 分钟 |
| `--dim-after-secs` | `CODEBAR_DIM_AFTER_SECS` | `300` | Session 无事件变灰时间（秒），默认 5 分钟 |
| `--expire-after-secs` | `CODEBAR_EXPIRE_AFTER_SECS` | `480` | Session 自动移除时间（秒），默认 8 分钟 |
| `--max-events-per-session` | `CODEBAR_MAX_EVENTS_PER_SESSION` | `500` | 单 Session 最大内存保留事件数 |
| `--reaper-interval-secs` | `CODEBAR_REAPER_INTERVAL_SECS` | `5` | 后台过期清理扫描间隔（秒） |
| `--shutdown-timeout-secs` | `CODEBAR_SHUTDOWN_TIMEOUT_SECS` | `5` | 优雅停机最大排空等待时间（秒）；收到 `SIGTERM`/`SIGINT` 后会自动关闭 SSE 并释放挂起的确认请求 |

示例：使用自定义端口 `18080` 与 `10 分钟（600s）` 确认等待超时启动：

```bash
CODEBAR_PORT=18080 CODEBAR_WAIT_TIMEOUT_SECS=600 ./scripts/start.sh
```

启动后在浏览器访问：

```text
http://<服务器IP或localhost>:17527
```

---

## 客户端 Hooks 接入配置

### 1. Claude Code CLI 配置（`~/.claude/settings.json`）

> 仓库内置了可直接使用的配置文件：[config/claude-hooks.json](config/claude-hooks.json)（覆盖 `SessionStart`、`SessionEnd`、`UserPromptSubmit`、`PreToolUse`、`PostToolUse`、`PostToolUseFailure`、`PermissionRequest`、`Elicitation`、`Notification`、`PreCompact`、`PostCompact`、`SubagentStart`、`SubagentStop`、`Stop` 全部 14 类事件）。
> 可将其中的 `hooks` 字段合并到 `~/.claude/settings.json`，或临时通过 `claude --settings /path/to/codebar/config/claude-hooks.json` 加载（注意将 `SessionStart` 中的 `/path/to/codebar/scripts/hook-forward.sh` 替换为实际路径）。
> 注意：Claude Code 中 `SessionStart` 仅支持 `command` 类型 hook，可通过 `scripts/hook-forward.sh` 转发；其余事件可直接使用 `type: "http"` 推送到 `http://127.0.0.1:17527/hook`。
> 对于 `PermissionRequest` / `Elicitation` / `Notification` 等需要等待用户在页面确认的事件，请务必将 `timeout` 设置为分钟级（如 `300` 或 `600` 秒）。

```json
{
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "/path/to/codebar/scripts/hook-forward.sh",
            "timeout": 10
          }
        ]
      }
    ],
    "UserPromptSubmit": [
      {
        "hooks": [
          {
            "type": "http",
            "url": "http://127.0.0.1:17527/hook",
            "timeout": 10
          }
        ]
      }
    ],
    "PreToolUse": [
      {
        "hooks": [
          {
            "type": "http",
            "url": "http://127.0.0.1:17527/hook",
            "timeout": 10
          }
        ]
      }
    ],
    "PostToolUse": [
      {
        "hooks": [
          {
            "type": "http",
            "url": "http://127.0.0.1:17527/hook",
            "timeout": 10
          }
        ]
      }
    ],
    "PostToolUseFailure": [
      {
        "hooks": [
          {
            "type": "http",
            "url": "http://127.0.0.1:17527/hook",
            "timeout": 10
          }
        ]
      }
    ],
    "PermissionRequest": [
      {
        "hooks": [
          {
            "type": "http",
            "url": "http://127.0.0.1:17527/hook",
            "timeout": 300
          }
        ]
      }
    ],
    "Elicitation": [
      {
        "hooks": [
          {
            "type": "http",
            "url": "http://127.0.0.1:17527/hook",
            "timeout": 300
          }
        ]
      }
    ],
    "Notification": [
      {
        "hooks": [
          {
            "type": "http",
            "url": "http://127.0.0.1:17527/hook",
            "timeout": 300
          }
        ]
      }
    ],
    "Stop": [
      {
        "hooks": [
          {
            "type": "http",
            "url": "http://127.0.0.1:17527/hook",
            "timeout": 10
          }
        ]
      }
    ],
    "SessionEnd": [
      {
        "hooks": [
          {
            "type": "http",
            "url": "http://127.0.0.1:17527/hook",
            "timeout": 10
          }
        ]
      }
    ]
  }
}
```

### 2. Pi Agent CLI 接入

仓库内置了两套即开即用的 Pi Agent 接入配置，推送后 Session 会自动标记为 **Pi Agent**（紫色标识，与橙色 **Claude** 会话区分，侧边栏会话卡片直接展示所属 Agent 标识）：

- **方式 A：JSON Hook 配置文件**（适用于 `pi-hooks` 等配置型 hook 插件）：
  - 直接使用 [config/pi-hooks.json](config/pi-hooks.json)，完整覆盖 Pi Agent 16 类原生事件（`session_start`、`session_shutdown`、`input`、`before_agent_start`、`agent_start`、`agent_end`、`turn_start`、`turn_end`、`tool_call`、`tool_result`、`permission_request`、`ask_user`、`session_before_compact`、`session_compact`、`user_bash`、`model_select`），统一推送到 `http://127.0.0.1:17527/hook/pi` 并附带 `X-Codebar-Client: pi-agent` 请求头；交互确认类事件超时为 `300s`。
- **方式 B：Pi 原生 TypeScript Extension**：
  - 将 [config/pi-codebar-extension.ts](config/pi-codebar-extension.ts) 复制到 `~/.pi/agent/extensions/codebar.ts` 或项目的 `.pi/extensions/codebar.ts`：
    ```bash
    mkdir -p ~/.pi/agent/extensions
    cp config/pi-codebar-extension.ts ~/.pi/agent/extensions/codebar.ts
    ```
  - 可选设置 `CODEBAR_BLOCK_DANGEROUS=1` 对危险 bash 命令（如 `rm -rf`、`git push -f`）自动挂起等待浏览器卡片审批。
- **字段与事件自动识别**：
  - 服务端原生兼容 Pi 事件字段别名（`sessionId`、`event`/`type`、`toolName`、`input`、`result`/`details`、`content` 文本块数组、`isError`、`text`），即便直接推送到 `/hook` 也能自动识别为 `agent_type: "pi"`。
  - 在 `tool_call`（`toolName` 为 `ask_user`/`AskUserQuestion` 或设置 `"blocking": true`）、`ask_user`、`permission_request` 事件下自动挂起 HTTP 请求并在页面渲染确认卡片。

### 3. Antigravity (`agy`) 接入

仓库内置了完整的 Antigravity (`agy`) 接入配置与专用转发脚本，推送后 Session 会自动标记为 **AGY**（青色标识，与橙色 **Claude**、紫色 **Pi Agent** 区分）：

- **配置文件**：[config/agy-hooks.json](config/agy-hooks.json) 遵循 AGY `hooks.json` 规范，覆盖全部 6 类生命周期事件（扁平结构的 `SessionStart`、`PreInvocation`、`PostInvocation`、`Stop`，以及带 `"matcher": "*"` 分组结构的 `PreToolUse`、`PostToolUse`）。
  - 项目级接入：复制到项目的 `.agents/hooks.json`（或合并其中的 `"codebar"` 键）；
  - 全局接入：复制到 `~/.gemini/config/hooks.json`（或合并 `"codebar"` 键）。
- **专用转发脚本**：[scripts/agy-hook-forward.sh](scripts/agy-hook-forward.sh)
  - 自动推送到 `POST /hook/agy` 并携带 `X-Codebar-Client: agy-cli`（可选 `CODEBAR_HOOK_TOKEN` Bearer 令牌）；
  - **AGY 协议原生响应**：服务端对 AGY 会话按 protojson 契约返回响应（`PreToolUse`/`Stop` 返回 `{"decision":"allow"}` 或审批决策，其余事件返回 `{}`），不含 Claude 专用的 `continue` 字段；
  - **fail-open 兜底**：服务停止或不可达时始终以 `exit 0` 退出并在 `stdout` 输出合法 AGY JSON（`PreToolUse`/`Stop` 输出 `{"decision":"allow"}`，其余事件输出 `{}`），不中断 AGY 执行循环；
  - **可选危险命令 / 指定工具浏览器审批**：
    - 设置 `CODEBAR_BLOCK_DANGEROUS=1`（或 `CODEBAR_AGY_BLOCK_DANGEROUS=1`）时，危险 `run_command`（如 `rm -rf`、`git push -f/--force`、`mkfs`、`dd if=`）自动挂起等待浏览器卡片审批，拒绝时返回 `{"decision":"deny","reason":"..."}`；
    - 设置 `CODEBAR_AGY_BLOCK_TOOLS="run_command,write_file"` 可对指定工具开启交互审批。
- **原生字段与可视化增强**：
  - 自动归一化 `conversationId`、`hookEventName`、`toolCall.{id,name,args}`、`workspacePaths`、`terminationReason`、`lastUserInput`、`modelName`；
  - `PreToolUse` / `PostToolUse` 凭 `toolCall.id` 自动配对合并为单行，`PostToolUse` 携带非空 `error` 时标红展示；
  - 支持读取 AGY `transcript.jsonl`（`PLANNER_RESPONSE`）增量渲染模型发言气泡；
  - Web UI 内置 AGY 工具渲染器支持（`run_command`、`edit_file`、`write_file`、`read_file`、`view_file`、`grep_search`、`find_by_name`、`invoke_subagent`、`search_web`、`mcp_*` / `call_mcp_tool`）。

### 4. `scripts/hook-forward.sh` 容错与环境变量说明

`scripts/hook-forward.sh` 采用 **fail-open（失败放行）** 策略：当后端 Codebar 服务已停止、网络不可达或返回非 2xx 状态码时，仅向 `stderr` 输出 `[codebar][WARN] ...` 警告日志并始终以 `exit 0` 退出，**不会报错或中断** Claude CLI / Pi Agent CLI / AGY CLI 的正常执行流程。若检测到 AGY 载荷或 `CODEBAR_CLIENT=agy-cli`，还会自动输出合法的 AGY JSON 兜底响应并默认将非阻塞请求超时收紧为 5 秒。

| 环境变量 | 默认值 | 说明 |
| :--- | :--- | :--- |
| `CODEBAR_URL` | `http://10.65.168.100:${CODEBAR_PORT:-17527}/hook`（AGY 默认 `/hook/agy`） | Hook 转发目标 URL |
| `CODEBAR_PORT` | `17527` | 未指定 `CODEBAR_URL` 时使用的默认端口 |
| `CODEBAR_CLIENT` | 空（AGY 脚本默认 `agy-cli`） | 可选附带 `X-Codebar-Client` 请求头（如 `claude-cli`、`pi-agent`、`agy-cli`） |
| `CODEBAR_HOOK_TOKEN` | 空 | 可选 `Authorization: Bearer <token>` 请求头（接入 Android 鉴权模式时使用） |
| `CODEBAR_HOOK_CONNECT_TIMEOUT` | `2` | TCP 连接超时（秒），服务未启动时快速失败不卡顿 |
| `CODEBAR_HOOK_MAX_TIME` | 非阻塞 `5` / 阻塞 `360`（AGY `310`） | 完整请求超时（秒）；未显式设置时按事件类型自动选择 |
| `CODEBAR_NO_PROXY` | `0` | 设为 `1` 时向 curl 传递 `--noproxy '*'` 绕过系统代理 |
| `CODEBAR_BLOCK_DANGEROUS` | `0` | 设为 `1` 时在 `agy-hook-forward.sh` 中对危险 `run_command` 开启浏览器审批 |
| `CODEBAR_AGY_BLOCK_TOOLS` | 空 | 逗号分隔的 AGY 工具名列表，命中 `PreToolUse` 时挂起等待浏览器审批 |

---

## HTTP 接口说明

| 方法与路径 | 说明 |
| :--- | :--- |
| `GET /` | Web 控制台界面 |
| `GET /health` | 服务健康检查与运行统计 |
| `POST /hook` | 接收 Hook JSON（自动区分 Claude / Pi / AGY；专用别名：`POST /hook/claude`、`POST /hook/pi`、`POST /hook/agy`、`POST /hooks`、`POST /api/hook`） |
| `GET /api/sessions` | 获取当前所有 Session 及其事件列表与老化配置 |
| `GET /api/sessions/:id` | 获取单个 Session 详情 |
| `DELETE /api/sessions/:id` | 手动移除指定 Session |
| `GET /api/events` | SSE 实时事件推送流 |
| `POST /api/pending/:id/respond` | 提交确认卡片响应并唤醒挂起的 `/hook` 请求 |
| `POST /response` | 兼容 `cc-island` 的确认响应接口（通过请求体中的 `popup_id` 匹配） |

---

## 快速体验与验收演示

### 方式一：Claude CLI / 混合仿真数据生成器（`scripts/demo-generator.py`）

内置了零依赖的 Python 3 仿真脚本 [scripts/demo-generator.py](scripts/demo-generator.py)，可模拟 Claude CLI 与混合场景的 Hook 推送与阻塞确认交互：

```bash
# 1. 启动服务并在浏览器打开 http://127.0.0.1:17527
./scripts/start.sh

# 2. 进入交互式演示菜单（手工选择触发不同场景，适合现场演示验收）
./scripts/demo-generator.py

# 或直接运行指定演示模式：
./scripts/demo-generator.py full        # 完整 Claude CLI 端到端流程（气泡流 -> AskUserQuestion -> PermissionRequest）
./scripts/demo-generator.py pi          # 完整 Pi Agent 原生事件端到端流程（session_start/input/tool_call/ask_user/permission_request）
./scripts/demo-generator.py multi       # 并发推送 3 个 Session（Claude CLI × 2 + Pi Agent CLI × 1）
./scripts/demo-generator.py ask         # 发送 AskUserQuestion 多题交互卡片（单选 + 多选），等待浏览器确认
./scripts/demo-generator.py permission  # 发送 PermissionRequest 权限审批卡片，等待浏览器允许/拒绝
./scripts/demo-generator.py elicitation # 发送 Elicitation 表单确认卡片
./scripts/demo-generator.py notify-ask  # 发送 Notification(type=ask) 询问卡片
./scripts/demo-generator.py aging       # 创建一个静默 Session，用于验收 5 分钟变灰与 8 分钟自动移除
./scripts/demo-generator.py status      # 查看服务端健康状态与当前 Session 摘要
```

### 方式二：Pi Agent 专用仿真事件发生器（`scripts/pi-demo-generator.py`）

[scripts/pi-demo-generator.py](scripts/pi-demo-generator.py) 专门模拟 Pi Coding Agent 原生协议事件（`session_start`、`model_select`、`input`、`before_agent_start`、`agent_start`、`turn_start`、`tool_call`、`tool_result`、`user_bash`、`ask_user`、`permission_request`、`session_before_compact`、`session_compact`、`turn_end`、`agent_end`、`session_shutdown`），推送至 `POST /hook/pi`，在浏览器侧边栏以紫色 **Pi Agent** 标识呈现：

```bash
# 进入 Pi Agent 交互式演示菜单
./scripts/pi-demo-generator.py

# 或直接运行指定子命令：
./scripts/pi-demo-generator.py full        # 完整 Pi Agent 端到端流程（含 ask_user 与 permission_request 阻塞确认）
./scripts/pi-demo-generator.py multi       # 并发推送 2 个 Pi Agent Session（含正常与 isError=true 失败气泡）
./scripts/pi-demo-generator.py ask         # 仅发送 Pi ask_user 交互卡片
./scripts/pi-demo-generator.py permission  # 仅发送 Pi permission_request 权限审批卡片
./scripts/pi-demo-generator.py tool-block  # 发送 Pi tool_call(blocking=true) 危险命令拦截卡片
./scripts/pi-demo-generator.py error       # 发送 Pi tool_result(isError=true) 错误气泡
./scripts/pi-demo-generator.py aging       # 创建静默 Pi Session 用于验收 5m 变灰 / 8m 自动删除
./scripts/pi-demo-generator.py status      # 按 Pi / Claude 分类查看服务端 Session 状态
```

> 提示：如需快速验收「变灰 + 自动删除」效果，可用短阈值重启服务后再执行 `aging`：
> ```bash
> CODEBAR_DIM_AFTER_SECS=15 CODEBAR_EXPIRE_AFTER_SECS=30 ./scripts/restart.sh
> ./scripts/demo-generator.py aging
> ./scripts/pi-demo-generator.py aging
> ```

### 方式三：Antigravity (`agy`) 专用仿真事件发生器（`scripts/agy-demo-generator.py`）

[scripts/agy-demo-generator.py](scripts/agy-demo-generator.py) 模拟 AGY 原生 protojson 生命周期事件（`SessionStart`、`PreInvocation`、`PreToolUse`、`PostToolUse`、`PostInvocation`、`Stop`），推送至 `POST /hook/agy`：

```bash
./scripts/agy-demo-generator.py passive     # 推送完整 AGY 非阻塞生命周期与工具配对流
./scripts/agy-demo-generator.py full        # 非阻塞流 + 危险命令 PreToolUse 审批卡片
./scripts/agy-demo-generator.py tool-block  # 仅发送危险命令审批卡片
./scripts/agy-demo-generator.py error       # 发送 PostToolUse(error=...) 错误气泡演示
./scripts/agy-demo-generator.py status      # 查看服务端 AGY 会话摘要
```

### 方式四：使用 `curl` 手工推送

启动服务后，也可直接使用 `curl` 模拟 CLI 推送普通事件及阻塞的 `AskUserQuestion` 事件：

```bash
# 1. 推送 SessionStart 与 PreToolUse 事件
curl -s -X POST http://127.0.0.1:17527/hook \
  -H "Content-Type: application/json" \
  -d '{
    "session_id": "demo-session-01",
    "hook_event_name": "SessionStart",
    "cwd": "/workspace/codebar"
  }'

curl -s -X POST http://127.0.0.1:17527/hook \
  -H "Content-Type: application/json" \
  -d '{
    "session_id": "demo-session-01",
    "hook_event_name": "PreToolUse",
    "tool_name": "Bash",
    "tool_input": { "command": "cargo test" }
  }'

# 2. 推送 AskUserQuestion 事件（该 curl 会挂起等待，打开浏览器 http://127.0.0.1:17527 在卡片上确认后即返回结果）
curl -s --max-time 320 -X POST http://127.0.0.1:17527/hook \
  -H "Content-Type: application/json" \
  -d '{
    "session_id": "demo-session-01",
    "hook_event_name": "PermissionRequest",
    "tool_name": "AskUserQuestion",
    "cwd": "/workspace/codebar",
    "tool_input": {
      "questions": [
        {
          "header": "部署方式",
          "question": "希望使用哪种方式部署到 Linux 服务器?",
          "multiSelect": false,
          "options": [
            { "label": "直接运行二进制", "description": "使用 scripts/start.sh 守护运行" },
            { "label": "Systemd 服务", "description": "托管给 systemd 自动重启" }
          ]
        }
      ]
    }
  }'
```

---

## 运行测试

```bash
# 前端单元测试（渲染管线、diff、Markdown 双条件检测、载荷预算、jq 命令生成）
cd web && npm test

# Rust 集成测试（协议解析、SSE、阻塞确认、优雅停机、Hook 仿真）
cargo test
```

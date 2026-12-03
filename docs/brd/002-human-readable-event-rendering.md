# BRD-002: Hook 事件消息的人性化美化渲染（三层呈现）

| 项 | 内容 |
| :--- | :--- |
| 文档状态 | Draft（待评审） |
| 创建日期 | 2026-12-03 |
| 关联文档 | [001-init-project.md](001-init-project.md) |
| 核心思路 | **在页面上美化 JSON 消息，增强可读性 for human** —— 三层呈现是达成此目标的手段，而非目的 |

---

## 1. 背景

当前 `static/index.html` 已能按 Session 以气泡流展示 Claude CLI / Pi Agent CLI 推送的 Hook 事件，但对消息主体的呈现高度依赖原始 JSON：

- `tool_input` / `tool_response` 直接以 `JSON.stringify` 输出，人类阅读成本高（如 Bash 命令、文件 diff、Grep 命中结果被淹没在 JSON 结构里）；
- 决策信息（`permissionDecision` / `decision` / `reason`）与普通字段混排，一眼无法识别「这条事件被拒了、为什么被拒」；
- 超长响应（如 Read 工具返回数百行文件内容）无长度预算控制，铺满屏幕。

### 参考资料

- Hooks 参考（事件清单、输入/输出 JSON schema、HTTP hook）：<https://code.claude.com/docs/en/hooks>
- Hooks 实践指南（matcher、notification 类型、jq 用法）：<https://code.claude.com/docs/en/hooks-guide>
- 无头模式 / `--output-format stream-json`：<https://code.claude.com/docs/en/headless>

## 2. 目标与非目标

### 目标

- **G1**：每条 Hook 事件的 JSON 载荷被渲染为结构化、分区、可扫读的 UI，核心信息（谁、做了什么、结果/决策）3 秒内可读。
- **G2**：按 tool 类型定制主体区渲染（命令高亮、diff 着色、命中列表等），覆盖高频 tool；未识别 tool 有优雅兜底。
- **G3**：超长载荷不破坏页面体验（折叠、预览、按需展开）。
- **G4**：为运维/排查场景提供一键复制（原始 JSON、等价 jq 命令）。

### 非目标

- 不改变服务端协议与 `/hook` 数据流（渲染层改造，服务端仅按需透传字段）。
- 不接入 headless `--output-format stream-json` 作为新数据源（其文档仅作为字段语义参考，见澄清 D5）。
- 不做历史持久化 / 检索（沿用现有内存 + 老化清理模型）。
- 不改造确认卡片（AskUserQuestion / PermissionRequest 审批交互）本身，仅统一其视觉规范。

## 3. 术语

| 术语 | 含义 |
| :--- | :--- |
| 事件（Event） | 一次 Hook 推送，对应 `POST /hook` 的一条 `HookInput` |
| 决策（Decision） | `permissionDecision` / `permission_decision` / `decision` / `reason` 等审批结论字段 |
| 主体区 | 事件卡中按 tool 类型定制的核心内容区 |
| 兜底区 | 未被结构化渲染的字段统一折叠为「原始 JSON」的区域 |

---

## 4. 功能需求

### FR-1 第 1 层：事件流时间线

事件天然时序，时间线取代「JSON 列表」式平铺：

```text
10:23:41  ● PreToolUse    Bash      rm -rf /tmp/build
10:23:41  ● PostToolUse   Bash      exit 0
10:23:42  ▲ PreToolUse    Bash      denied            ← 红色高亮
```

- **FR-1.1** 每行组成：`时间 · 事件类型（色标 ●/▲）· tool_name · 一句话摘要 · 状态徽标`。
- **FR-1.2** 事件类型固定配色（见 §5 颜色映射表），同一事件类型全站一致。
- **FR-1.3** deny / block / deny决策事件：红色高亮 + 状态徽标，行内视觉置顶强度（保持时间顺序，不做全局重排；快速定位交给 FR-1.5 过滤器，见澄清 D3）。
- **FR-1.4** 默认折叠：同一 Session 的连续同类事件收成一段（如连续 10 条 Read 收为「Read × 10」），可展开。
- **FR-1.5** 顶部过滤器，可组合：
  - 只看 deny / block；
  - 按 tool_name；
  - 按路径 / 命令关键词；
  - 时间范围。
- **FR-1.6** 摘要规则复用服务端已有 `summarize` 逻辑（一句话），无摘要能力的事件回退到 `hook_event_name + tool_name`。

### FR-2 第 2 层：事件卡（结构化，非一坨 JSON）

点击时间线行 → 右侧抽屉打开事件卡，字段分区展示：

```text
┌ PreToolUse · Bash ─────────────────────────── DENY ┐
│ 原因   Destructive command blocked by hook        │  ← 置顶，红底
│ 命令   rm -rf /tmp/build                          │  ← 代码块高亮
│ cwd    /home/jon/opensource/x                     │
│ session a1b2… · 10:23:41 · transcript →           │
│ [原始 JSON ▸]                                      │  ← 兜底区，折叠
└───────────────────────────────────────────────────┘
```

**FR-2.1 决策区置顶**：`permissionDecision` / `decision` / `reason` 提取为色块 + 一句话（allow=绿 / deny=红 / ask=黄），置于卡片顶部。

**FR-2.2 主体区按 tool 定制**（可读性提升最大处）：

| tool | 渲染规则 |
| :--- | :--- |
| Bash | 命令代码块（**Shiki** 语法高亮，见 D1）+ `cwd` + 是否后台（`run_in_background`） |
| Read / Write / Edit | 文件路径 + 行级 diff（`old_string` / `new_string` 直接做 diff 着色，**不以 JSON 显示**）+ 行号（`file_path` / `edits` 数组兼容） |
| Grep / Glob | `pattern` + 命中列表（可点开行号） |
| Task / Agent | agent 类型（`subagent_type`）+ prompt 首段 + 子任务描述 |
| WebFetch / WebSearch | URL / query + 结果摘要 |
| `mcp__*` | server 名 + method（去掉 `mcp__<server>__` 前缀）+ 参数摘要表 |
| 未知 tool | 兜底区规则（FR-2.3） |

**FR-2.3 兜底区**：未被上述规则识别的字段，统一折叠为「原始 JSON」，点击展开为可高亮、可折叠的 JSON 树，直接引入 react-json-view（或同等 JSON 树组件，见 D1）。

**FR-2.4 元信息行**：卡片底部固定展示 `session_id（截断）· 时间戳 · transcript_path`（若 CLI 推送了该字段，落在 `extra` 中透传；本期内为纯展示不跳转，见澄清 D4）。

### FR-3 第 3 层：原始载荷

针对 `tool_response` 等巨型字段：

- **FR-3.1** 默认仅显示：载荷长度（字节数/行数）+ 首行预览 + 「展开全文」按钮；不得默认铺开数百行。
- **FR-3.2** 长度阈值：超过阈值（默认 2 KB 或 50 行，可配置）自动折叠。
- **FR-3.3** 提供一键复制：**「复制原始 JSON」** 与 **「复制等价 jq 命令」**（如 `jq '.tool_response.stdout'`，运维最常用）。
- **FR-3.4** 特例：若载荷是 Claude 消息 `content` 数组（`[{type:"text",text:...}, {type:"image",...}]`），渲染为正常消息气泡（text 直接显示、image 显示占位/预览），而不是 JSON。
- **FR-3.5** Markdown 字段渲染【2026-12-03 补充】：当 JSON 字段的字符串值为 Markdown 格式（如 `originalFile`、`content`、`text` 等字段的值，或 `file_path` 以 `.md` 结尾的 Read 结果）时，渲染为 Markdown 排版（标题/列表/表格，围栏代码块走 Shiki 高亮），而非转义字符串：
  - 检测采用**双条件**：字段名白名单 + Markdown 格式特征（标题行、围栏代码块等），防止把含 `#` 注释的普通文本（如 shell 输出）误判为 Markdown；
  - 卡片内提供「**原文 / Markdown**」一键切换，默认按检测结果渲染；
  - Markdown 渲染必须经 XSS 净化（如 DOMPurify），禁止原始 HTML 注入。

### FR-4 其他事件的通用处理

「其他 event 类似处理」明确化为统一渲染管线，所有事件类型走同一流程：

```text
原始 HookInput JSON
  → ① 决策/状态提取（decision / reason / error / stop_reason）
  → ② tool 定向渲染（命中 FR-2.2 表则结构化，否则兜底）
  → ③ 大载荷预算控制（FR-3）
  → ④ 剩余字段 → 兜底区原始 JSON
```

- **FR-4.1** Notification：按 `notification_type` 分类渲染（见 hooks-guide 的类型清单），message 直接展示。
- **FR-4.2** SessionStart / Stop / SessionEnd / PreCompact 等生命周期事件：以纯文本摘要为主体，无 tool 主体区。
- **FR-4.3** UserPromptSubmit / Pi `input`：prompt 文本直接展示为消息气泡（同 FR-3.4 风格）。
- **FR-4.4** PostToolUseFailure / `isError`：红色徽标 + `error` 字段置顶，复用决策区样式。
- **FR-4.5** Pi Agent 事件（`tool_call` / `tool_result` / `ask_user` 等）：字段别名已由服务端归一化（`toolName`/`input`/`result`/`details`），渲染规则与 Claude 事件共用 FR-2.2 表。

## 5. 事件颜色映射

原稿只定义 5 类，澄清扩展为完整映射（同一类型固定色，全站一致）：

| 类别 | 颜色 | 覆盖 |
| :--- | :--- | :--- |
| Bash | 橙 | Bash、Pi `user_bash` |
| Edit/Write | 蓝 | Edit、Write、NotebookEdit、MultiEdit |
| Read | 灰 | Read、Glob、Grep（查询类只读） |
| Web | 青色 | WebFetch、WebSearch |
| Task/Agent | 紫 | Task、SubagentStart/Stop、Pi `agent_start`/`agent_end` |
| deny / block / isError | 红 | 任何带拒绝决策或错误的事件（跨色标，优先级最高） |
| Notification / ask | 黄 | Notification（ask 类型）、PermissionRequest、Elicitation |
| 生命周期 | 淡绿 | SessionStart、SessionEnd、Stop、PreCompact/PostCompact、Pi `session_*`、`turn_*` |
| 未知 | 中性灰 | 未识别事件 |

**FR-5.1** 决策色（红/黄）优先级高于工具类别色：一条 Bash 事件被 deny 时，色标与徽标以红色呈现，工具类别退为次要标识。

## 6. 澄清决策记录

| # | 原稿模糊点 | 澄清决策 |
| :--- | :--- | :--- |
| D1 | 提到 Shiki / react-json-view，但本项目当前是零构建单文件 `index.html` | **【已决策 2026-12-03】直接引入前端构建链**：Vite + npm + **Shiki**（语法高亮）+ react-json-view（JSON 树）。构建产物仍内嵌进 Rust 二进制（替换现有 `include_str!("../static/index.html")`），**单二进制部署、零运行时依赖的目标不变**（001 BRD），仅增加构建期依赖 |
| D2 | 颜色只定义 5 类，覆盖不了全部事件 | 扩展为 §5 完整映射表；决策色优先级最高（FR-5.1） |
| D3 | 「denied ← 红色置顶」语义不明（重排 or 高亮？） | 保持时间线顺序不变，红色高亮 + 徽标表达「置顶强度」；「只看 deny/block」过滤器负责快速定位。理由：重排破坏时序心智模型 |
| D4 | 卡片中的 `transcript →` 链接 | 服务端当前未存储 `transcript_path` 字段（CLI 会推送，现落在 `extra` 中）。本期仅透传展示，不做文件跳转；跳转/打开 transcript 作为 P2 需求 |
| D5 | 参考链接含 headless `stream-json` | 仅作字段语义参考；数据源仍为 Hooks HTTP push，本 BRD 不接入 stream-json |
| D6 | 原稿只提 Claude 事件，Pi Agent 是否覆盖？ | 覆盖。Pi 字段已由服务端别名归一化，共用同一渲染管线（FR-4.5）；Pi 专属事件（`user_bash` 等）在 §5 表中补色 |
| D7 | 「渲染成消息气泡」与现有气泡流是否冲突？ | 不冲突。FR-3.4 指的是**事件卡内部**将 content 数组渲染为气泡样式；外层 Session 气泡流结构不变（本期仅增强其单行摘要） |
| D8 | 「复制等价 jq 命令」的具体形态 | 生成基于事件根路径的可执行命令，如 `echo '<json>' \| jq '.tool_response'`，复制后可直接粘贴终端复现字段提取 |
| D9 | JSON 属性值为 Markdown（如 `originalFile`）时如何展示？ | 格式感知渲染：**字段名白名单 + Markdown 特征**双条件命中才按 Markdown 排版，附「原文/Markdown」切换与 XSS 净化（FR-3.5，验收见 AC-10） |

## 7. 数据依赖（现状对照）

| 渲染所需 | 服务端现状 | 动作 |
| :--- | :--- | :--- |
| `tool_input` / `tool_response` / `cwd` / `tool_name` / `hook_event_name` / `session_id` | ✅ `HookInput` 已有（`protocol.rs:52-92`） | 无 |
| Pi 别名归一化（`toolName`/`input`/`result`/`details`） | ✅ 已支持 | 无 |
| 决策字段（`permission_decision` / `decision` / `reason`） | ✅ 已有 | 无 |
| `transcript_path` | ⚠️ 未显式建模，落入 `extra` flatten | 前端从 `extra` 透传展示（FR-2.4） |
| 事件时间戳 | ⚠️ 依赖接收时刻，非 CLI 侧事件时刻 | 接收时刻满足本期需求；CLI 侧时间戳透传作为 P2 |
| 前端资产内嵌 | ⚠️ 现为单文件 `include_str!("../static/index.html")`（`server.rs:33`） | 改为嵌入构建链产物（如 `static/dist/`），需同步调整 `server.rs` 与 `build.sh` |

## 8. 非功能需求

- **NFR-1 构建链与内嵌**：引入 Vite 构建链（D1 决策）；构建产物仍内嵌进 Rust 二进制，保持**单二进制、零运行时依赖**的部署形态（001 BRD 目标），仅新增 Node 构建期依赖；`scripts/build.sh` 需串联前端构建与 cargo 编译。
- **NFR-2 性能**：500 条事件的 Session（现有 `max-events-per-session` 上限）滚动与过滤不卡顿；JSON 树展开懒渲染。
- **NFR-3 载荷预算**：单事件卡默认渲染上限遵循 FR-3.2 阈值，防止超大 `tool_response` 冻结页面。
- **NFR-4 双客户端一致**：Claude / Pi 事件渲染体验一致，仅 Agent 徽标区分（沿用现有橙/紫标识）。
- **NFR-5 兼容演进**：未知事件、未知字段必须走兜底区，禁止白屏或渲染报错（向前兼容新 hook 类型）。

## 9. 验收标准

| # | 场景 | 期望 |
| :--- | :--- | :--- |
| AC-1 | 推送 `PreToolUse(Bash)` 且 hook 返回 deny | 时间线行红色高亮 + DENY 徽标；卡片顶部红色决策区显示 reason；命令以高亮代码块展示 |
| AC-2 | 推送 `PreToolUse(Edit)` 含 `old_string`/`new_string` | 卡片主体为行级 diff 着色视图，非 JSON 文本 |
| AC-3 | 推送 `PostToolUse(Bash)` 返回 >2KB `stdout` | 第 3 层默认折叠：显示长度 + 首行 + 展开按钮；复制 jq 命令粘贴终端可执行并输出正确字段 |
| AC-4 | 推送 `tool_response` 为 content 数组（text + image） | 渲染为消息气泡而非 JSON |
| AC-5 | 推送未识别的 tool / 自定义事件 | 页面正常渲染，未知字段全部收纳于折叠「原始 JSON」区，无报错 |
| AC-6 | 同一 Session 连续 10 条 Read | 时间线折叠为一段「Read × 10」，可展开 |
| AC-7 | 组合过滤器「只看 deny + tool_name=Bash」 | 仅显示符合条件的行 |
| AC-8 | Pi Agent `tool_call` 危险命令事件 | 渲染与 Claude Bash deny 一致（红色决策区 + 命令高亮），Agent 徽标为紫色 Pi |
| AC-9 | 500 条事件 Session 下操作过滤器 | 无可感知卡顿（<100ms 交互响应） |
| AC-10 | 推送 `Read(.md 文件)` 事件，`tool_response` 含 Markdown 内容；另推送含 `#` 注释的 Bash 输出 | 前者以 Markdown 排版渲染且可一键切回原文；后者保持纯文本，`#` 不被误渲染为标题 |

## 10. 建议里程碑

| 阶段 | 内容 |
| :--- | :--- |
| M0 | 构建链搭建：Vite + npm 初始化、Shiki 与 react-json-view 引入、构建产物内嵌二进制、`build.sh` 串联（D1、NFR-1、§7 资产内嵌） |
| M1 | 渲染管线重构：决策提取 + 兜底区统一（FR-4、FR-2.3），替换现有裸 `JSON.stringify` |
| M2 | tool 定向渲染：Bash / Edit / Read / Grep / mcp__*（FR-2.2 表）+ 第 3 层载荷预算与复制（FR-3） |
| M3 | 时间线体验：颜色映射、折叠分组、过滤器（FR-1、§5） |
| M4 | content 数组气泡渲染、Pi 事件对齐验证、验收清单全量回归（FR-3.4、AC-1~9） |

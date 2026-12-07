# CodeBar Android

整条链路只需手机上的 CodeBar 服务。电脑上的 Claude Code、Pi 或其他 HTTP 客户端将 Hook JSON 直接发送到手机。Android 接收并记录事件，通过 SSE 更新应用内的会话界面，处理审批，并通过原 HTTP 请求返回结果。电脑只承担 Hook 发送端的角色。

手机与电脑需要处在可互通的可信私有网络。LAN Hook 入口与桌面 CodeBar 一致**不带鉴权**：同一网络内的任何设备都可以发送 Hook 事件并在应用内处理审批。请勿将端口转发到公网，也不要在不可信的访客网络中使用。

## 构建调试 APK

准备 JDK 17、Android SDK Platform 35、NDK `27.2.12479018`、Node.js 与 npm，以及 Rust 工具链。将 `ANDROID_HOME` 指向 Android SDK，或在本目录的 `local.properties` 设置 `sdk.dir`。默认 APK 面向 Android 8.0（API 26）及以上的 `arm64-v8a` 设备。

在仓库根目录执行以下命令，Gradle 会构建 Android Web 资源和 Rust JNI 库，再打包 APK。

```sh
rustup target add aarch64-linux-android
cargo install cargo-ndk
cd andriod
./gradlew assembleDebug
```

构建完成后，可通过 `adb install -r app/build/outputs/apk/debug/app-debug.apk` 安装到已连接的设备。使用 x86_64 模拟器时，先添加 Rust target `x86_64-linux-android`，再用 `./gradlew assembleDebug -PcodebarAbis=x86_64` 打包对应 ABI。

## 获取 Hook 地址

1. 打开 CodeBar Android，确认监听端口并启动服务。默认端口为 `17527`。
2. 从应用复制 LAN Hook 地址。Claude 使用 `/hook/claude`，Pi 使用 `/hook/pi`，Antigravity (AGY) 使用 `/hook/agy`。例如 `http://192.168.1.42:17527/hook/claude`。
3. 保持服务运行，直接发送 HTTP 请求，或按下方步骤配置 Claude Code 和 Pi。换网导致手机地址变化时，更新发送端的 URL。

## 直接发送 HTTP Hook

任何 HTTP 客户端都可向手机的 `/hook/claude`、`/hook/pi` 或 `/hook/agy` 发送 `POST`，请求体为 Hook JSON，无需请求头或令牌。

用 Bash 或 Zsh 运行下面的命令可发送一个 Claude 测试事件。替换为应用显示的 URL。HTTP 2xx 表示接收成功，应用中会出现 `android-hook-smoke` 会话。

```sh
curl --noproxy '*' --connect-timeout 2 --max-time 5 --include \
  --header 'Content-Type: application/json' \
  --data-binary '{"session_id":"android-hook-smoke","hook_event_name":"SessionStart"}' \
  'http://192.168.1.42:17527/hook/claude'
```

## Claude Code

如果希望在 Android 时间线中看到 Claude 工具调用前的助手文本，可以使用下方可选的转发脚本。Claude 在每次 Hook 触发时调用一次脚本，脚本读取本机 transcript（如适用）、把事件直接发送给手机、返回 Hook 响应后退出。脚本使用 macOS、Linux 或 WSL 上的 Python 3.10 及以上版本，只需标准库。

1. 在电脑上创建仅当前用户可访问的连接文件。先确认该路径尚无连接文件，再从仓库根目录执行以下命令。

   ```sh
   mkdir -p "$HOME/.config/codebar"
   install -m 600 andriod/hooks/connection.example.json "$HOME/.config/codebar/android-hook.json"
   ```

2. 用编辑器打开 `~/.config/codebar/android-hook.json`，把 `url` 和 `token` 替换为应用显示的 Claude URL 和令牌。也可以在启动 Claude 的环境中用 `CODEBAR_ANDROID_HOOK_CONFIG` 指定其他连接文件路径。保存后确认文件权限为 `0600`。
3. 复制 [Claude Hook 示例](hooks/claude-hooks.example.json) 到自己选定的配置路径，把每条 `command` 中的脚本路径改为本机绝对路径。在终端启动 `claude --settings /path/to/claude-hooks.json` 加载配置。若要长期启用，可手动把示例中的 `hooks` 合并到 `~/.claude/settings.json`，保留已有的其他设置。若已配置桌面 CodeBar 审批 Hook，请为该会话选择一个审批端点。
4. 发起一个带工具调用的会话，在应用内查看模型发言和工具事件。出现等待审批的卡片时，可以直接在手机上处理。

转发器把 Android 返回的成功响应原样写到 stdout。普通请求限时 5 秒，审批类请求限时 310 秒，TCP 连接限时 2 秒。网络失败或服务返回非 2xx 时，转发器在 stderr 提示并正常退出，让 Claude 按自身流程继续。

`PreToolUse` 最多读取 256 KiB 的本地 transcript，并转发其中最近 20 条完整的主会话 assistant 文本，每条最多 8,000 字符。`Stop` 的结论使用原有的 `last_assistant_message` 字段。Hook 请求会移除本机 transcript 路径字段。成功转发后才提交读取位置，游标保存在连接文件同目录的私有 `android-hook-cursors/` 目录中。

## Pi

1. 手动安装 [Pi 扩展](../config/pi-codebar-extension.ts)，将它放在 `~/.pi/agent/extensions/codebar.ts` 或项目的 `.pi/extensions/codebar.ts`。已有 CodeBar 扩展的用户可以更新现有文件。
2. 在启动 Pi 的同一终端设置 URL，并读入应用显示的令牌。以下命令适用于 Bash 和 Zsh。`read -rs` 会隐藏输入，也可避免把令牌写入命令历史。

   ```sh
   export CODEBAR_PI_HOOK_URL='http://192.168.1.42:17527/hook/pi'
   read -rs CODEBAR_HOOK_TOKEN
   printf '\n'
   export CODEBAR_HOOK_TOKEN
   pi
   ```

3. 检查应用中是否出现 Pi 会话。扩展继续使用已有的 `CODEBAR_BLOCK_DANGEROUS` 选项和审批逻辑。`CODEBAR_HOOK_TOKEN` 为空时会省略 Authorization 请求头，可继续接入现有桌面服务。

## Antigravity (AGY)

1. 创建 AGY 专用私有连接文件（`0600` 权限），将 `url` 指向手机的 `/hook/agy`（例如 `http://192.168.1.42:17527/hook/agy`），若开启了令牌鉴权一并填入 `token`（无鉴权时 `token` 可留空字符串 `""`）：

   ```sh
   mkdir -p "$HOME/.config/codebar"
   install -m 600 andriod/hooks/connection.example.json "$HOME/.config/codebar/android-agy-hook.json"
   ```

2. 参考 [AGY Hook 示例](hooks/agy-hooks.example.json) 合并到 `~/.gemini/config/hooks.json` 或项目的 `.agents/hooks.json`，并将脚本路径替换为本机绝对路径。
3. 转发脚本 [agy-forward.py](hooks/agy-forward.py) 会在 `PreToolUse` 时增量读取 AGY `transcript.jsonl` 中的 `PLANNER_RESPONSE` 文本并附带 `codebar_narratives`；开启 `CODEBAR_BLOCK_DANGEROUS=1` 或 `CODEBAR_AGY_BLOCK_TOOLS` 时可直接在手机上审批危险工具调用。网络异常或服务停止时自动输出合法 AGY JSON 并正常退出。

## 排查连接

- 在电脑上直接运行以下测试。它使用上文的 Claude 连接文件，在 Android 中会生成一个 `android-hook-smoke` 测试会话。成功时终端会输出 Hook 响应。

  ```sh
  printf '%s\n' '{"session_id":"android-hook-smoke","hook_event_name":"SessionStart"}' \
    | python3 -I andriod/hooks/claude-forward.py
  ```

- 如果显示 `HTTP 401`，核对当前安装显示的令牌和配置文件。`HTTP 404` 时核对 URL 末尾的 `/hook/claude` 或 `/hook/pi`，以及手机的实际监听端口。
- 如果连接超时或被拒绝，先确认 Android 服务处于运行状态。确认手机与电脑的网络能互通，并检查访客网络隔离、防火墙或 VPN 路由。电脑应使用手机的 LAN 地址。应用的控制台和审批页面从应用内打开。

## 本地转发验证

以下命令从仓库根目录运行。测试使用临时连接文件与回环 HTTP 接收器。

```sh
python3 -I -B -m unittest discover -s andriod/hooks -p 'test_claude_forward.py'
python3 -I -B -m unittest discover -s andriod/hooks -p 'test_agy_forward.py'
node --test andriod/hooks/test-pi-extension.mjs
```

Pi 验证需要支持直接加载 TypeScript 的 Node.js（例如 22.18 或更新版本）。

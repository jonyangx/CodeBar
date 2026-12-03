#!/usr/bin/env python3
"""
Codebar 仿真数据生成器（Claude CLI / Pi Agent CLI Hook Demo Generator）

零第三方依赖（仅使用 Python 3 标准库），支持：
- 交互式菜单手动触发各类事件，便于现场演示与验收
- 完整端到端 Claude CLI 流程（含 AskUserQuestion / PermissionRequest HTTP 挂起等待与用户确认后继续）
- 多 Session 并发事件气泡流（Claude CLI + Pi Agent CLI）
- 单项阻塞交互卡片测试（AskUserQuestion / PermissionRequest / Elicitation / Notification ask）
- Session 5 分钟变灰 / 8 分钟自动删除演示辅助

示例:
  ./scripts/demo-generator.py                  # 进入交互式演示菜单
  ./scripts/demo-generator.py full             # 运行完整端到端验收演示（含浏览器卡片确认）
  ./scripts/demo-generator.py multi            # 推送 3 个并发 Session 仿真气泡流
  ./scripts/demo-generator.py ask              # 仅发送 AskUserQuestion 阻塞卡片
  ./scripts/demo-generator.py permission       # 仅发送 PermissionRequest 权限审批卡片
  ./scripts/demo-generator.py aging            # 推送一个静默 Session 用于验收变灰/移除
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid
from datetime import datetime, timezone
from typing import Any


# ANSI colors (auto-disabled when stdout is not a tty)
USE_COLOR = sys.stdout.isatty()


def c(code: str, text: str) -> str:
    return f"\033[{code}m{text}\033[0m" if USE_COLOR else text


def info(msg: str) -> None:
    print(f"{c('36', '[INFO]')} {msg}")


def ok(msg: str) -> None:
    print(f"{c('32', '[OK]  ')} {msg}")


def warn(msg: str) -> None:
    print(f"{c('33', '[WAIT]')} {msg}")


def err(msg: str) -> None:
    print(f"{c('31', '[ERR] ')} {msg}", file=sys.stderr)


def banner(title: str) -> None:
    line = "─" * 62
    print(f"\n{c('1;34', line)}\n{c('1;37', '  ' + title)}\n{c('1;34', line)}")


class CodebarClient:
    def __init__(self, base_url: str, timeout: int = 360) -> None:
        self.base_url = base_url.rstrip("/")
        self.timeout = timeout

    def health(self) -> dict[str, Any]:
        req = urllib.request.Request(f"{self.base_url}/health", method="GET")
        with urllib.request.urlopen(req, timeout=5) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def sessions(self) -> dict[str, Any]:
        req = urllib.request.Request(f"{self.base_url}/api/sessions", method="GET")
        with urllib.request.urlopen(req, timeout=5) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def post_hook(
        self,
        payload: dict[str, Any],
        path: str = "/hook",
        blocking: bool = False,
    ) -> dict[str, Any]:
        url = f"{self.base_url}{path}"
        data = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        req = urllib.request.Request(
            url,
            data=data,
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        ev = payload.get("hook_event_name") or payload.get("event") or "Unknown"
        sid = payload.get("session_id", "default")
        tool = payload.get("tool_name")
        tag = f"{ev}({tool})" if tool else ev

        if blocking:
            warn(
                f"[{sid}] 发送阻塞事件 {c('1;33', tag)} -> HTTP 请求将挂起等待（超时 {self.timeout}s）"
            )
            warn(f"👉 请在浏览器打开 {c('4;36', self.base_url)} 找到对应卡片完成确认！")
        else:
            info(f"[{sid}] POST {path} -> {c('1;36', tag)}")

        t0 = time.monotonic()
        req_timeout = self.timeout if blocking else 15
        with urllib.request.urlopen(req, timeout=req_timeout) as resp:
            body = json.loads(resp.read().decode("utf-8"))
        elapsed = time.monotonic() - t0

        if blocking:
            ok(f"[{sid}] 收到浏览器确认响应（耗时 {elapsed:.2f}s）：")
            print(c("90", json.dumps(body, ensure_ascii=False, indent=2)))
        else:
            ok(
                f"[{sid}] {tag} 已处理 ({elapsed * 1000:.0f}ms, continue={body.get('continue')})"
            )
        return body


def make_session_id(prefix: str = "claude-demo") -> str:
    return f"{prefix}-{uuid.uuid4().hex[:6]}"


class TranscriptSim:
    """模拟 Claude Code transcript JSONL（assistant 正文条目），供服务端增量 tail 演示。

    每次 append_narration 返回文件路径；服务端在收到携带 transcript_path 的
    PreToolUse 时增量读取新写入的叙事行（优先级 3）。
    """

    def __init__(self) -> None:
        fd, self.path = tempfile.mkstemp(prefix="codebar-demo-transcript-", suffix=".jsonl")
        os.close(fd)
        self._seq = 0

    def append_narration(self, text: str) -> str:
        self._seq += 1
        entry = {
            "type": "assistant",
            "uuid": f"demo-{self._seq}-{uuid.uuid4().hex[:8]}",
            "isSidechain": False,
            "timestamp": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3] + "Z",
            "message": {"role": "assistant", "content": [{"type": "text", "text": text}]},
        }
        with open(self.path, "a", encoding="utf-8") as f:
            f.write(json.dumps(entry, ensure_ascii=False) + "\n")
        return self.path

    def cleanup(self) -> None:
        try:
            os.unlink(self.path)
        except OSError:
            pass


def check_server_or_exit(client: CodebarClient) -> dict[str, Any]:
    try:
        h = client.health()
        ok(
            f"已连接 Codebar ({client.base_url}) | sessions={h.get('sessions')} "
            f"pending={h.get('pending')} wait_timeout={h.get('wait_timeout_secs')}s "
            f"dim={h.get('dim_after_secs')}s expire={h.get('expire_after_secs')}s"
        )
        return h
    except Exception as e:
        err(f"无法连接 Codebar 服务 {client.base_url}: {e}")
        err("请先启动服务：./scripts/start.sh")
        sys.exit(1)


def scenario_full(client: CodebarClient, session_id: str, delay: float) -> None:
    """完整的 Claude CLI 端到端演示：叙事气泡 -> 工具配对行 -> AskUserQuestion 阻塞确认 -> PermissionRequest 审批 -> Stop 结论"""
    cwd = "/home/dev/projects/payment-service"
    banner(f"完整端到端验收演示 | Session: {session_id}")
    transcript = TranscriptSim()

    # 1. SessionStart
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "SessionStart",
            "cwd": cwd,
            "permission_mode": "default",
            "transcript_path": transcript.path,
        }
    )
    time.sleep(delay)

    # 2. UserPromptSubmit
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "UserPromptSubmit",
            "cwd": cwd,
            "prompt": "请帮我重构订单退款模块，并给出部署配置方案，最后执行构建验证。",
        }
    )
    time.sleep(delay)

    # 3. 模型叙事（写入 transcript，服务端在下一条 PreToolUse 时增量消费）
    narration_path = transcript.append_narration("我先读一下退款模块的现状，找出需要重构的函数和依赖关系。")

    # 4. PreToolUse + PostToolUse (Read, tool_use_id 配对)
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "PreToolUse",
            "cwd": cwd,
            "tool_name": "Read",
            "tool_use_id": "toolu_demo_01",
            "transcript_path": narration_path,
            "tool_input": {"file_path": f"{cwd}/src/refund.rs"},
        }
    )
    time.sleep(delay)
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "PostToolUse",
            "cwd": cwd,
            "tool_name": "Read",
            "tool_use_id": "toolu_demo_01",
            "tool_input": {"file_path": f"{cwd}/src/refund.rs"},
            "tool_response": {
                "output": "pub async fn process_refund(order_id: &str) -> Result<RefundReceipt> { ... }",
                "is_error": False,
            },
        }
    )
    time.sleep(delay)

    # 4. SubagentStart / SubagentStop
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "SubagentStart",
            "cwd": cwd,
            "subagent_id": "sub-explore-01",
            "subagent_type": "Explore",
            "prompt": "扫描所有调用 process_refund 的上游服务和单元测试",
        }
    )
    time.sleep(delay)
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "SubagentStop",
            "cwd": cwd,
            "subagent_id": "sub-explore-01",
            "subagent_type": "Explore",
            "result_summary": "定位到 4 个上游调用点及 12 个相关测试用例",
            "duration_ms": 1840,
        }
    )
    time.sleep(delay)

    # 5. Notification (plain info)
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "Notification",
            "cwd": cwd,
            "notification_data": {
                "type": "info",
                "message": "代码依赖分析已完成，准备向用户确认重构与发布策略",
            },
        }
    )
    time.sleep(delay)

    # 6. Blocking AskUserQuestion (PermissionRequest + AskUserQuestion)
    ask_resp = client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "PermissionRequest",
            "tool_name": "AskUserQuestion",
            "cwd": cwd,
            "tool_input": {
                "questions": [
                    {
                        "header": "事务策略",
                        "question": "退款重试采用哪种一致性方案?",
                        "multiSelect": False,
                        "options": [
                            {
                                "label": "本地消息表 + 定时补偿",
                                "description": "零额外中间件依赖，落地简单可靠",
                            },
                            {
                                "label": "Saga 编排模式",
                                "description": "适合跨多微服务长事务链路",
                            },
                        ],
                    },
                    {
                        "header": "检查项",
                        "question": "本次改动需要附带开启哪些验证步骤？（可多选）",
                        "multiSelect": True,
                        "options": [
                            {"label": "单元测试", "description": "运行 cargo test"},
                            {"label": "Clippy 静态检查", "description": "运行 cargo clippy"},
                            {"label": "生成变更文档", "description": "更新 docs/refund.md"},
                        ],
                    },
                ]
            },
        },
        blocking=True,
    )

    if not ask_resp.get("continue", False):
        warn("用户取消或超时了 AskUserQuestion，发送 Stop 结束当前轮次。")
        client.post_hook(
            {
                "session_id": session_id,
                "hook_event_name": "Stop",
                "cwd": cwd,
                "stop_reason": "user_cancelled",
                "message_count": 2,
                "last_assistant_message": "用户取消了方案选择，本轮到此结束。需要时可以重新发起重构请求。",
            }
        )
        transcript.cleanup()
        return

    chosen_answers = (
        ask_resp.get("hookSpecificOutput", {})
        .get("decision", {})
        .get("updatedInput", {})
        .get("answers", {})
    )
    ok(f"已获取用户方案选择，继续执行后续代码修改：{json.dumps(chosen_answers, ensure_ascii=False)}")
    time.sleep(delay)

    # 7. PreToolUse + PostToolUse (Edit)
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "PreToolUse",
            "cwd": cwd,
            "tool_name": "Edit",
            "tool_use_id": "toolu_demo_02",
            "transcript_path": transcript.append_narration(
                "方案已确认：采用本地消息表 + 定时补偿。现在开始修改 refund.rs，抽出重试逻辑并补充事务边界注释。"
            ),
            "tool_input": {
                "file_path": f"{cwd}/src/refund.rs",
                "description": f"应用用户选定方案: {chosen_answers}",
            },
        }
    )
    time.sleep(delay)
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "PostToolUse",
            "cwd": cwd,
            "tool_name": "Edit",
            "tool_use_id": "toolu_demo_02",
            "tool_response": {"output": "Updated src/refund.rs (+68 -21 lines)", "is_error": False},
        }
    )
    time.sleep(delay)

    # 8. Blocking PermissionRequest (Bash)
    perm_cmd = "cargo clippy --all-targets && cargo test --release"
    perm_resp = client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "PermissionRequest",
            "cwd": cwd,
            "tool_name": "Bash",
            "tool_input": {
                "command": perm_cmd,
                "description": "执行静态检查与 Release 模式测试验证",
            },
        },
        blocking=True,
    )

    behavior = (
        perm_resp.get("hookSpecificOutput", {})
        .get("decision", {})
        .get("behavior", "deny")
    )
    time.sleep(delay)

    if behavior == "allow" and perm_resp.get("continue", False):
        client.post_hook(
            {
                "session_id": session_id,
                "hook_event_name": "PreToolUse",
                "cwd": cwd,
                "tool_name": "Bash",
                "tool_use_id": "toolu_demo_03",
                "transcript_path": transcript.append_narration(
                    "代码修改完成，现在跑静态检查和 Release 测试验证改动没有回归。"
                ),
                "tool_input": {"command": perm_cmd},
            }
        )
        time.sleep(delay)
        client.post_hook(
            {
                "session_id": session_id,
                "hook_event_name": "PostToolUse",
                "cwd": cwd,
                "tool_name": "Bash",
                "tool_use_id": "toolu_demo_03",
                "tool_response": {
                    # 50KB 超大输出：顺带验收服务端 32KB raw 载荷截断（卡片显示 preview 标记）
                    "stdout": "compiling payment-service...\n" + "x" * (50 * 1024) + "\ntest result: ok. 28 passed; 0 failed; finished in 1.42s",
                    "is_error": False,
                },
            }
        )
    else:
        deny_msg = (
            perm_resp.get("hookSpecificOutput", {})
            .get("decision", {})
            .get("message", "权限被拒绝")
        )
        client.post_hook(
            {
                "session_id": session_id,
                "hook_event_name": "PreToolUse",
                "cwd": cwd,
                "tool_name": "Bash",
                "tool_use_id": "toolu_demo_04",
                "tool_input": {"command": perm_cmd},
            }
        )
        client.post_hook(
            {
                "session_id": session_id,
                "hook_event_name": "PostToolUseFailure",
                "cwd": cwd,
                "tool_name": "Bash",
                "tool_use_id": "toolu_demo_04",
                "tool_input": {"command": perm_cmd},
                "error": f"命令未执行：{deny_msg}",
            }
        )
    time.sleep(delay)

    # 9. PreCompact -> PostCompact -> Stop
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "PreCompact",
            "cwd": cwd,
            "compact_type": "auto",
            "message_count": 24,
        }
    )
    time.sleep(delay * 0.6)
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "PostCompact",
            "cwd": cwd,
            "compact_type": "auto",
            "tokens_saved": 12400,
        }
    )
    time.sleep(delay * 0.6)
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "Stop",
            "cwd": cwd,
            "stop_reason": "end_turn",
            "message_count": 6,
            "last_assistant_message": (
                "重构完成：refund.rs 抽出了重试逻辑并补齐事务边界注释，"
                "静态检查与 28 个 Release 测试全部通过。部署配置已按本地消息表方案更新，"
                "补偿任务默认 5 分钟一轮，可在 config/refund_retry.toml 调整。"
            ),
        }
    )
    transcript.cleanup()
    ok(f"完整端到端演示结束！Session {session_id} 保留在页面上，静默 5 分钟后将变灰，8 分钟后自动移除。")


def scenario_multi(client: CodebarClient, delay: float) -> list[str]:
    """并发推送 3 个独立 Session（2 个 Claude CLI + 1 个 Pi Agent CLI），展示多 Session 隔离与气泡流"""
    banner("多 Session 并发仿真数据推送（Claude CLI × 2 + Pi Agent CLI × 1）")

    s_web = make_session_id("claude-web")
    s_api = make_session_id("claude-api")
    s_pi = make_session_id("pi-ops")

    def run_stream(events: list[tuple[str, dict[str, Any]]]) -> None:
        for path, payload in events:
            client.post_hook(payload, path=path)
            time.sleep(delay)

    stream_web = [
        (
            "/hook",
            {
                "session_id": s_web,
                "hook_event_name": "SessionStart",
                "cwd": "/workspace/admin-dashboard",
                "permission_mode": "default",
                "transcript_path": f"/tmp/{s_web}.jsonl",
            },
        ),
        (
            "/hook",
            {
                "session_id": s_web,
                "hook_event_name": "UserPromptSubmit",
                "cwd": "/workspace/admin-dashboard",
                "prompt": "修复暗黑模式下订单表格表头错位的问题",
            },
        ),
        (
            "/hook",
            {
                "session_id": s_web,
                "hook_event_name": "PreToolUse",
                "tool_name": "Grep",
                "tool_use_id": "toolu_web_01",
                "tool_input": {"pattern": "sticky-header", "path": "src/components/OrderTable.tsx"},
            },
        ),
        (
            "/hook",
            {
                "session_id": s_web,
                "hook_event_name": "PostToolUse",
                "tool_name": "Grep",
                "tool_use_id": "toolu_web_01",
                "tool_response": {"output": "src/components/OrderTable.tsx:42: className=\"sticky-header\""},
            },
        ),
        (
            "/hook",
            {
                "session_id": s_web,
                "hook_event_name": "PreToolUse",
                "tool_name": "Edit",
                "tool_use_id": "toolu_web_02",
                "tool_input": {"file_path": "/workspace/admin-dashboard/src/components/OrderTable.tsx"},
            },
        ),
        (
            "/hook",
            {
                "session_id": s_web,
                "hook_event_name": "PostToolUse",
                "tool_name": "Edit",
                "tool_use_id": "toolu_web_02",
                "tool_response": {"output": "Edited OrderTable.tsx successfully"},
            },
        ),
        (
            "/hook",
            {
                "session_id": s_web,
                "hook_event_name": "Stop",
                "stop_reason": "end_turn",
                "message_count": 3,
                "last_assistant_message": "已修复暗黑模式表头错位：sticky-header 的背景色变量缺失导致透明叠加，现已改用 theme.surface 色值。",
            },
        ),
    ]

    stream_api = [
        (
            "/hook",
            {
                "session_id": s_api,
                "hook_event_name": "SessionStart",
                "cwd": "/workspace/rust-gateway",
                "permission_mode": "acceptEdits",
                "transcript_path": f"/tmp/{s_api}.jsonl",
            },
        ),
        (
            "/hook",
            {
                "session_id": s_api,
                "hook_event_name": "UserPromptSubmit",
                "prompt": "给 /api/v1/orders 增加限流中间件并跑压测",
            },
        ),
        (
            "/hook",
            {
                "session_id": s_api,
                "hook_event_name": "PreToolUse",
                "tool_name": "Bash",
                "tool_use_id": "toolu_api_01",
                "tool_input": {"command": "cargo test rate_limit"},
            },
        ),
        (
            "/hook",
            {
                "session_id": s_api,
                "hook_event_name": "PostToolUseFailure",
                "tool_name": "Bash",
                "tool_use_id": "toolu_api_01",
                "tool_input": {"command": "cargo test rate_limit"},
                "error": "assertion failed: expected 429 Too Many Requests, got 200 OK",
            },
        ),
        (
            "/hook",
            {
                "session_id": s_api,
                "hook_event_name": "PreToolUse",
                "tool_name": "Edit",
                "tool_use_id": "toolu_api_02",
                "tool_input": {"file_path": "/workspace/rust-gateway/src/middleware/rate_limit.rs"},
            },
        ),
        (
            "/hook",
            {
                "session_id": s_api,
                "hook_event_name": "PostToolUse",
                "tool_name": "Edit",
                "tool_use_id": "toolu_api_02",
                "tool_response": {"output": "Fixed token bucket refill window"},
            },
        ),
        (
            "/hook",
            {
                "session_id": s_api,
                "hook_event_name": "Stop",
                "stop_reason": "end_turn",
                "message_count": 5,
                "last_assistant_message": "限流中间件已修复：token bucket 补充窗口从 60s 调整为 1s 滑动窗口，压测 QPS 稳定在目标阈值内，429 行为符合预期。",
            },
        ),
    ]

    stream_pi = [
        (
            "/hook/pi",
            {
                "session_id": s_pi,
                "event": "session_start",
                "cwd": "/srv/ops/k8s-deploy",
            },
        ),
        (
            "/hook/pi",
            {
                "session_id": s_pi,
                "event": "model_select",
                "model": "claude-sonnet-4-5",
            },
        ),
        (
            "/hook/pi",
            {
                "session_id": s_pi,
                "event": "input",
                "text": "巡检生产集群节点磁盘与 Pod OOM 日志",
            },
        ),
        (
            "/hook/pi",
            {
                "session_id": s_pi,
                "event": "agent_start",
            },
        ),
        (
            "/hook/pi",
            {
                "session_id": s_pi,
                "event": "turn_start",
                "turnIndex": 0,
            },
        ),
        (
            "/hook/pi",
            {
                "session_id": s_pi,
                "event": "tool_call",
                "toolName": "bash",
                "toolCallId": "tc-pi-001",
                "input": {"command": "kubectl get pods -A | grep -E 'OOM|CrashLoop'"},
            },
        ),
        (
            "/hook/pi",
            {
                "session_id": s_pi,
                "event": "tool_result",
                "toolName": "bash",
                "toolCallId": "tc-pi-001",
                "isError": False,
                "content": [
                    {"type": "text", "text": "prod  billing-worker-7c9f  0/1  OOMKilled  3"}
                ],
            },
        ),
        (
            "/hook/pi",
            {
                "session_id": s_pi,
                "event": "user_bash",
                "command": "kubectl describe pod billing-worker-7c9f -n prod | tail -n 15",
            },
        ),
        (
            "/hook/pi",
            {
                "session_id": s_pi,
                "event": "turn_end",
                "stopReason": "stop",
            },
        ),
        (
            "/hook/pi",
            {
                "session_id": s_pi,
                "event": "agent_end",
                "stopReason": "completed",
            },
        ),
    ]

    threads = [
        threading.Thread(target=run_stream, args=(stream_web,)),
        threading.Thread(target=run_stream, args=(stream_api,)),
        threading.Thread(target=run_stream, args=(stream_pi,)),
    ]
    for t in threads:
        t.start()
        time.sleep(0.15)
    for t in threads:
        t.join()

    ok(f"3 个并发 Session 推送完成：{s_web}, {s_api}, {s_pi}")
    return [s_web, s_api, s_pi]


def scenario_pi_full(client: CodebarClient, session_id: str, delay: float) -> None:
    """Pi Agent 原生事件端到端演示（session_start -> input -> tool_call -> ask_user -> permission_request -> agent_end）"""
    cwd = "/srv/pi-workspace/edge-collector"
    banner(f"Pi Agent 原生事件端到端演示 | Session: {session_id}")

    for payload in [
        {"session_id": session_id, "event": "session_start", "cwd": cwd},
        {"session_id": session_id, "event": "model_select", "model": "claude-sonnet-4-5"},
        {"session_id": session_id, "event": "input", "text": "优化边缘采集器内存占用并重启采集服务"},
        {"session_id": session_id, "event": "agent_start"},
        {"session_id": session_id, "event": "turn_start", "turnIndex": 0},
        {
            "session_id": session_id,
            "event": "tool_call",
            "toolName": "read",
            "toolCallId": "tc-101",
            "input": {"path": f"{cwd}/src/collector.rs"},
        },
        {
            "session_id": session_id,
            "event": "tool_result",
            "toolName": "read",
            "toolCallId": "tc-101",
            "isError": False,
            "content": [{"type": "text", "text": "const BUFFER_CAP: usize = 65536;"}],
        },
    ]:
        client.post_hook(payload, path="/hook/pi")
        time.sleep(delay)

    # Pi ask_user blocking card
    client.post_hook(
        {
            "session_id": session_id,
            "event": "ask_user",
            "cwd": cwd,
            "questions": [
                {
                    "header": "缓存上限",
                    "question": "边缘节点缓冲区大小调整为多少?",
                    "multiSelect": False,
                    "options": [
                        {"label": "8KB (低内存)", "description": "适合树莓派等受限设备"},
                        {"label": "32KB (平衡)", "description": "吞吐与内存折中"},
                    ],
                }
            ],
        },
        path="/hook/pi",
        blocking=True,
    )
    time.sleep(delay)

    # Pi permission_request blocking card
    perm = client.post_hook(
        {
            "session_id": session_id,
            "event": "permission_request",
            "cwd": cwd,
            "toolName": "bash",
            "input": {
                "command": "systemctl restart edge-collector",
                "description": "重启边缘采集器 systemd 服务",
            },
        },
        path="/hook/pi",
        blocking=True,
    )
    time.sleep(delay)

    allowed = perm.get("continue", False)
    client.post_hook(
        {
            "session_id": session_id,
            "event": "tool_result",
            "toolName": "bash",
            "toolCallId": "tc-102",
            "isError": not allowed,
            "content": [
                {
                    "type": "text",
                    "text": "edge-collector restarted (active running)"
                    if allowed
                    else "重启操作已在 Codebar 控制台被拒绝",
                }
            ],
        },
        path="/hook/pi",
    )
    time.sleep(delay * 0.6)
    client.post_hook({"session_id": session_id, "event": "session_before_compact"}, path="/hook/pi")
    time.sleep(delay * 0.5)
    client.post_hook({"session_id": session_id, "event": "session_compact"}, path="/hook/pi")
    time.sleep(delay * 0.5)
    client.post_hook({"session_id": session_id, "event": "turn_end", "stopReason": "stop"}, path="/hook/pi")
    client.post_hook({"session_id": session_id, "event": "agent_end", "stopReason": "completed"}, path="/hook/pi")
    ok(f"Pi Agent 端到端演示完成！Session {session_id} 在页面已标记为 Pi Agent。")


def scenario_ask(client: CodebarClient, session_id: str) -> None:
    banner(f"AskUserQuestion 交互卡片演示 | Session: {session_id}")
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "PermissionRequest",
            "tool_name": "AskUserQuestion",
            "cwd": "/workspace/codebar",
            "tool_input": {
                "questions": [
                    {
                        "header": "部署方式",
                        "question": "请选择 Linux 服务器上的服务托管方式?",
                        "multiSelect": False,
                        "options": [
                            {
                                "label": "scripts/start.sh 守护进程",
                                "description": "轻量开箱即用，带 PID 与日志管理",
                            },
                            {
                                "label": "systemd Service",
                                "description": "支持开机自启与崩溃自动拉起",
                            },
                            {
                                "label": "Docker 容器",
                                "description": "隔离环境部署",
                            },
                        ],
                    },
                    {
                        "header": "附加功能",
                        "question": "需要同时启用哪些告警/通知项？（多选）",
                        "multiSelect": True,
                        "options": [
                            {"label": "权限拒绝审计日志", "description": "记录拒绝原因与时间"},
                            {"label": "超时自动通知", "description": "超过 5 分钟未确认时提示"},
                        ],
                    },
                ]
            },
        },
        blocking=True,
    )


def scenario_permission(client: CodebarClient, session_id: str) -> None:
    banner(f"PermissionRequest 权限审批卡片演示 | Session: {session_id}")
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "PermissionRequest",
            "cwd": "/workspace/codebar",
            "tool_name": "Bash",
            "tool_input": {
                "command": "rm -rf ./dist && cargo build --release --target x86_64-unknown-linux-musl",
                "description": "清理旧构建产物并编译 Linux 静态发布包",
            },
        },
        blocking=True,
    )


def scenario_elicitation(client: CodebarClient, session_id: str) -> None:
    banner(f"Elicitation 用户输入卡片演示 | Session: {session_id}")
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "Elicitation",
            "cwd": "/workspace/codebar",
            "questions": [
                {
                    "header": "发布环境",
                    "question": "MCP 工具请求确认本次发布的目标环境：",
                    "multi_select": False,
                    "options": [
                        {"label": "staging", "description": "预发布验证环境"},
                        {"label": "production", "description": "生产环境（需谨慎）"},
                    ],
                }
            ],
        },
        blocking=True,
    )


def scenario_notify_ask(client: CodebarClient, session_id: str) -> None:
    banner(f"Notification (type=ask) 询问卡片演示 | Session: {session_id}")
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "Notification",
            "cwd": "/workspace/codebar",
            "notification_data": {
                "type": "ask",
                "message": "检测到 3 个过期依赖可自动升级，是否立即执行 cargo update？",
                "options": ["立即升级", "仅记录，稍后手动处理"],
            },
        },
        blocking=True,
    )


def scenario_aging(client: CodebarClient, session_id: str) -> None:
    banner(f"Session 老化（变灰 / 自动删除）演示 | Session: {session_id}")
    h = client.health()
    dim_s = h.get("dim_after_secs", 300)
    exp_s = h.get("expire_after_secs", 480)

    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "SessionStart",
            "cwd": "/workspace/aging-demo",
        }
    )
    client.post_hook(
        {
            "session_id": session_id,
            "hook_event_name": "Notification",
            "cwd": "/workspace/aging-demo",
            "message": f"老化测试会话：静默 {dim_s}s 后变灰，{exp_s}s 后自动从页面删除",
        }
    )
    ok(f"已创建老化观察 Session: {session_id}")
    info(f"当前服务端阈值：变灰={dim_s}s ({dim_s/60:.1f}m)，移除={exp_s}s ({exp_s/60:.1f}m)")
    if dim_s >= 60:
        info(
            "💡 如需快速演示变灰与自动移除，可用短阈值重启服务：\n"
            "   CODEBAR_DIM_AFTER_SECS=15 CODEBAR_EXPIRE_AFTER_SECS=30 ./scripts/restart.sh"
        )


def print_status(client: CodebarClient) -> None:
    banner("Codebar 服务端实时状态")
    h = client.health()
    s = client.sessions()
    print(json.dumps(h, ensure_ascii=False, indent=2))
    sessions = s.get("sessions", [])
    info(f"当前活跃/静默 Session 数：{len(sessions)}")
    for item in sessions:
        print(
            f"  - {c('1;36', item['session_id'])} | project={item['project_name']} "
            f"| status={item['status']} | dimmed={item['is_dimmed']} "
            f"| events={len(item['events'])} | pending={item['pending_count']}"
        )


def send_single_custom_event(client: CodebarClient, default_sid: str) -> None:
    sid = input(f"Session ID (回车使用 {default_sid}): ").strip() or default_sid
    events = [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "Notification",
        "SubagentStart",
        "SubagentStop",
        "PreCompact",
        "PostCompact",
        "Stop",
        "SessionEnd",
    ]
    print("可选事件类型：")
    for idx, name in enumerate(events, 1):
        print(f"  {idx:2d}. {name}")
    raw = input("选择编号或直接输入自定义事件名 [2]: ").strip() or "2"
    if raw.isdigit() and 1 <= int(raw) <= len(events):
        ev_name = events[int(raw) - 1]
    else:
        ev_name = raw

    payload: dict[str, Any] = {
        "session_id": sid,
        "hook_event_name": ev_name,
        "cwd": "/workspace/manual-demo",
    }
    if ev_name == "UserPromptSubmit":
        payload["prompt"] = input("输入 prompt 内容 [请检查代码质量]: ").strip() or "请检查代码质量"
    elif ev_name in ("PreToolUse", "PostToolUse", "PostToolUseFailure"):
        payload["tool_name"] = input("工具名 [Bash]: ").strip() or "Bash"
        cmd = input("命令或文件路径 [cargo check]: ").strip() or "cargo check"
        payload["tool_input"] = {"command": cmd}
        if ev_name == "PostToolUse":
            payload["tool_response"] = {"output": "Finished dev profile target(s) in 0.42s"}
        elif ev_name == "PostToolUseFailure":
            payload["error"] = "exit status 1: compilation error"
    elif ev_name == "Notification":
        payload["message"] = input("通知内容 [这是一条手工测试通知]: ").strip() or "这是一条手工测试通知"
    elif ev_name == "Stop":
        payload["stop_reason"] = "end_turn"
        payload["message_count"] = 3

    client.post_hook(payload)


def interactive_menu(client: CodebarClient, session_id: str, delay: float) -> None:
    current_sid = session_id
    while True:
        banner(f"Codebar 仿真数据控制台 | 目标: {client.base_url} | 当前 Session: {current_sid}")
        print(
            """  [1] 完整 Claude CLI 端到端演示（气泡流 + AskUserQuestion + PermissionRequest + 后续恢复）
  [p] 完整 Pi Agent 原生事件端到端演示（session_start/input/tool_call/ask_user/permission_request/agent_end）
  [2] 多 Session 并发仿真（Claude CLI × 2 + Pi Agent CLI × 1）
  [3] 发送 AskUserQuestion 多题交互卡片（挂起等待浏览器确认）
  [4] 发送 PermissionRequest 权限审批卡片（挂起等待浏览器允许/拒绝）
  [5] 发送 Elicitation 表单确认卡片（挂起等待浏览器确认）
  [6] 发送 Notification(ask) 询问卡片（挂起等待浏览器确认）
  [7] 手工发送单个普通事件气泡
  [8] 创建 Session 老化（变灰/移除）观察会话
  [9] 结束当前演示 Session（发送 SessionEnd）
  [s] 查看服务端状态（/health & /api/sessions）
  [n] 切换新 Session ID
  [0] 退出"""
        )
        try:
            choice = input(f"\n{c('1;33', '请选择操作 > ')}").strip().lower()
        except (EOFError, KeyboardInterrupt):
            print("\n已退出。")
            break

        try:
            if choice == "1":
                scenario_full(client, current_sid, delay)
            elif choice == "p":
                scenario_pi_full(client, make_session_id("pi-demo"), delay)
            elif choice == "2":
                scenario_multi(client, delay)
            elif choice == "3":
                scenario_ask(client, current_sid)
            elif choice == "4":
                scenario_permission(client, current_sid)
            elif choice == "5":
                scenario_elicitation(client, current_sid)
            elif choice == "6":
                scenario_notify_ask(client, current_sid)
            elif choice == "7":
                send_single_custom_event(client, current_sid)
            elif choice == "8":
                scenario_aging(client, make_session_id("aging-demo"))
            elif choice == "9":
                client.post_hook(
                    {
                        "session_id": current_sid,
                        "hook_event_name": "SessionEnd",
                        "cwd": "/workspace/codebar",
                    }
                )
            elif choice == "s":
                print_status(client)
            elif choice == "n":
                custom = input("输入新 Session ID（回车自动生成）: ").strip()
                current_sid = custom or make_session_id("claude-demo")
                ok(f"当前 Session 已切换为: {current_sid}")
            elif choice in ("0", "q", "quit", "exit"):
                print("再见！")
                break
            else:
                warn("无效选项，请重新输入。")
        except urllib.error.URLError as e:
            err(f"请求失败（请确认 Codebar 正在运行）：{e}")
        except KeyboardInterrupt:
            print("")
            warn("已取消当前操作，返回主菜单。")
        except Exception as e:
            err(f"执行出错：{e}")


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Codebar 仿真数据生成器（模拟 Claude CLI / Pi Agent CLI Hooks 推送与交互演示）"
    )
    parser.add_argument(
        "mode",
        nargs="?",
        default="menu",
        choices=[
            "menu",
            "full",
            "pi",
            "multi",
            "ask",
            "permission",
            "elicitation",
            "notify-ask",
            "aging",
            "status",
        ],
        help="运行模式（默认: menu 交互菜单）",
    )
    parser.add_argument(
        "--url",
        default=os.environ.get("CODEBAR_URL", "http://127.0.0.1:17527"),
        help="Codebar 服务地址（默认: http://127.0.0.1:17527 或 CODEBAR_URL）",
    )
    parser.add_argument(
        "--session",
        default=None,
        help="指定 Session ID（默认自动生成）",
    )
    parser.add_argument(
        "--delay",
        type=float,
        default=0.7,
        help="连续事件发送间隔秒数（默认: 0.7）",
    )
    parser.add_argument(
        "--timeout",
        type=int,
        default=360,
        help="阻塞确认事件的 HTTP 等待超时秒数（默认: 360）",
    )
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    client = CodebarClient(base_url=args.url, timeout=args.timeout)
    check_server_or_exit(client)

    sid = args.session or make_session_id("claude-demo")

    if args.mode == "menu":
        interactive_menu(client, sid, args.delay)
    elif args.mode == "full":
        scenario_full(client, sid, args.delay)
    elif args.mode == "pi":
        scenario_pi_full(client, args.session or make_session_id("pi-demo"), args.delay)
    elif args.mode == "multi":
        scenario_multi(client, args.delay)
    elif args.mode == "ask":
        scenario_ask(client, sid)
    elif args.mode == "permission":
        scenario_permission(client, sid)
    elif args.mode == "elicitation":
        scenario_elicitation(client, sid)
    elif args.mode == "notify-ask":
        scenario_notify_ask(client, sid)
    elif args.mode == "aging":
        scenario_aging(client, args.session or make_session_id("aging-demo"))
    elif args.mode == "status":
        print_status(client)


if __name__ == "__main__":
    main()

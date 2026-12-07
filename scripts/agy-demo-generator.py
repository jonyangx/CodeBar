#!/usr/bin/env python3
"""
Antigravity (AGY) 专用仿真事件发生器（AGY Event Generator for Codebar）

零第三方依赖（仅 Python 3 标准库），完整模拟 Antigravity (`agy`) 原生 protojson 生命周期钩子：
  SessionStart / PreInvocation / PreToolUse / PostToolUse / PostInvocation / Stop

支持交互式菜单与一键子命令，推送到 POST /hook/agy（附带 X-Codebar-Client: agy-cli），
在 Codebar 页面上以青色 AGY 标签与 Claude（橙色）/ Pi Agent（紫色）区分展示。

示例:
  ./scripts/agy-demo-generator.py              # 进入交互式菜单
  ./scripts/agy-demo-generator.py full         # 完整 AGY 端到端流程（含 Pre/Post 配对与危险命令审批）
  ./scripts/agy-demo-generator.py passive      # 仅推送非阻塞 AGY 生命周期与工具调用事件
  ./scripts/agy-demo-generator.py tool-block   # 发送 AGY PreToolUse(blocking=true) 危险命令审批卡片
  ./scripts/agy-demo-generator.py error        # 发送 AGY PostToolUse(error=...) 失败气泡演示
  ./scripts/agy-demo-generator.py status       # 查看服务端状态与 AGY 会话摘要
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
import urllib.error
import urllib.request
import uuid
from typing import Any


USE_COLOR = sys.stdout.isatty()


def c(code: str, text: str) -> str:
    return f"\033[{code}m{text}\033[0m" if USE_COLOR else text


def info(msg: str) -> None:
    print(f"{c('36', '[AGY] ')} {msg}")


def ok(msg: str) -> None:
    print(f"{c('32', '[OK]  ')} {msg}")


def warn(msg: str) -> None:
    print(f"{c('33', '[WAIT]')} {msg}")


def err(msg: str) -> None:
    print(f"{c('31', '[ERR] ')} {msg}", file=sys.stderr)


class AgyHookClient:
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

    def send(self, payload: dict[str, Any], path: str = "/hook/agy", blocking: bool = False) -> dict[str, Any]:
        url = f"{self.base_url}{path}"
        data = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        req = urllib.request.Request(
            url,
            data=data,
            headers={
                "Content-Type": "application/json",
                "X-Codebar-Client": "agy-cli",
            },
            method="POST",
        )
        ev = payload.get("hookEventName") or "unknown"
        cid = payload.get("conversationId") or "default"
        tc = payload.get("toolCall") or {}
        tool = tc.get("name") if isinstance(tc, dict) else None
        tag = f"{ev}({tool})" if tool else ev

        if blocking:
            warn(f"[{cid[:8]}] 阻塞事件 {c('1;33', tag)} -> 等待浏览器卡片确认（超时 {self.timeout}s）")
            warn(f"👉 请在浏览器打开 {c('4;36', self.base_url)} 完成确认！")
        else:
            info(f"[{cid[:8]}] POST {path} -> {c('1;36', tag)}")

        t0 = time.monotonic()
        with urllib.request.urlopen(req, timeout=self.timeout if blocking else 15) as resp:
            body = json.loads(resp.read().decode("utf-8"))
        elapsed = time.monotonic() - t0
        ok(f"[{cid[:8]}] {tag} -> {json.dumps(body, ensure_ascii=False)} ({elapsed * 1000:.0f}ms)")
        return body


def base_fields(conv_id: str, cwd: str, user_input: str = "") -> dict[str, Any]:
    fields: dict[str, Any] = {
        "conversationId": conv_id,
        "workspacePaths": [cwd],
        "artifactDirectoryPath": f"{cwd}/.gemini/antigravity-cli/brain/{conv_id}",
        "modelName": "gemini-4-neon-high",
        "cwd": cwd,
    }
    if user_input:
        fields["lastUserInput"] = user_input
    return fields


def demo_passive(client: AgyHookClient, conv_id: str | None = None, delay: float = 0.25) -> str:
    conv_id = conv_id or f"agy-{uuid.uuid4().hex[:12]}"
    cwd = "/workspace/agy-demo-service"
    prompt = "检查并修复 src/protocol.rs 的单元测试"

    steps = [
        {**base_fields(conv_id, cwd), "hookEventName": "SessionStart"},
        {
            **base_fields(conv_id, cwd, prompt),
            "hookEventName": "PreInvocation",
            "invocationNum": 1,
            "initialNumSteps": 1,
        },
        {
            **base_fields(conv_id, cwd, prompt),
            "hookEventName": "PreToolUse",
            "stepIdx": 2,
            "toolCall": {
                "id": "toolu_agy_read_1",
                "name": "read_file",
                "args": {"Path": f"{cwd}/src/protocol.rs", "StartLine": 1, "EndLine": 120},
            },
        },
        {
            **base_fields(conv_id, cwd, prompt),
            "hookEventName": "PostToolUse",
            "stepIdx": 2,
            "error": "",
            "toolCall": {
                "id": "toolu_agy_read_1",
                "name": "read_file",
                "args": {"Path": f"{cwd}/src/protocol.rs"},
            },
        },
        {
            **base_fields(conv_id, cwd, prompt),
            "hookEventName": "PreToolUse",
            "stepIdx": 3,
            "toolCall": {
                "id": "toolu_agy_edit_1",
                "name": "edit_file",
                "args": {
                    "Path": f"{cwd}/src/protocol.rs",
                    "Target": "pub enum AgentKind {\n    Claude,\n    Pi,\n}",
                    "Replacement": "pub enum AgentKind {\n    Claude,\n    Pi,\n    Agy,\n}",
                },
            },
        },
        {
            **base_fields(conv_id, cwd, prompt),
            "hookEventName": "PostToolUse",
            "stepIdx": 3,
            "error": "",
            "toolCall": {
                "id": "toolu_agy_edit_1",
                "name": "edit_file",
                "args": {"Path": f"{cwd}/src/protocol.rs"},
            },
        },
        {
            **base_fields(conv_id, cwd, prompt),
            "hookEventName": "PreToolUse",
            "stepIdx": 4,
            "toolCall": {
                "id": "toolu_agy_cmd_1",
                "name": "run_command",
                "args": {
                    "CommandLine": "cargo test --test agy_agent_test",
                    "toolSummary": "Run AGY integration tests",
                    "WaitMsBeforeAsync": 5000,
                },
            },
        },
        {
            **base_fields(conv_id, cwd, prompt),
            "hookEventName": "PostToolUse",
            "stepIdx": 4,
            "error": "",
            "toolCall": {
                "id": "toolu_agy_cmd_1",
                "name": "run_command",
                "args": {"CommandLine": "cargo test --test agy_agent_test"},
            },
        },
        {
            **base_fields(conv_id, cwd, prompt),
            "hookEventName": "PostInvocation",
            "invocationNum": 1,
            "initialNumSteps": 1,
        },
        {
            **base_fields(conv_id, cwd, prompt),
            "hookEventName": "Stop",
            "executionNum": 1,
            "terminationReason": "NO_TOOL_CALL",
            "error": "",
            "fullyIdle": True,
            "continuationActive": False,
        },
    ]

    for payload in steps:
        client.send(payload)
        time.sleep(delay)
    return conv_id


def demo_tool_block(client: AgyHookClient, conv_id: str | None = None) -> None:
    conv_id = conv_id or f"agy-block-{uuid.uuid4().hex[:8]}"
    cwd = "/workspace/agy-demo-service"
    client.send(
        {
            **base_fields(conv_id, cwd, "清理旧构建产物"),
            "hookEventName": "PreToolUse",
            "stepIdx": 9,
            "blocking": True,
            "toolCall": {
                "id": f"toolu_block_{uuid.uuid4().hex[:6]}",
                "name": "run_command",
                "args": {
                    "CommandLine": "rm -rf ./target/release",
                    "toolSummary": "删除 release 编译产物目录",
                },
            },
        },
        blocking=True,
    )


def demo_error(client: AgyHookClient) -> None:
    conv_id = f"agy-err-{uuid.uuid4().hex[:8]}"
    cwd = "/workspace/agy-demo-service"
    call_id = f"toolu_err_{uuid.uuid4().hex[:6]}"
    client.send({**base_fields(conv_id, cwd), "hookEventName": "SessionStart"})
    client.send(
        {
            **base_fields(conv_id, cwd, "运行测试"),
            "hookEventName": "PreToolUse",
            "stepIdx": 2,
            "toolCall": {
                "id": call_id,
                "name": "run_command",
                "args": {"CommandLine": "npm test", "toolSummary": "Run unit tests"},
            },
        }
    )
    time.sleep(0.2)
    client.send(
        {
            **base_fields(conv_id, cwd, "运行测试"),
            "hookEventName": "PostToolUse",
            "stepIdx": 2,
            "error": "exit status 1: 2 tests failed",
            "toolCall": {
                "id": call_id,
                "name": "run_command",
                "args": {"CommandLine": "npm test"},
            },
        }
    )


def demo_status(client: AgyHookClient) -> None:
    h = client.health()
    s = client.sessions()
    ok(f"服务状态: {h['status']} | uptime={h['uptime_secs']}s | sessions={h['sessions']} | pending={h['pending']}")
    for sess in s.get("sessions", []):
        if sess.get("agent_type") == "agy":
            info(
                f"AGY 会话 {sess['session_id']} | project={sess['project_name']} | "
                f"status={sess['status']} | events={len(sess.get('events', []))}"
            )


def main() -> int:
    parser = argparse.ArgumentParser(description="Antigravity (AGY) Hook Event Generator for Codebar")
    parser.add_argument(
        "mode",
        nargs="?",
        choices=["full", "passive", "tool-block", "error", "status"],
        default="passive",
        help="演示模式（默认: passive）",
    )
    parser.add_argument(
        "--url",
        default=os.environ.get("CODEBAR_BASE_URL", "http://127.0.0.1:17527"),
        help="Codebar 服务地址（默认: http://127.0.0.1:17527）",
    )
    args = parser.parse_args()
    client = AgyHookClient(args.url)

    try:
        if args.mode == "passive":
            demo_passive(client)
        elif args.mode == "full":
            cid = demo_passive(client)
            demo_tool_block(client, cid)
        elif args.mode == "tool-block":
            demo_tool_block(client)
        elif args.mode == "error":
            demo_error(client)
        elif args.mode == "status":
            demo_status(client)
    except urllib.error.URLError as e:
        err(f"无法连接 Codebar 服务 ({args.url}): {e}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""
Pi Agent 专用仿真事件发生器（Pi Agent Event Generator for Codebar）

零第三方依赖（仅 Python 3 标准库），专门模拟 Pi Coding Agent (`pi`) 的原生事件协议：
  session_start / model_select / input / before_agent_start / agent_start /
  turn_start / tool_call / tool_result / user_bash / permission_request /
  ask_user / session_before_compact / session_compact / turn_end /
  agent_end / session_shutdown

支持交互式菜单与一键子命令，推送到 POST /hook/pi（附带 X-Codebar-Client: pi-agent），
在 Codebar 页面上以紫色 Pi Agent 标签与 Claude Session 区分展示。

示例:
  ./scripts/pi-demo-generator.py              # 进入交互式菜单
  ./scripts/pi-demo-generator.py full         # 完整 Pi Agent 端到端流程（含 ask_user 与 permission_request 卡片确认）
  ./scripts/pi-demo-generator.py multi        # 并发创建 2 个 Pi Agent Session 交错推送事件气泡
  ./scripts/pi-demo-generator.py ask          # 发送 Pi ask_user 多题交互卡片（挂起等待浏览器确认）
  ./scripts/pi-demo-generator.py permission   # 发送 Pi permission_request 权限卡片（挂起等待允许/拒绝）
  ./scripts/pi-demo-generator.py tool-block   # 发送 Pi tool_call(blocking=true) 危险命令拦截卡片
  ./scripts/pi-demo-generator.py error        # 发送 Pi tool_result(isError=true) 错误气泡演示
  ./scripts/pi-demo-generator.py aging        # 创建一个静默 Pi Session 用于验收 5m 变灰 / 8m 删除
  ./scripts/pi-demo-generator.py status       # 查看服务端状态及当前所有 Pi Session
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import threading
import time
import urllib.error
import urllib.request
import uuid
from typing import Any


USE_COLOR = sys.stdout.isatty()


def c(code: str, text: str) -> str:
    return f"\033[{code}m{text}\033[0m" if USE_COLOR else text


def info(msg: str) -> None:
    print(f"{c('35', '[PI]  ')} {msg}")


def ok(msg: str) -> None:
    print(f"{c('32', '[OK]  ')} {msg}")


def warn(msg: str) -> None:
    print(f"{c('33', '[WAIT]')} {msg}")


def err(msg: str) -> None:
    print(f"{c('31', '[ERR] ')} {msg}", file=sys.stderr)


def banner(title: str) -> None:
    line = "═" * 64
    print(f"\n{c('1;35', line)}\n{c('1;37', '  ' + title)}\n{c('1;35', line)}")


class PiHookClient:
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

    def send_pi_event(
        self,
        payload: dict[str, Any],
        path: str = "/hook/pi",
        blocking: bool = False,
    ) -> dict[str, Any]:
        url = f"{self.base_url}{path}"
        data = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        req = urllib.request.Request(
            url,
            data=data,
            headers={
                "Content-Type": "application/json",
                "X-Codebar-Client": "pi-agent",
            },
            method="POST",
        )
        ev = payload.get("event") or payload.get("hook_event_name") or "unknown"
        sid = payload.get("sessionId") or payload.get("session_id") or "default"
        tool = payload.get("toolName") or payload.get("tool_name")
        tag = f"{ev}({tool})" if tool else ev

        if blocking:
            warn(f"[{sid}] 阻塞事件 {c('1;33', tag)} -> HTTP 等待浏览器卡片确认（超时 {self.timeout}s）")
            warn(f"👉 请在浏览器打开 {c('4;35', self.base_url)}（可点击 Pi 筛选标签）完成确认！")
        else:
            info(f"[{sid}] POST {path} -> {c('1;35', tag)}")

        t0 = time.monotonic()
        with urllib.request.urlopen(req, timeout=self.timeout if blocking else 15) as resp:
            body = json.loads(resp.read().decode("utf-8"))
        elapsed = time.monotonic() - t0

        if blocking:
            ok(f"[{sid}] 收到用户确认响应（耗时 {elapsed:.2f}s）：")
            print(c("90", json.dumps(body, ensure_ascii=False, indent=2)))
        else:
            ok(f"[{sid}] {tag} 已接收 ({elapsed * 1000:.0f}ms, continue={body.get('continue')})")
        return body


def make_pi_sid(prefix: str = "pi-agent") -> str:
    return f"{prefix}-{uuid.uuid4().hex[:6]}"


def check_server_or_exit(client: PiHookClient) -> dict[str, Any]:
    try:
        h = client.health()
        ok(
            f"已连接 Codebar ({client.base_url}) | sessions={h.get('sessions')} "
            f"pending={h.get('pending')} wait_timeout={h.get('wait_timeout_secs')}s"
        )
        return h
    except Exception as e:
        err(f"无法连接 Codebar 服务 {client.base_url}: {e}")
        err("请先启动服务：./scripts/start.sh")
        sys.exit(1)


def scenario_full(client: PiHookClient, session_id: str, delay: float) -> None:
    """完整的 Pi Agent 原生生命周期与交互确认演示"""
    cwd = "/srv/pi-projects/edge-gateway"
    banner(f"Pi Agent 完整端到端演示 | Session: {session_id}")

    steps = [
        {"sessionId": session_id, "event": "session_start", "cwd": cwd},
        {"sessionId": session_id, "event": "model_select", "model": "claude-sonnet-4-5", "provider": "anthropic"},
        {
            "sessionId": session_id,
            "event": "input",
            "text": "排查边缘网关高 CPU 占用，调整工作线程数并验证重启状态",
        },
        {"sessionId": session_id, "event": "before_agent_start", "prompt": "排查边缘网关高 CPU 占用"},
        {"sessionId": session_id, "event": "agent_start"},
        {"sessionId": session_id, "event": "turn_start", "turnIndex": 0},
        {
            "sessionId": session_id,
            "event": "tool_call",
            "toolName": "read",
            "toolCallId": "pi-tc-01",
            "input": {"path": f"{cwd}/config/worker.toml"},
        },
        {
            "sessionId": session_id,
            "event": "tool_result",
            "toolName": "read",
            "toolCallId": "pi-tc-01",
            "isError": False,
            "content": [{"type": "text", "text": "worker_threads = 32\nqueue_size = 4096"}],
        },
        {
            "sessionId": session_id,
            "event": "user_bash",
            "command": "nproc && uptime",
        },
    ]
    for payload in steps:
        client.send_pi_event(payload)
        time.sleep(delay)

    # 1. Blocking ask_user
    ask_resp = client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "ask_user",
            "cwd": cwd,
            "questions": [
                {
                    "header": "线程策略",
                    "question": "检测到主机仅 4 核 CPU，希望将 worker_threads 调整为多少?",
                    "multiSelect": False,
                    "options": [
                        {"label": "4 线程（1x CPU）", "description": "最低上下文切换开销"},
                        {"label": "8 线程（2x CPU）", "description": "适合 I/O 密集型网关"},
                    ],
                },
                {
                    "header": "观测指标",
                    "question": "调整后需要顺便采集哪些观测数据？（可多选）",
                    "multiSelect": True,
                    "options": [
                        {"label": "火焰图采样", "description": "perf / flamegraph"},
                        {"label": "P99 延迟对比", "description": "wrk 压测前后对比"},
                    ],
                },
            ],
        },
        blocking=True,
    )
    if not ask_resp.get("continue", False):
        warn("用户取消了 Pi ask_user，发送 agent_end 结束本轮。")
        client.send_pi_event({"sessionId": session_id, "event": "agent_end", "stopReason": "cancelled"})
        return

    time.sleep(delay)

    # 2. Edit config
    client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "tool_call",
            "toolName": "edit",
            "toolCallId": "pi-tc-02",
            "input": {"path": f"{cwd}/config/worker.toml"},
        }
    )
    time.sleep(delay)
    client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "tool_result",
            "toolName": "edit",
            "toolCallId": "pi-tc-02",
            "isError": False,
            "content": [{"type": "text", "text": "Updated worker.toml successfully"}],
        }
    )
    time.sleep(delay)

    # 3. Blocking permission_request
    cmd = "systemctl restart edge-gateway && systemctl is-active edge-gateway"
    perm_resp = client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "permission_request",
            "cwd": cwd,
            "toolName": "bash",
            "input": {
                "command": cmd,
                "description": "重启边缘网关服务并检查运行状态",
            },
        },
        blocking=True,
    )
    time.sleep(delay)

    allowed = perm_resp.get("continue", False)
    client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "tool_result",
            "toolName": "bash",
            "toolCallId": "pi-tc-03",
            "isError": not allowed,
            "content": [
                {
                    "type": "text",
                    "text": "active (running) · CPU load dropped from 94% to 22%"
                    if allowed
                    else "重启操作已被用户在 Codebar 拒绝",
                }
            ],
        }
    )
    time.sleep(delay * 0.6)

    for tail in [
        {"sessionId": session_id, "event": "session_before_compact"},
        {"sessionId": session_id, "event": "session_compact"},
        {"sessionId": session_id, "event": "turn_end", "stopReason": "stop"},
        {"sessionId": session_id, "event": "agent_end", "stopReason": "completed"},
    ]:
        client.send_pi_event(tail)
        time.sleep(delay * 0.5)

    ok(f"Pi Agent 完整端到端演示结束！Session: {session_id}")


def scenario_multi(client: PiHookClient, delay: float) -> list[str]:
    """并发创建 2 个 Pi Agent Session 交错推送原生事件"""
    banner("Pi Agent 多 Session 并发仿真推送")
    s1 = make_pi_sid("pi-k8s")
    s2 = make_pi_sid("pi-data")

    stream1 = [
        {"sessionId": s1, "event": "session_start", "cwd": "/srv/ops/k8s-cluster"},
        {"sessionId": s1, "event": "model_select", "model": "claude-sonnet-4-5"},
        {"sessionId": s1, "event": "input", "text": "检查生产集群异常 Pod 与节点磁盘水位"},
        {"sessionId": s1, "event": "agent_start"},
        {"sessionId": s1, "event": "turn_start", "turnIndex": 0},
        {
            "sessionId": s1,
            "event": "tool_call",
            "toolName": "bash",
            "toolCallId": "k8s-1",
            "input": {"command": "kubectl get pods -A --field-selector=status.phase!=Running"},
        },
        {
            "sessionId": s1,
            "event": "tool_result",
            "toolName": "bash",
            "toolCallId": "k8s-1",
            "isError": False,
            "content": [{"type": "text", "text": "prod  sync-job-49x  CrashLoopBackOff  5"}],
        },
        {"sessionId": s1, "event": "turn_end", "stopReason": "stop"},
        {"sessionId": s1, "event": "agent_end", "stopReason": "completed"},
    ]

    stream2 = [
        {"sessionId": s2, "event": "session_start", "cwd": "/srv/ml/etl-pipeline"},
        {"sessionId": s2, "event": "model_select", "model": "gemini-2.5-pro"},
        {"sessionId": s2, "event": "input", "text": "修复今日 parquet 批处理任务 schema 冲突"},
        {"sessionId": s2, "event": "agent_start"},
        {"sessionId": s2, "event": "turn_start", "turnIndex": 0},
        {
            "sessionId": s2,
            "event": "tool_call",
            "toolName": "bash",
            "toolCallId": "etl-1",
            "input": {"command": "pytest tests/test_schema.py"},
        },
        {
            "sessionId": s2,
            "event": "tool_result",
            "toolName": "bash",
            "toolCallId": "etl-1",
            "isError": True,
            "content": [{"type": "text", "text": "FAILED test_schema.py::test_amount_decimal"}],
        },
        {"sessionId": s2, "event": "turn_end", "stopReason": "tool_error"},
        {"sessionId": s2, "event": "agent_end", "stopReason": "completed"},
    ]

    def run_stream(items: list[dict[str, Any]]) -> None:
        for item in items:
            client.send_pi_event(item)
            time.sleep(delay)

    t1 = threading.Thread(target=run_stream, args=(stream1,))
    t2 = threading.Thread(target=run_stream, args=(stream2,))
    t1.start()
    time.sleep(0.15)
    t2.start()
    t1.join()
    t2.join()

    ok(f"2 个 Pi Agent 并发 Session 推送完成：{s1}, {s2}")
    return [s1, s2]


def scenario_ask(client: PiHookClient, session_id: str) -> None:
    banner(f"Pi Agent ask_user 交互卡片演示 | Session: {session_id}")
    client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "ask_user",
            "cwd": "/srv/pi-projects/demo",
            "questions": [
                {
                    "header": "运行模式",
                    "question": "Pi Agent 希望确认目标执行环境：",
                    "multiSelect": False,
                    "options": [
                        {"label": "Dry-Run（仅预演）", "description": "打印变更计划，不写入磁盘"},
                        {"label": "Apply（立即应用）", "description": "直接执行修改并运行验证"},
                    ],
                }
            ],
        },
        blocking=True,
    )


def scenario_permission(client: PiHookClient, session_id: str) -> None:
    banner(f"Pi Agent permission_request 权限卡片演示 | Session: {session_id}")
    client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "permission_request",
            "cwd": "/srv/pi-projects/demo",
            "toolName": "bash",
            "input": {
                "command": "docker compose down -v && docker compose up -d",
                "description": "重建测试环境容器并清理旧数据卷",
            },
        },
        blocking=True,
    )


def scenario_tool_block(client: PiHookClient, session_id: str) -> None:
    """模拟 Pi Extension 在 tool_call 阶段拦截危险命令（blocking: true）"""
    banner(f"Pi Agent tool_call(blocking=true) 危险命令拦截演示 | Session: {session_id}")
    client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "tool_call",
            "cwd": "/srv/pi-projects/demo",
            "toolName": "bash",
            "toolCallId": f"danger-{uuid.uuid4().hex[:6]}",
            "blocking": True,
            "input": {
                "command": "rm -rf /var/tmp/old-cache && git push --force origin feature/pi",
                "description": "危险命令：强制推送分支并清理缓存目录",
            },
        },
        blocking=True,
    )


def scenario_error(client: PiHookClient, session_id: str) -> None:
    banner(f"Pi Agent tool_result(isError=true) 错误气泡演示 | Session: {session_id}")
    client.send_pi_event({"sessionId": session_id, "event": "session_start", "cwd": "/srv/pi-projects/demo"})
    client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "tool_call",
            "toolName": "bash",
            "toolCallId": "err-01",
            "input": {"command": "cargo test --release"},
        }
    )
    client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "tool_result",
            "toolName": "bash",
            "toolCallId": "err-01",
            "isError": True,
            "content": [{"type": "text", "text": "error[E0308]: mismatched types in src/worker.rs:88"}],
        }
    )


def scenario_aging(client: PiHookClient, session_id: str) -> None:
    banner(f"Pi Agent 老化（5m 变灰 / 8m 移除）观察会话 | Session: {session_id}")
    h = client.health()
    client.send_pi_event({"sessionId": session_id, "event": "session_start", "cwd": "/srv/pi-projects/aging"})
    client.send_pi_event(
        {
            "sessionId": session_id,
            "event": "input",
            "text": f"静默测试：无新事件 {h.get('dim_after_secs', 300)}s 后变灰，{h.get('expire_after_secs', 480)}s 后移除",
        }
    )
    ok(f"已创建 Pi 老化测试会话: {session_id}")


def print_status(client: PiHookClient) -> None:
    banner("Codebar 服务端状态 & Pi Session 列表")
    h = client.health()
    s = client.sessions()
    print(json.dumps(h, ensure_ascii=False, indent=2))
    sessions = s.get("sessions", [])
    pi_sessions = [x for x in sessions if x.get("agent_type") == "pi"]
    claude_sessions = [x for x in sessions if x.get("agent_type") == "claude"]
    info(f"总 Session: {len(sessions)}（Pi: {len(pi_sessions)} | Claude: {len(claude_sessions)}）")
    for item in sessions:
        kind = item.get("agent_type", "unknown")
        tag = c("1;35", "Pi") if kind == "pi" else c("1;33", "Claude") if kind == "claude" else kind
        print(
            f"  - [{tag}] {item['session_id']} | project={item['project_name']} "
            f"| status={item['status']} | dimmed={item['is_dimmed']} "
            f"| events={len(item['events'])} | pending={item['pending_count']}"
        )


def interactive_menu(client: PiHookClient, session_id: str, delay: float) -> None:
    current_sid = session_id
    while True:
        banner(f"Pi Agent 仿真事件控制台 | 目标: {client.base_url}/hook/pi | Session: {current_sid}")
        print(
            """  [1] 完整 Pi Agent 端到端演示（session_start -> tool_call -> ask_user -> permission_request -> agent_end）
  [2] 多 Pi Session 并发气泡流演示（2 个并发会话）
  [3] 发送 Pi ask_user 交互确认卡片（挂起等待浏览器确认）
  [4] 发送 Pi permission_request 权限审批卡片（挂起等待允许/拒绝）
  [5] 发送 Pi tool_call(blocking=true) 危险命令拦截卡片
  [6] 发送 Pi tool_result(isError=true) 错误气泡
  [7] 创建 Pi Session 老化（5m 变灰 / 8m 移除）观察会话
  [8] 发送 session_shutdown 结束当前 Pi Session
  [s] 查看服务端状态（按 Pi / Claude 统计）
  [n] 切换新 Pi Session ID
  [0] 退出"""
        )
        try:
            choice = input(f"\n{c('1;35', '请选择操作 > ')}").strip().lower()
        except (EOFError, KeyboardInterrupt):
            print("\n已退出。")
            break

        try:
            if choice == "1":
                scenario_full(client, current_sid, delay)
            elif choice == "2":
                scenario_multi(client, delay)
            elif choice == "3":
                scenario_ask(client, current_sid)
            elif choice == "4":
                scenario_permission(client, current_sid)
            elif choice == "5":
                scenario_tool_block(client, current_sid)
            elif choice == "6":
                scenario_error(client, current_sid)
            elif choice == "7":
                scenario_aging(client, make_pi_sid("pi-aging"))
            elif choice == "8":
                client.send_pi_event({"sessionId": current_sid, "event": "session_shutdown"})
            elif choice == "s":
                print_status(client)
            elif choice == "n":
                custom = input("输入新 Pi Session ID（回车自动生成）: ").strip()
                current_sid = custom or make_pi_sid("pi-agent")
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
        description="Pi Agent 专用仿真事件发生器（模拟 Pi Coding Agent 原生生命周期与阻塞确认事件）"
    )
    parser.add_argument(
        "mode",
        nargs="?",
        default="menu",
        choices=[
            "menu",
            "full",
            "multi",
            "ask",
            "permission",
            "tool-block",
            "error",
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
        help="指定 Pi Session ID（默认自动生成）",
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
    client = PiHookClient(base_url=args.url, timeout=args.timeout)
    check_server_or_exit(client)

    sid = args.session or make_pi_sid("pi-agent")

    if args.mode == "menu":
        interactive_menu(client, sid, args.delay)
    elif args.mode == "full":
        scenario_full(client, sid, args.delay)
    elif args.mode == "multi":
        scenario_multi(client, args.delay)
    elif args.mode == "ask":
        scenario_ask(client, sid)
    elif args.mode == "permission":
        scenario_permission(client, sid)
    elif args.mode == "tool-block":
        scenario_tool_block(client, sid)
    elif args.mode == "error":
        scenario_error(client, sid)
    elif args.mode == "aging":
        scenario_aging(client, args.session or make_pi_sid("pi-aging"))
    elif args.mode == "status":
        print_status(client)


if __name__ == "__main__":
    main()

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


FORWARDER = Path(__file__).with_name("agy-forward.py")


def planner_line(step_index: int, response: str | None = None, **fields) -> bytes:
    entry = {
        "step_index": step_index,
        "source": "MODEL",
        "type": "PLANNER_RESPONSE",
        "status": "DONE",
        "thinking": "internal thought",
        **fields,
    }
    if response is not None:
        entry["response"] = response
    return json.dumps(entry, ensure_ascii=False).encode("utf-8") + b"\n"


class LocalReceiver(BaseHTTPRequestHandler):
    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append((
            self.path,
            self.headers.get("Authorization"),
            self.headers.get("X-Codebar-Client"),
            payload,
        ))
        self.send_response(self.server.status)
        self.end_headers()
        event = payload.get("hookEventName")
        resp = b'{"decision":"allow"}' if event in {"PreToolUse", "Stop"} else b"{}"
        self.wfile.write(resp)

    def log_message(self, *_args):
        pass


class AgyForwardTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.receiver = ThreadingHTTPServer(("127.0.0.1", 0), LocalReceiver)
        cls.thread = threading.Thread(target=cls.receiver.serve_forever, daemon=True)
        cls.thread.start()

    @classmethod
    def tearDownClass(cls):
        cls.receiver.shutdown()
        cls.receiver.server_close()
        cls.thread.join()

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name)
        self.config = self.directory / "connection.json"
        self.transcript = self.directory / "transcript.jsonl"
        self.receiver.requests = []
        self.receiver.status = 200
        self.write_config(f"http://127.0.0.1:{self.receiver.server_port}/hook/agy")

    def write_config(self, url: str, token: str = "test-agy-token"):
        self.config.write_text(json.dumps({"url": url, "token": token}), encoding="utf-8")
        self.config.chmod(0o600)

    def forward(self, event: str = "PreToolUse", extra_env: dict[str, str] | None = None, **fields):
        env = {**os.environ, "CODEBAR_ANDROID_AGY_HOOK_CONFIG": str(self.config), **(extra_env or {})}
        result = subprocess.run(
            [sys.executable, "-I", str(FORWARDER)],
            input=json.dumps({
                "conversationId": "conv-agy-1",
                "hookEventName": event,
                "transcriptPath": str(self.transcript),
                **fields,
            }).encode(),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
            timeout=9,
        )
        self.assertNotIn(b"test-agy-token", result.stderr)
        return result

    def test_forwards_agy_pre_tool_use_with_narratives_and_strips_transcript_path(self):
        self.transcript.write_bytes(
            b'{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","content":"hello"}\n'
            + planner_line(1, None)
            + planner_line(2, "先检查当前目录结构")
        )
        result = self.forward(
            "PreToolUse",
            toolCall={"id": "tc-1", "name": "run_command", "args": {"CommandLine": "ls -la"}},
        )
        self.assertEqual(result.returncode, 0)
        self.assertEqual(json.loads(result.stdout), {"decision": "allow"})
        route, bearer, client, payload = self.receiver.requests[-1]
        self.assertEqual(route, "/hook/agy")
        self.assertEqual(bearer, "Bearer test-agy-token")
        self.assertEqual(client, "agy-cli")
        self.assertNotIn("transcriptPath", payload)
        self.assertEqual(payload["codebar_narratives"], [{"id": "agy-step-2", "text": "先检查当前目录结构"}])

    def test_dangerous_command_sets_blocking_when_enabled(self):
        result = self.forward(
            "PreToolUse",
            extra_env={"CODEBAR_BLOCK_DANGEROUS": "1"},
            toolCall={"id": "tc-rm", "name": "run_command", "args": {"CommandLine": "rm -rf /tmp/x"}},
        )
        self.assertEqual(result.returncode, 0)
        payload = self.receiver.requests[-1][3]
        self.assertTrue(payload.get("blocking"))

    def test_fails_open_with_valid_agy_json_on_http_error(self):
        self.receiver.status = 503
        r_pre = self.forward("PreToolUse")
        self.assertEqual(r_pre.returncode, 0)
        self.assertEqual(json.loads(r_pre.stdout), {"decision": "allow"})

        r_post = self.forward("PostToolUse")
        self.assertEqual(r_post.returncode, 0)
        self.assertEqual(json.loads(r_post.stdout), {})


if __name__ == "__main__":
    unittest.main()

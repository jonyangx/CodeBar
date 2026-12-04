import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


FORWARDER = Path(__file__).with_name("claude-forward.py")
RESPONSE = b'{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}'


def assistant(text, uuid=None, **fields):
    entry = {
        "type": "assistant",
        "message": {"content": [{"type": "text", "text": text}, {"type": "thinking", "thinking": "hidden"}]},
        **fields,
    }
    if uuid:
        entry["uuid"] = uuid
    return json.dumps(entry, ensure_ascii=False).encode("utf-8") + b"\n"


class LocalReceiver(BaseHTTPRequestHandler):
    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append((self.path, self.headers.get("Authorization"), payload))
        self.server.received.set()
        if payload.get("session_id") == "delayed":
            self.server.release.wait(10)
        self.send_response(self.server.status)
        if self.server.status == 307:
            self.send_header("Location", "/unexpected")
        self.end_headers()
        try:
            self.wfile.write(RESPONSE)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def log_message(self, *_args):
        pass


class ClaudeForwardTest(unittest.TestCase):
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
        self.receiver.received = threading.Event()
        self.receiver.release = threading.Event()
        self.receiver.status = 200
        self.write_config(f"http://127.0.0.1:{self.receiver.server_port}/hook/claude")

    def write_config(self, url):
        self.config.write_text(json.dumps({"url": url, "token": "test-private-token"}), encoding="utf-8")
        self.config.chmod(0o600)

    def forward(self, event="PreToolUse", **fields):
        result = subprocess.run(
            [sys.executable, "-I", str(FORWARDER)],
            input=json.dumps({
                "session_id": "session-1",
                "hook_event_name": event,
                "transcript_path": str(self.transcript),
                **fields,
            }).encode(),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env={**os.environ, "CODEBAR_ANDROID_HOOK_CONFIG": str(self.config)},
            timeout=9,
        )
        self.assertNotIn(b"test-private-token", result.stderr)
        return result

    def narratives(self):
        return self.receiver.requests[-1][2].get("codebar_narratives", [])

    def test_passes_bearer_and_preserves_successful_hook_response(self):
        result = self.forward("PermissionRequest", tool_name="Bash")
        self.assertEqual(result.stdout, RESPONSE)
        self.assertEqual(result.returncode, 0)
        route, bearer, payload = self.receiver.requests[-1]
        self.assertEqual(route, "/hook/claude")
        self.assertEqual(bearer, "Bearer test-private-token")
        self.assertEqual(payload["tool_name"], "Bash")

    def test_reads_complete_assistant_lines_and_keeps_stop_output_separate(self):
        partial = assistant("继续", "next").rstrip(b"\n")
        self.transcript.write_bytes(
            b"invalid\n" + assistant(" first ", "known") + assistant("child", "child", isSidechain=True)
            + b'{"type":"user","message":{"content":[{"type":"text","text":"user"}]}}\n'
            + partial
        )
        self.forward(transcriptPath=str(self.transcript), agent_transcript_path="/local/child.jsonl")
        event = self.receiver.requests[-1][2]
        self.assertEqual(self.narratives(), [{"id": "known", "text": "first"}])
        self.assertFalse({"transcript_path", "transcriptPath", "agent_transcript_path"} & event.keys())
        self.forward("Stop", last_assistant_message="Conclusion")
        self.assertEqual(self.receiver.requests[-1][2]["last_assistant_message"], "Conclusion")
        self.assertEqual(self.narratives(), [])
        with self.transcript.open("ab") as stream:
            stream.write(b"\n")
        self.forward()
        self.assertEqual(self.narratives(), [{"id": "next", "text": "继续"}])
        self.forward()
        self.assertEqual(self.narratives(), [])

    def test_retries_the_same_narrative_id_after_rejected_delivery(self):
        self.transcript.write_bytes(assistant("retry", None))
        self.receiver.status = 503
        result = self.forward()
        self.assertEqual((result.returncode, result.stdout), (0, b""))
        initial = self.narratives()
        self.assertEqual([item["text"] for item in initial], ["retry"])
        self.receiver.status = 200
        self.forward()
        self.assertEqual(self.narratives(), initial)
        self.forward()
        self.assertEqual(self.narratives(), [])

    def test_recovers_after_replacement_and_same_inode_truncation(self):
        self.transcript.write_bytes(assistant("old", "old"))
        self.forward()
        self.transcript.rename(self.directory / "old.jsonl")
        self.transcript.write_bytes(assistant("replacement", "replacement"))
        self.forward()
        self.assertEqual(self.narratives(), [{"id": "replacement", "text": "replacement"}])
        self.transcript.write_bytes(assistant("rewritten and now longer", "rewritten"))
        self.forward()
        self.assertEqual(self.narratives(), [{"id": "rewritten", "text": "rewritten and now longer"}])

    def test_bounds_backfill_and_text(self):
        self.transcript.write_bytes(
            assistant("outside", "outside") + b"x" * (256 * 1024) + b"\n"
            + b"".join(assistant(f"item {index}", str(index)) for index in range(25))
            + assistant("字" * 8001, "long")
        )
        self.forward()
        narratives = self.narratives()
        self.assertEqual(len(narratives), 20)
        self.assertEqual(narratives[0], {"id": "6", "text": "item 6"})
        self.assertEqual(narratives[-1], {"id": "long", "text": "字" * 8000})

    def test_large_hook_still_forwards_when_narratives_would_exceed_the_request_limit(self):
        self.transcript.write_bytes(assistant("字" * 8000, "later"))
        result = self.forward(tool_input={"content": "x" * (2 * 1024 * 1024 - 1024)})
        self.assertEqual(result.stdout, RESPONSE)
        self.assertEqual(self.narratives(), [])
        self.forward()
        self.assertEqual([item["id"] for item in self.narratives()], ["later"])

    def test_concurrent_events_claim_a_narrative_once(self):
        self.transcript.write_bytes(assistant("one", "one"))
        first = threading.Thread(target=self.forward, kwargs={"session_id": "delayed"})
        first.start()
        try:
            self.assertTrue(self.receiver.received.wait(2))
            self.assertEqual(self.forward().returncode, 0)
        finally:
            self.receiver.release.set()
            first.join()
        self.assertEqual(len(self.receiver.requests), 2)
        self.assertEqual([request[2].get("codebar_narratives", []) for request in self.receiver.requests], [
            [{"id": "one", "text": "one"}], [],
        ])

    def test_does_not_follow_a_redirect(self):
        self.receiver.status = 307
        result = self.forward("SessionStart")
        self.assertEqual((result.returncode, result.stdout), (0, b""))
        self.assertEqual([request[0] for request in self.receiver.requests], ["/hook/claude"])

    def test_rejects_config_accessible_to_other_users(self):
        self.config.chmod(0o644)
        result = self.forward("SessionStart")
        self.assertEqual((result.returncode, result.stdout), (0, b""))
        self.assertFalse(self.receiver.requests)

    def test_fails_open_when_the_receiver_times_out(self):
        try:
            result = self.forward(session_id="delayed")
            self.assertEqual((result.returncode, result.stdout), (0, b""))
            self.assertEqual(len(self.receiver.requests), 1)
        finally:
            self.receiver.release.set()


if __name__ == "__main__":
    unittest.main()

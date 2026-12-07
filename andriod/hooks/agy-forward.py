#!/usr/bin/env python3
"""Forward an Antigravity (AGY) command hook to an Android CodeBar listener (POSIX)."""

from collections import deque
from contextlib import ExitStack, contextmanager
import fcntl
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import signal
import stat
import sys
import tempfile
from typing import BinaryIO, Iterator
from urllib.parse import SplitResult, urlsplit


MAX_TRANSCRIPT_BYTES = 256 * 1024
MAX_HOOK_BYTES = 2 * 1024 * 1024
MAX_NARRATIVES = 20
MAX_TEXT_CHARS = 8_000
FINGERPRINT_BYTES = 32
TRANSCRIPT_FIELDS = ("transcript_path", "transcriptPath", "agent_transcript_path", "agentTranscriptPath")
DANGEROUS_RE = re.compile(
    r"(rm\s+-[a-zA-Z]*r[a-zA-Z]*f|rm\s+-[a-zA-Z]*f[a-zA-Z]*r|git\s+push\s+.*(--force|-f)(\s|$)|mkfs\.|dd\s+if=)",
    re.IGNORECASE,
)


def fallback_response(event: str) -> bytes:
    if event in {"PreToolUse", "Stop"}:
        return b'{"decision":"allow"}\n'
    return b"{}\n"


@contextmanager
def open_regular(path: Path, flags: int = os.O_RDONLY, private: bool = False) -> Iterator[BinaryIO]:
    fd = os.open(path, flags | os.O_NOFOLLOW | os.O_NONBLOCK, 0o600)
    with os.fdopen(fd, "rb", buffering=0) as file:
        info = os.fstat(file.fileno())
        if not stat.S_ISREG(info.st_mode):
            raise ValueError("File is not regular")
        if private and (info.st_uid != os.getuid() or info.st_mode & 0o077):
            raise ValueError("File is not private")
        yield file


def load_connection(path: Path) -> tuple[SplitResult, str]:
    with open_regular(path, private=True) as file:
        config = json.loads(file.read(4096))
    if not isinstance(config, dict):
        raise ValueError("Invalid config")
    url, token = config.get("url"), config.get("token", "")
    if not isinstance(url, str) or not isinstance(token, str):
        raise ValueError("Invalid hook URL or token")
    if token and not re.fullmatch(r"[a-zA-Z0-9._~+/\-]+=*", token):
        raise ValueError("Invalid hook token")
    endpoint = urlsplit(url)
    if (
        endpoint.scheme not in {"http", "https"}
        or not endpoint.hostname
        or endpoint.username is not None
        or endpoint.path not in {"/hook/agy", "/hook"}
        or endpoint.query
        or endpoint.fragment
    ):
        raise ValueError("Invalid AGY hook endpoint")
    return endpoint, token


def narrative(line: bytes) -> dict[str, str] | None:
    try:
        entry = json.loads(line.decode("utf-8"))
        if not isinstance(entry, dict) or entry.get("type") != "PLANNER_RESPONSE":
            return None
        source = entry.get("source")
        if source is not None and source != "MODEL":
            return None
        raw_text = entry.get("response") or entry.get("content") or entry.get("text")
        if not isinstance(raw_text, str):
            return None
        text = raw_text.strip()[:MAX_TEXT_CHARS]
        text.encode("utf-8")
        if not text:
            return None
        entry_id = entry.get("uuid")
        if not isinstance(entry_id, str) or not entry_id or len(entry_id) > 128:
            step_index = entry.get("step_index")
            if isinstance(step_index, int):
                entry_id = f"agy-step-{step_index}"
            else:
                entry_id = "sha256:" + hashlib.sha256(line).hexdigest()
        entry_id.encode("utf-8")
        return {"id": entry_id, "text": text}
    except (ValueError, RecursionError):
        return None


def fingerprint(file: BinaryIO, offset: int) -> str:
    count = min(offset, FINGERPRINT_BYTES)
    file.seek(offset - count)
    return hashlib.sha256(file.read(count)).hexdigest()


def read_transcript(path: Path, previous: object) -> tuple[list[dict[str, str]], list[int | str] | None]:
    with open_regular(path) as file:
        info = os.fstat(file.fileno())
        identity = [info.st_dev, info.st_ino]
        offset = 0
        if (
            isinstance(previous, list)
            and len(previous) == 4
            and previous[:2] == identity
            and type(previous[2]) is int
            and 0 < previous[2] <= info.st_size
            and previous[3] == fingerprint(file, previous[2])
        ):
            offset = previous[2]
        start = max(offset, info.st_size - (MAX_TRANSCRIPT_BYTES - 2 * FINGERPRINT_BYTES - 1))
        partial_first_line = False
        if start > offset:
            file.seek(start - 1)
            partial_first_line = file.read(1) != b"\n"
        file.seek(start)
        window = file.read(info.st_size - start)
        if len(window) != info.st_size - start:
            return [], None
        end = window.rfind(b"\n") + 1
        if end == 0:
            return [], None
        first_line = window.find(b"\n") + 1 if partial_first_line else 0
        items: deque[dict[str, str]] = deque(maxlen=MAX_NARRATIVES)
        for line in window[first_line:end].split(b"\n"):
            item = narrative(line)
            if item is not None:
                items.append(item)
        next_offset = start + end
        return list(items), [*identity, next_offset, fingerprint(file, next_offset)]


def read_cursor(path: Path) -> object:
    try:
        with open_regular(path, private=True) as file:
            return json.loads(file.read(512))
    except (OSError, ValueError, RecursionError):
        return None


def collect(
    stack: ExitStack, config: Path, endpoint: SplitResult, token: str, transcript: Path,
) -> tuple[list[dict[str, str]], Path, list[int | str] | None]:
    directory = config.parent / "android-hook-cursors"
    directory.mkdir(mode=0o700, exist_ok=True)
    info = directory.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise ValueError("Cursor directory is not private")
    key = hashlib.sha256(os.fsencode(f"{config}\0{endpoint.geturl()}\0{token}\0{transcript}")).hexdigest()
    lock_file = stack.enter_context(open_regular(directory / (key + ".lock"), os.O_CREAT | os.O_RDWR, private=True))
    fcntl.flock(lock_file, fcntl.LOCK_EX | fcntl.LOCK_NB)
    cursor = directory / (key + ".json")
    items, position = read_transcript(transcript, read_cursor(cursor))
    return items, cursor, position


def save_cursor(path: Path, position: list[int | str]) -> None:
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent, delete=False) as temp:
            temporary = Path(temp.name)
            json.dump(position, temp)
        temporary.replace(path)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def timeout(_number: int, _frame: object) -> None:
    raise TimeoutError("Hook deadline expired")


def encode(payload: dict[str, object]) -> bytes:
    return json.dumps(payload, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode("utf-8")


def post(endpoint: SplitResult, token: str, data: bytes, deadline: int) -> bytes | None:
    connection_type = http.client.HTTPSConnection if endpoint.scheme == "https" else http.client.HTTPConnection
    connection = connection_type(endpoint.hostname, endpoint.port, timeout=2)
    try:
        connection.connect()
        if connection.sock is not None:
            connection.sock.settimeout(deadline)
        headers = {
            "Content-Type": "application/json",
            "X-Codebar-Client": "agy-cli",
        }
        if token:
            headers["Authorization"] = f"Bearer {token}"
        connection.request("POST", endpoint.path, data, headers=headers)
        with connection.getresponse() as response:
            if not 200 <= response.status < 300:
                print(f"[codebar] Android AGY hook returned HTTP {response.status}", file=sys.stderr)
                return None
            body = response.read(MAX_HOOK_BYTES + 1)
            if len(body) > MAX_HOOK_BYTES:
                raise ValueError("Hook response is too large")
            return body
    finally:
        connection.close()


def should_block_pre_tool_use(payload: dict[str, object]) -> bool:
    if payload.get("blocking") is True:
        return True
    tc = payload.get("toolCall") or payload.get("tool_call")
    if not isinstance(tc, dict):
        return False
    tool_name = str(tc.get("name") or "")
    block_tools = [t.strip() for t in os.getenv("CODEBAR_AGY_BLOCK_TOOLS", "").split(",") if t.strip()]
    if tool_name and tool_name in block_tools:
        return True
    if os.getenv("CODEBAR_BLOCK_DANGEROUS") == "1" or os.getenv("CODEBAR_AGY_BLOCK_DANGEROUS") == "1":
        args = tc.get("args")
        cmd = str(args.get("CommandLine") or args.get("command") or "") if isinstance(args, dict) else ""
        if tool_name in {"run_command", "Bash", "bash"} and cmd and DANGEROUS_RE.search(cmd):
            return True
    return False


def main() -> None:
    event = ""
    try:
        data = sys.stdin.buffer.read(MAX_HOOK_BYTES + 1)
        if not data:
            sys.stdout.buffer.write(b"{}\n")
            return
        if len(data) > MAX_HOOK_BYTES:
            raise ValueError("Hook input is too large")
        payload = json.loads(data)
        if not isinstance(payload, dict):
            raise ValueError("Invalid hook input")
        event_val = payload.get("hookEventName") or payload.get("hook_event_name")
        if not isinstance(event_val, str) or not event_val:
            raise ValueError("Missing hookEventName")
        event = event_val

        transcript = payload.get("transcriptPath") or payload.get("transcript_path")
        for field in TRANSCRIPT_FIELDS:
            payload.pop(field, None)
        payload.pop("codebar_narratives", None)

        blocking = payload.get("blocking") is True
        if event == "PreToolUse" and should_block_pre_tool_use(payload):
            payload["blocking"] = True
            blocking = True

        seconds = 310 if blocking else 5
        signal.signal(signal.SIGALRM, timeout)
        signal.setitimer(signal.ITIMER_REAL, seconds)
        config = Path(
            os.getenv("CODEBAR_ANDROID_AGY_HOOK_CONFIG")
            or os.getenv("CODEBAR_ANDROID_HOOK_CONFIG")
            or "~/.config/codebar/android-agy-hook.json"
        ).expanduser().absolute()
        endpoint, token = load_connection(config)
        with ExitStack() as stack:
            update = None
            if event == "PreToolUse" and isinstance(transcript, str) and transcript:
                try:
                    items, cursor, position = collect(stack, config, endpoint, token, Path(transcript).absolute())
                    if items:
                        payload["codebar_narratives"] = items
                    if position is not None:
                        update = (cursor, position)
                except TimeoutError:
                    raise
                except (OSError, ValueError):
                    pass
            outgoing = encode(payload)
            if len(outgoing) > MAX_HOOK_BYTES and payload.pop("codebar_narratives", None) is not None:
                update = None
                outgoing = encode(payload)
            body = post(endpoint, token, outgoing, seconds)
            if body:
                sys.stdout.buffer.write(body)
                if update is not None:
                    try:
                        save_cursor(*update)
                    except OSError:
                        pass
            else:
                sys.stdout.buffer.write(fallback_response(event))
    except (OSError, ValueError, RuntimeError, http.client.HTTPException):
        print("[codebar] Could not forward the Android AGY hook. Check config and LAN connection.", file=sys.stderr)
        sys.stdout.buffer.write(fallback_response(event))
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)


if __name__ == "__main__":
    main()

#!/usr/bin/env bash
# Dedicated Antigravity (AGY) lifecycle hook forwarder for Codebar.
#
# Designed for ~/.gemini/config/hooks.json or .agents/hooks.json.
# Reads AGY protojson hook payload from stdin (via temp file to avoid ARG_MAX limits
# on large write_file/edit_file payloads), forwards to Codebar (/hook/agy),
# and ALWAYS prints a valid AGY protojson response to stdout (fail-open on error).
#
# Environment variables:
#   CODEBAR_URL                    Target hook URL (default: http://10.65.168.100:${CODEBAR_PORT:-17527}/hook/agy)
#   CODEBAR_PORT                   Default port when CODEBAR_URL is unset (default: 17527)
#   CODEBAR_CLIENT                 Client identifier header (default: agy-cli)
#   CODEBAR_HOOK_TOKEN             Optional Bearer token (e.g. for Android CodeBar listener)
#   CODEBAR_HOOK_CONNECT_TIMEOUT   TCP connect timeout in seconds (default: 2)
#   CODEBAR_HOOK_MAX_TIME          Override total request timeout in seconds (default: 5 passive / 310 blocking)
#   CODEBAR_NO_PROXY               Set to "1" to bypass system HTTP proxies (--noproxy '*')
#   CODEBAR_BLOCK_DANGEROUS        Set to "1" to pause dangerous run_command calls for Web UI approval
#   CODEBAR_AGY_BLOCK_DANGEROUS    Alias for CODEBAR_BLOCK_DANGEROUS
#   CODEBAR_AGY_BLOCK_TOOLS        Comma-separated AGY tool names to require Web UI approval (e.g. "run_command,write_file")
#   CODEBAR_AGY_DANGEROUS_PATTERN  Optional regex override for dangerous run_command detection
set -u

CODEBAR_PORT="${CODEBAR_PORT:-17527}"
CODEBAR_URL="${CODEBAR_URL:-http://10.65.168.100:${CODEBAR_PORT}/hook/agy}"
CODEBAR_CLIENT="${CODEBAR_CLIENT:-agy-cli}"
CODEBAR_HOOK_TOKEN="${CODEBAR_HOOK_TOKEN:-}"
CODEBAR_HOOK_CONNECT_TIMEOUT="${CODEBAR_HOOK_CONNECT_TIMEOUT:-2}"
CODEBAR_NO_PROXY="${CODEBAR_NO_PROXY:-0}"
CODEBAR_BLOCK_DANGEROUS="${CODEBAR_BLOCK_DANGEROUS:-${CODEBAR_AGY_BLOCK_DANGEROUS:-0}}"
CODEBAR_AGY_BLOCK_TOOLS="${CODEBAR_AGY_BLOCK_TOOLS:-}"
CODEBAR_AGY_DANGEROUS_PATTERN="${CODEBAR_AGY_DANGEROUS_PATTERN:-(rm\\s+-[a-zA-Z]*r[a-zA-Z]*f|rm\\s+-[a-zA-Z]*f[a-zA-Z]*r|git\\s+push\\s+.*(--force|-f)(\\s|$)|mkfs\\.|dd\\s+if=|shutdown|reboot|>\\s*/dev/sd)}"

TMP_IN="$(mktemp 2>/dev/null || true)"
TMP_BODY="$(mktemp 2>/dev/null || true)"
cleanup() {
  [[ -n "${TMP_IN:-}" && -f "$TMP_IN" ]] && rm -f "$TMP_IN"
  [[ -n "${TMP_BODY:-}" && -f "$TMP_BODY" ]] && rm -f "$TMP_BODY"
}
trap cleanup EXIT

if [[ -z "$TMP_IN" ]]; then
  printf '{}\n'
  exit 0
fi

cat > "$TMP_IN" 2>/dev/null || true
if [[ ! -s "$TMP_IN" ]]; then
  printf '{}\n'
  exit 0
fi

extract_event_name() {
  if command -v jq >/dev/null 2>&1; then
    jq -r '.hookEventName // .hook_event_name // empty' "$TMP_IN" 2>/dev/null && return 0
  fi
  if command -v python3 >/dev/null 2>&1; then
    python3 -c '
import json, sys
try:
    with open(sys.argv[1], "rb") as f:
        obj = json.load(f)
    if isinstance(obj, dict):
        v = obj.get("hookEventName") or obj.get("hook_event_name") or ""
        if isinstance(v, str):
            sys.stdout.write(v)
except Exception:
    pass
' "$TMP_IN" 2>/dev/null && return 0
  fi
  grep -oE '"(hookEventName|hook_event_name)"[[:space:]]*:[[:space:]]*"[^"]*"' "$TMP_IN" 2>/dev/null \
    | tail -n 1 \
    | sed -E 's/.*"([^"]*)"$/\1/'
}

emit_agy_fallback() {
  local ev
  ev="$(extract_event_name)"
  case "$ev" in
    PreToolUse|Stop)
      printf '{"decision":"allow"}\n'
      ;;
    *)
      printf '{}\n'
      ;;
  esac
}

IS_BLOCKING=0
if grep -qE '"blocking"[[:space:]]*:[[:space:]]*true' "$TMP_IN" 2>/dev/null; then
  IS_BLOCKING=1
fi

# Optional PreToolUse approval gate (dangerous commands or configured tool list)
if [[ "$IS_BLOCKING" -eq 0 ]] && [[ "$CODEBAR_BLOCK_DANGEROUS" == "1" || -n "$CODEBAR_AGY_BLOCK_TOOLS" ]]; then
  if command -v python3 >/dev/null 2>&1; then
    CODEBAR_BLOCK_DANGEROUS="$CODEBAR_BLOCK_DANGEROUS" \
    CODEBAR_AGY_BLOCK_TOOLS="$CODEBAR_AGY_BLOCK_TOOLS" \
    CODEBAR_AGY_DANGEROUS_PATTERN="$CODEBAR_AGY_DANGEROUS_PATTERN" \
    python3 -c '
import json, os, re, sys

path = sys.argv[1]
try:
    with open(path, "rb") as f:
        obj = json.load(f)
except Exception:
    sys.exit(2)

if not isinstance(obj, dict):
    sys.exit(2)

ev = obj.get("hookEventName") or obj.get("hook_event_name") or ""
if ev != "PreToolUse":
    sys.exit(3)

tc = obj.get("toolCall") or obj.get("tool_call") or {}
if not isinstance(tc, dict):
    tc = {}
tool_name = str(tc.get("name") or obj.get("tool_name") or obj.get("toolName") or "")
args = tc.get("args") if isinstance(tc.get("args"), dict) else {}
cmd = str(args.get("CommandLine") or args.get("command") or "")

should_block = False
block_tools = [t.strip() for t in os.environ.get("CODEBAR_AGY_BLOCK_TOOLS", "").split(",") if t.strip()]
if tool_name and tool_name in block_tools:
    should_block = True

if not should_block and os.environ.get("CODEBAR_BLOCK_DANGEROUS") == "1":
    if tool_name in ("run_command", "Bash", "bash") and cmd:
        pat = os.environ.get("CODEBAR_AGY_DANGEROUS_PATTERN", "")
        if pat:
            py_pat = pat.replace("[[:space:]]", r"\s").replace("[:space:]", r"\s")
            if re.search(py_pat, cmd, re.IGNORECASE):
                should_block = True

if should_block:
    obj["blocking"] = True
    with open(path, "wb") as f:
        f.write(json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode("utf-8"))
    sys.exit(0)
sys.exit(3)
' "$TMP_IN" 2>/dev/null
    if [[ $? -eq 0 ]]; then
      IS_BLOCKING=1
    fi
  fi
fi

if [[ -z "${CODEBAR_HOOK_MAX_TIME:-}" ]]; then
  if [[ "$IS_BLOCKING" -eq 1 ]]; then
    CODEBAR_HOOK_MAX_TIME=310
  else
    CODEBAR_HOOK_MAX_TIME=5
  fi
fi

if ! command -v curl >/dev/null 2>&1; then
  echo "[codebar][WARN] curl not found; skipping AGY hook forward to ${CODEBAR_URL}" >&2
  emit_agy_fallback
  exit 0
fi

CURL_ARGS=(
  -sS
  --connect-timeout "$CODEBAR_HOOK_CONNECT_TIMEOUT"
  --max-time "$CODEBAR_HOOK_MAX_TIME"
  -X POST "$CODEBAR_URL"
  -H "Content-Type: application/json"
  -H "X-Codebar-Client: ${CODEBAR_CLIENT}"
  --data-binary "@${TMP_IN}"
)

if [[ "$CODEBAR_NO_PROXY" == "1" ]]; then
  CURL_ARGS+=(--noproxy '*')
fi

if [[ -n "$CODEBAR_HOOK_TOKEN" ]]; then
  CURL_ARGS+=(-H "Authorization: Bearer ${CODEBAR_HOOK_TOKEN}")
fi

if [[ -n "$TMP_BODY" ]]; then
  HTTP_CODE="$(curl "${CURL_ARGS[@]}" -o "$TMP_BODY" -w "%{http_code}" 2>/dev/null)"
  CURL_RC=$?
else
  HTTP_CODE=""
  BODY="$(curl "${CURL_ARGS[@]}" 2>/dev/null)"
  CURL_RC=$?
fi

if [[ "$CURL_RC" -ne 0 ]]; then
  echo "[codebar][WARN] Codebar server is not running or unreachable (${CODEBAR_URL}, curl exit=${CURL_RC}); failing open." >&2
  emit_agy_fallback
  exit 0
fi

if [[ -n "$TMP_BODY" ]]; then
  if [[ "$HTTP_CODE" =~ ^2[0-9][0-9]$ ]] && [[ -s "$TMP_BODY" ]]; then
    cat "$TMP_BODY"
  else
    echo "[codebar][WARN] Codebar server returned HTTP ${HTTP_CODE:-unknown} (${CODEBAR_URL}); failing open." >&2
    emit_agy_fallback
  fi
else
  if [[ -n "$BODY" ]]; then
    printf '%s' "$BODY"
  else
    emit_agy_fallback
  fi
fi

exit 0

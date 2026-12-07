#!/usr/bin/env bash
# Forward hook JSON from stdin to Codebar HTTP server.
# Supports Claude CLI, Pi Agent CLI, and Antigravity (AGY) command hooks.
# Uses a temp file (--data-binary @file) to avoid ARG_MAX limits on large tool payloads.
# Safe fail-open behavior: if the backend server is stopped, unreachable,
# or returns a non-2xx status, log a warning to stderr and exit 0 so the
# calling CLI is never interrupted. In AGY mode, emits valid AGY protojson
# fallback on stdout (`{"decision":"allow"}` for PreToolUse/Stop, `{}` otherwise).
set -u

CODEBAR_PORT="${CODEBAR_PORT:-17527}"
CODEBAR_CLIENT="${CODEBAR_CLIENT:-}"
CODEBAR_HOOK_TOKEN="${CODEBAR_HOOK_TOKEN:-}"
CODEBAR_HOOK_CONNECT_TIMEOUT="${CODEBAR_HOOK_CONNECT_TIMEOUT:-2}"
CODEBAR_NO_PROXY="${CODEBAR_NO_PROXY:-0}"

TMP_IN="$(mktemp 2>/dev/null || true)"
TMP_BODY="$(mktemp 2>/dev/null || true)"
cleanup() {
  [[ -n "${TMP_IN:-}" && -f "$TMP_IN" ]] && rm -f "$TMP_IN"
  [[ -n "${TMP_BODY:-}" && -f "$TMP_BODY" ]] && rm -f "$TMP_BODY"
}
trap cleanup EXIT

if [[ -z "$TMP_IN" ]]; then
  exit 0
fi

cat > "$TMP_IN" 2>/dev/null || true
if [[ ! -s "$TMP_IN" ]]; then
  exit 0
fi

extract_event_name() {
  if command -v jq >/dev/null 2>&1; then
    jq -r '.hookEventName // .hook_event_name // .event // empty' "$TMP_IN" 2>/dev/null && return 0
  fi
  if command -v python3 >/dev/null 2>&1; then
    python3 -c '
import json, sys
try:
    with open(sys.argv[1], "rb") as f:
        obj = json.load(f)
    if isinstance(obj, dict):
        v = obj.get("hookEventName") or obj.get("hook_event_name") or obj.get("event") or ""
        if isinstance(v, str):
            sys.stdout.write(v)
except Exception:
    pass
' "$TMP_IN" 2>/dev/null && return 0
  fi
  grep -oE '"(hookEventName|hook_event_name|event)"[[:space:]]*:[[:space:]]*"[^"]*"' "$TMP_IN" 2>/dev/null \
    | tail -n 1 \
    | sed -E 's/.*"([^"]*)"$/\1/'
}

# Auto-detect AGY client from CODEBAR_CLIENT, CODEBAR_URL, or AGY protojson keys
IS_AGY=0
CLIENT_LOWER="$(printf '%s' "$CODEBAR_CLIENT" | tr '[:upper:]' '[:lower:]')"
if [[ "$CLIENT_LOWER" == agy* || "$CLIENT_LOWER" == *antigravity* ]]; then
  IS_AGY=1
elif [[ "${CODEBAR_URL:-}" == */hook/agy ]]; then
  IS_AGY=1
elif grep -qE '"(conversationId|hookEventName|artifactDirectoryPath|toolCall)"[[:space:]]*:' "$TMP_IN" 2>/dev/null; then
  IS_AGY=1
fi

if [[ "$IS_AGY" -eq 1 && -z "$CODEBAR_CLIENT" ]]; then
  CODEBAR_CLIENT="agy-cli"
fi

if [[ -z "${CODEBAR_URL:-}" ]]; then
  if [[ "$IS_AGY" -eq 1 ]]; then
    CODEBAR_URL="http://10.65.168.100:${CODEBAR_PORT}/hook/agy"
  else
    CODEBAR_URL="http://10.65.168.100:${CODEBAR_PORT}/hook"
  fi
fi

# Choose sensible max-time when not explicitly overridden:
# blocking/approval events get 360s, passive lifecycle/tool events get 5s.
if [[ -z "${CODEBAR_HOOK_MAX_TIME:-}" ]]; then
  if grep -qE '"(PermissionRequest|Elicitation|AskUserQuestion|Notification|permission_request|elicitation|ask_user|confirm)"|"blocking"[[:space:]]*:[[:space:]]*true' "$TMP_IN" 2>/dev/null; then
    CODEBAR_HOOK_MAX_TIME=360
  else
    CODEBAR_HOOK_MAX_TIME=5
  fi
fi

emit_fail_open_fallback() {
  if [[ "$IS_AGY" -eq 1 ]]; then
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
  fi
}

if ! command -v curl >/dev/null 2>&1; then
  echo "[codebar][WARN] curl not found; skipping hook forward to ${CODEBAR_URL}" >&2
  emit_fail_open_fallback
  exit 0
fi

CURL_ARGS=(
  -sS
  --connect-timeout "$CODEBAR_HOOK_CONNECT_TIMEOUT"
  --max-time "$CODEBAR_HOOK_MAX_TIME"
  -X POST "$CODEBAR_URL"
  -H "Content-Type: application/json"
  --data-binary "@${TMP_IN}"
)

if [[ "$CODEBAR_NO_PROXY" == "1" ]]; then
  CURL_ARGS+=(--noproxy '*')
fi

if [[ -n "$CODEBAR_CLIENT" ]]; then
  CURL_ARGS+=(-H "X-Codebar-Client: ${CODEBAR_CLIENT}")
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
  echo "[codebar][WARN] Codebar server is not running or unreachable (${CODEBAR_URL}, curl exit=${CURL_RC}); continuing without blocking." >&2
  emit_fail_open_fallback
  exit 0
fi

if [[ -n "$TMP_BODY" ]]; then
  if [[ "$HTTP_CODE" =~ ^2[0-9][0-9]$ ]]; then
    if [[ -s "$TMP_BODY" ]]; then
      cat "$TMP_BODY"
    else
      emit_fail_open_fallback
    fi
  else
    echo "[codebar][WARN] Codebar server returned HTTP ${HTTP_CODE:-unknown} (${CODEBAR_URL}); continuing without blocking." >&2
    emit_fail_open_fallback
  fi
else
  if [[ -n "$BODY" ]]; then
    printf '%s' "$BODY"
  else
    emit_fail_open_fallback
  fi
fi

exit 0

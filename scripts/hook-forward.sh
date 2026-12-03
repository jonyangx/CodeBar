#!/usr/bin/env bash
# Forward hook JSON from stdin to Codebar HTTP server.
# Safe fail-open behavior: if the backend server is stopped, unreachable,
# or returns a non-2xx status, log a warning to stderr and exit 0 so
# Claude CLI / Pi Agent CLI is never interrupted.
set -u

CODEBAR_URL="${CODEBAR_URL:-http://10.65.168.100:${CODEBAR_PORT:-17527}/hook}"
CODEBAR_HOOK_CONNECT_TIMEOUT="${CODEBAR_HOOK_CONNECT_TIMEOUT:-2}"
CODEBAR_HOOK_MAX_TIME="${CODEBAR_HOOK_MAX_TIME:-360}"
CODEBAR_CLIENT="${CODEBAR_CLIENT:-}"

INPUT="$(cat 2>/dev/null || true)"
if [[ -z "$INPUT" ]]; then
  exit 0
fi

if ! command -v curl >/dev/null 2>&1; then
  echo "[codebar][WARN] curl not found; skipping hook forward to ${CODEBAR_URL}" >&2
  exit 0
fi

TMP_BODY="$(mktemp 2>/dev/null || true)"
cleanup() {
  [[ -n "${TMP_BODY:-}" && -f "$TMP_BODY" ]] && rm -f "$TMP_BODY"
}
trap cleanup EXIT

CURL_ARGS=(
  -sS
  --connect-timeout "$CODEBAR_HOOK_CONNECT_TIMEOUT"
  --max-time "$CODEBAR_HOOK_MAX_TIME"
  -X POST "$CODEBAR_URL"
  -H "Content-Type: application/json"
  --data-binary "$INPUT"
)

if [[ -n "$CODEBAR_CLIENT" ]]; then
  CURL_ARGS+=(-H "X-Codebar-Client: ${CODEBAR_CLIENT}")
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
  exit 0
fi

if [[ -n "$TMP_BODY" ]]; then
  if [[ "$HTTP_CODE" =~ ^2[0-9][0-9]$ ]]; then
    cat "$TMP_BODY"
  else
    echo "[codebar][WARN] Codebar server returned HTTP ${HTTP_CODE:-unknown} (${CODEBAR_URL}); continuing without blocking." >&2
  fi
else
  printf '%s' "$BODY"
fi

exit 0

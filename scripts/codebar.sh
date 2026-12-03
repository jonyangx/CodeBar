#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

RUN_DIR="${CODEBAR_RUN_DIR:-$PROJECT_DIR/run}"
PID_FILE="$RUN_DIR/codebar.pid"
LOG_FILE="$RUN_DIR/codebar.log"

CODEBAR_HOST="${CODEBAR_HOST:-0.0.0.0}"
CODEBAR_PORT="${CODEBAR_PORT:-17527}"
CODEBAR_WAIT_TIMEOUT_SECS="${CODEBAR_WAIT_TIMEOUT_SECS:-300}"
CODEBAR_DIM_AFTER_SECS="${CODEBAR_DIM_AFTER_SECS:-300}"
CODEBAR_EXPIRE_AFTER_SECS="${CODEBAR_EXPIRE_AFTER_SECS:-480}"
CODEBAR_SHUTDOWN_TIMEOUT_SECS="${CODEBAR_SHUTDOWN_TIMEOUT_SECS:-5}"
CODEBAR_START_WAIT_SECS="${CODEBAR_START_WAIT_SECS:-10}"
CODEBAR_STOP_WAIT_SECS="${CODEBAR_STOP_WAIT_SECS:-12}"
RUST_LOG="${RUST_LOG:-codebar=info}"

if [[ "$CODEBAR_HOST" == "0.0.0.0" || "$CODEBAR_HOST" == "::" ]]; then
  PROBE_HOST="127.0.0.1"
else
  PROBE_HOST="$CODEBAR_HOST"
fi
HEALTH_URL="http://${PROBE_HOST}:${CODEBAR_PORT}/health"

find_binary() {
  if [[ -n "${CODEBAR_BIN:-}" && -x "$CODEBAR_BIN" ]]; then
    echo "$CODEBAR_BIN"
    return 0
  fi
  for candidate in \
    "$PROJECT_DIR/bin/codebar" \
    "$PROJECT_DIR/target/release/codebar" \
    "$PROJECT_DIR/target/debug/codebar"; do
    if [[ -x "$candidate" ]]; then
      echo "$candidate"
      return 0
    fi
  done
  return 1
}

is_codebar_pid() {
  local pid="$1"
  [[ -n "$pid" ]] || return 1
  kill -0 "$pid" 2>/dev/null || return 1
  if command -v ps >/dev/null 2>&1; then
    local cmd
    cmd="$(ps -p "$pid" -o args= 2>/dev/null || ps -p "$pid" -o comm= 2>/dev/null || true)"
    if [[ -n "$cmd" && "$cmd" != *codebar* ]]; then
      return 1
    fi
  fi
  return 0
}

get_running_pid() {
  if [[ ! -f "$PID_FILE" ]]; then
    return 1
  fi
  local pid
  pid="$(tr -d '[:space:]' < "$PID_FILE" 2>/dev/null || true)"
  if is_codebar_pid "$pid"; then
    echo "$pid"
    return 0
  fi
  return 1
}

health_is_ok() {
  command -v curl >/dev/null 2>&1 || return 1
  local body
  body="$(curl -fsS --connect-timeout 1 --max-time 2 "$HEALTH_URL" 2>/dev/null || true)"
  [[ "$body" == *'"status":"ok"'* ]]
}

port_is_listening() {
  if command -v curl >/dev/null 2>&1; then
    curl -sS --connect-timeout 1 --max-time 1 "$HEALTH_URL" >/dev/null 2>&1 && return 0
  fi
  if command -v lsof >/dev/null 2>&1; then
    lsof -iTCP:"$CODEBAR_PORT" -sTCP:LISTEN -t >/dev/null 2>&1 && return 0
  elif command -v ss >/dev/null 2>&1; then
    ss -ltn "sport = :$CODEBAR_PORT" 2>/dev/null | grep -q ":$CODEBAR_PORT" && return 0
  fi
  return 1
}

cmd_start() {
  mkdir -p "$RUN_DIR"

  local existing_pid
  if existing_pid="$(get_running_pid)"; then
    echo "[codebar] Already running (PID: $existing_pid, http://${PROBE_HOST}:${CODEBAR_PORT})"
    return 0
  fi

  if [[ -f "$PID_FILE" ]]; then
    echo "[codebar] Cleaning up stale PID file: $PID_FILE"
    rm -f "$PID_FILE"
  fi

  if port_is_listening; then
    echo "[codebar] Port ${CODEBAR_PORT} is already in use by another process. Aborting start." >&2
    return 1
  fi

  local bin
  if ! bin="$(find_binary)"; then
    echo "[codebar] Binary not found. Please build first: ./scripts/build.sh (or cargo build --release)" >&2
    return 1
  fi

  echo "[codebar] Starting $bin on http://${CODEBAR_HOST}:${CODEBAR_PORT} ..."
  RUST_LOG="$RUST_LOG" \
  CODEBAR_HOST="$CODEBAR_HOST" \
  CODEBAR_PORT="$CODEBAR_PORT" \
  CODEBAR_WAIT_TIMEOUT_SECS="$CODEBAR_WAIT_TIMEOUT_SECS" \
  CODEBAR_DIM_AFTER_SECS="$CODEBAR_DIM_AFTER_SECS" \
  CODEBAR_EXPIRE_AFTER_SECS="$CODEBAR_EXPIRE_AFTER_SECS" \
  CODEBAR_SHUTDOWN_TIMEOUT_SECS="$CODEBAR_SHUTDOWN_TIMEOUT_SECS" \
  nohup "$bin" "$@" >> "$LOG_FILE" 2>&1 < /dev/null &

  local pid=$!
  echo "$pid" > "$PID_FILE"

  local max_ticks=$(( CODEBAR_START_WAIT_SECS * 5 ))
  local ready=0
  for _ in $(seq 1 "$max_ticks"); do
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "[codebar] Failed to start. Recent logs:" >&2
      tail -n 30 "$LOG_FILE" >&2 || true
      rm -f "$PID_FILE"
      return 1
    fi
    if command -v curl >/dev/null 2>&1; then
      if health_is_ok; then
        ready=1
        break
      fi
    else
      ready=1
      break
    fi
    sleep 0.2
  done

  if [[ "$ready" -eq 1 ]]; then
    echo "[codebar] Started successfully (PID: $pid)"
    echo "[codebar] Web UI:   http://${PROBE_HOST}:${CODEBAR_PORT}"
    echo "[codebar] Hook URL: http://${PROBE_HOST}:${CODEBAR_PORT}/hook"
    echo "[codebar] Pi Hook:  http://${PROBE_HOST}:${CODEBAR_PORT}/hook/pi"
    echo "[codebar] Log file: $LOG_FILE"
  else
    echo "[codebar] Process is running (PID: $pid) but ${HEALTH_URL} did not become ready within ${CODEBAR_START_WAIT_SECS}s. Check $LOG_FILE" >&2
    return 1
  fi
}

cmd_stop() {
  local pid
  if ! pid="$(get_running_pid)"; then
    if [[ -f "$PID_FILE" ]]; then
      echo "[codebar] Removing stale PID file ($PID_FILE)."
      rm -f "$PID_FILE"
    else
      echo "[codebar] Not running."
    fi
    return 0
  fi

  echo "[codebar] Sending SIGTERM to PID $pid (graceful shutdown)..."
  kill -TERM "$pid" 2>/dev/null || true

  local max_ticks=$(( CODEBAR_STOP_WAIT_SECS * 5 ))
  local stopped=0
  for _ in $(seq 1 "$max_ticks"); do
    if ! kill -0 "$pid" 2>/dev/null; then
      stopped=1
      break
    fi
    sleep 0.2
  done

  if [[ "$stopped" -ne 1 ]]; then
    echo "[codebar] Graceful stop timed out after ${CODEBAR_STOP_WAIT_SECS}s, sending SIGKILL to PID $pid ..."
    kill -KILL "$pid" 2>/dev/null || true
    for _ in $(seq 1 15); do
      if ! kill -0 "$pid" 2>/dev/null; then
        break
      fi
      sleep 0.1
    done
  fi

  # Wait briefly for port release so immediate restart never hits EADDRINUSE
  for _ in $(seq 1 15); do
    if ! port_is_listening; then
      break
    fi
    sleep 0.1
  done

  rm -f "$PID_FILE"
  if [[ "$stopped" -eq 1 ]]; then
    echo "[codebar] Stopped gracefully."
  else
    echo "[codebar] Force stopped."
  fi
}

cmd_restart() {
  cmd_stop
  cmd_start "$@"
}

cmd_status() {
  local pid
  if pid="$(get_running_pid)"; then
    echo "[codebar] Running (PID: $pid, url: http://${PROBE_HOST}:${CODEBAR_PORT})"
    if command -v curl >/dev/null 2>&1; then
      curl -fsS --max-time 2 "$HEALTH_URL" 2>/dev/null && echo "" || true
    fi
  else
    echo "[codebar] Stopped"
    return 1
  fi
}

cmd_logs() {
  if [[ ! -f "$LOG_FILE" ]]; then
    echo "[codebar] Log file not found: $LOG_FILE"
    return 1
  fi
  tail -n "${1:-100}" -f "$LOG_FILE"
}

ACTION="${1:-}"
shift || true

case "$ACTION" in
  start)   cmd_start "$@" ;;
  stop)    cmd_stop ;;
  restart) cmd_restart "$@" ;;
  status)  cmd_status ;;
  logs)    cmd_logs "$@" ;;
  *)
    echo "Usage: $0 {start|stop|restart|status|logs} [extra codebar args]"
    exit 1
    ;;
esac

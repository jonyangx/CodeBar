#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

cd "$PROJECT_DIR"

echo "[codebar] Building web UI (Vite -> static/dist)..."
if [ ! -d "$PROJECT_DIR/web/node_modules" ]; then
    echo "[codebar] Installing web dependencies..."
    (cd "$PROJECT_DIR/web" && npm ci --no-audit --no-fund 2>/dev/null || npm install --no-audit --no-fund)
fi
(cd "$PROJECT_DIR/web" && npm run build)

echo "[codebar] Building release binary..."
cargo build --release "$@"

mkdir -p "$PROJECT_DIR/bin"
cp "$PROJECT_DIR/target/release/codebar" "$PROJECT_DIR/bin/codebar"
chmod +x "$PROJECT_DIR/bin/codebar"

echo "[codebar] Build complete: $PROJECT_DIR/bin/codebar"
ls -lh "$PROJECT_DIR/bin/codebar"

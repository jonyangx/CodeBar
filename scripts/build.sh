#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

cd "$PROJECT_DIR"
echo "[codebar] Building release binary..."
cargo build --release "$@"

mkdir -p "$PROJECT_DIR/bin"
cp "$PROJECT_DIR/target/release/codebar" "$PROJECT_DIR/bin/codebar"
chmod +x "$PROJECT_DIR/bin/codebar"

echo "[codebar] Build complete: $PROJECT_DIR/bin/codebar"
ls -lh "$PROJECT_DIR/bin/codebar"

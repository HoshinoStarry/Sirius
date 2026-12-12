#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_DIR="$ROOT_DIR/app"
RUST_DIR="$ROOT_DIR/rust"
WEB_DIR="$APP_DIR/build/web"
BIN="$RUST_DIR/target/release/sod-server"

if [ ! -f "$WEB_DIR/index.html" ]; then
  echo "[1/3] 构建 Flutter Web 门户与管理前端 (--base-href /)..."
  (cd "$APP_DIR" && flutter build web --release --base-href /)
else
  echo "[1/3] 已检测到 Flutter Web 构建产物: $WEB_DIR"
fi

echo "[2/3] 编译纯 Rust 独立服务端 sod-server..."
(cd "$RUST_DIR" && cargo build --release --bin sod-server)

echo "[3/3] 启动 sod-server..."
exec "$BIN" serve --web-dir "$WEB_DIR" "$@"

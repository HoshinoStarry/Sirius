#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REMOTE_HOST="${SIRIUS_DEPLOY_HOST:?SIRIUS_DEPLOY_HOST is required (e.g. user@host)}"
REMOTE_WEB_DIR="${SIRIUS_WEB_DIR:-/opt/sirius-server/web}"
REMOTE_RUST_DIR="${SIRIUS_RUST_BUILD_DIR:-/opt/sirius-server-build/rust}"
REMOTE_BIN_PATH="${SIRIUS_BIN_PATH:-/opt/sirius-server/sod-server}"
CF_ZONE_ID="${SIRIUS_CF_ZONE_ID:-}"

DO_WEB=0
DO_BACKEND=0

if [ "$#" -eq 0 ]; then
  DO_WEB=1
  DO_BACKEND=1
else
  for arg in "$@"; do
    case "$arg" in
      --web) DO_WEB=1 ;;
      --backend) DO_BACKEND=1 ;;
      --all) DO_WEB=1; DO_BACKEND=1 ;;
      *)
        echo "Usage: $0 [--web] [--backend] [--all]" >&2
        exit 1
        ;;
    esac
  done
fi

if [ "$DO_WEB" -eq 1 ]; then
  echo "==> [Web] Running flutter analyze & build web..."
  cd "$ROOT_DIR/app"
  flutter analyze
  flutter build web --release --base-href / --no-tree-shake-icons

  cp build/web/assets/fonts/MaterialIcons-Regular.otf build/web/assets/fonts/MaterialIcons-Full.otf
  python3 - <<'PY'
import gzip, json, os, shutil, subprocess

p = 'build/web/assets/FontManifest.json'
data = json.load(open(p))
for fam in data:
    if fam.get('family') == 'MaterialIcons':
        for f in fam.get('fonts', []):
            f['asset'] = 'fonts/MaterialIcons-Full.otf'
with open(p, 'w') as fh:
    json.dump(data, fh, separators=(',', ':'))

has_brotli = shutil.which('brotli') is not None
exts = {'.js', '.mjs', '.wasm', '.otf', '.ttf', '.json', '.html', '.css'}
compressed = 0
for root, _, files in os.walk('build/web'):
    for fn in files:
        if any(fn.endswith(e) for e in exts):
            src = os.path.join(root, fn)
            with open(src, 'rb') as f_in, gzip.open(src + '.gz', 'wb', compresslevel=9) as f_out:
                shutil.copyfileobj(f_in, f_out)
            if has_brotli:
                subprocess.run(['brotli', '-q', '11', '-f', '-k', src], check=False)
            compressed += 1
print(f"Pre-compressed {compressed} web assets (gzip + brotli={has_brotli})")
PY

  echo "==> [Web] Syncing to $REMOTE_HOST:$REMOTE_WEB_DIR ..."
  rsync -az --delete --exclude 'static' "$ROOT_DIR/app/build/web/" "$REMOTE_HOST:$REMOTE_WEB_DIR/"
  ssh "$REMOTE_HOST" "chmod -R a+rX '$REMOTE_WEB_DIR'"
fi

if [ "$DO_BACKEND" -eq 1 ]; then
  echo "==> [Backend] Running unit tests..."
  cd "$ROOT_DIR/rust"
  cargo test --lib

  echo "==> [Backend] Syncing source & building release binary on $REMOTE_HOST..."
  rsync -az --delete --exclude 'target' "$ROOT_DIR/rust/sod-core/" "$REMOTE_HOST:$REMOTE_RUST_DIR/sod-core/"
  rsync -az "$ROOT_DIR/rust/Cargo.lock" "$REMOTE_HOST:$REMOTE_RUST_DIR/Cargo.lock"
  ssh "$REMOTE_HOST" "cd '$REMOTE_RUST_DIR' && /root/.cargo/bin/cargo build --release --bin sod-server"

  echo "==> [Backend] Restarting sod-server..."
  ssh "$REMOTE_HOST" "set -e
    systemctl stop sod-server
    install -o root -g sod -m 755 '$REMOTE_RUST_DIR/target/release/sod-server' '$REMOTE_BIN_PATH'
    systemctl start sod-server
    sleep 2
    systemctl is-active sod-server"
fi

if [ -n "$CF_ZONE_ID" ]; then
  echo "==> Done! Note: if Cloudflare CDN cached old edge files, purge zone $CF_ZONE_ID."
else
  echo "==> Done! Note: if Cloudflare CDN cached old edge files, purge your Cloudflare zone cache."
fi

#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
RUST_DIR="$ROOT/rust"
OUT_FW="$ROOT/app/ios/Frameworks/SodCore.xcframework"

echo "Building sod-core for iOS device (aarch64-apple-ios) & simulator (aarch64-apple-ios-sim)..."
rustup target add aarch64-apple-ios aarch64-apple-ios-sim

cd "$RUST_DIR"
cargo build --release -p sod-core --target aarch64-apple-ios
cargo build --release -p sod-core --target aarch64-apple-ios-sim

HEADER_DIR="$RUST_DIR/sod-core/include"
cp "$HEADER_DIR/sod_core.h" "$ROOT/app/ios/Runner/sod_core.h"
cp "$HEADER_DIR/sod_core.h" "$ROOT/app/ios/PacketTunnel/sod_core.h"
cat > "$HEADER_DIR/module.modulemap" <<'EOF'
module SodCore {
    header "sod_core.h"
    export *
}
EOF

rm -rf "$OUT_FW"
mkdir -p "$(dirname "$OUT_FW")"
xcodebuild -create-xcframework \
  -library "$RUST_DIR/target/aarch64-apple-ios/release/libsod_core.a" -headers "$HEADER_DIR" \
  -library "$RUST_DIR/target/aarch64-apple-ios-sim/release/libsod_core.a" -headers "$HEADER_DIR" \
  -output "$OUT_FW"

echo "Created $OUT_FW"

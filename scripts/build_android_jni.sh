#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
RUST_DIR="$ROOT/rust"
JNI_DIR="$ROOT/app/android/app/src/main/jniLibs"

rustup target add aarch64-linux-android armv7-linux-androideabi

cd "$RUST_DIR"

if command -v cargo-ndk >/dev/null 2>&1; then
  cargo ndk -t arm64-v8a -t armeabi-v7a -o "$JNI_DIR" build --release -p sod-core
  echo "Built Android JNI libraries via cargo-ndk into $JNI_DIR"
  exit 0
fi

SDK_ROOT="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
NDK_DIR="${ANDROID_NDK_HOME:-}"
if [ -z "$NDK_DIR" ] && [ -d "$SDK_ROOT/ndk" ]; then
  if [ -d "$SDK_ROOT/ndk/28.2.13676358" ]; then
    NDK_DIR="$SDK_ROOT/ndk/28.2.13676358"
  else
    NDK_DIR="$(ls -d "$SDK_ROOT"/ndk/* 2>/dev/null | sort -V | tail -n 1 || true)"
  fi
fi

if [ -z "$NDK_DIR" ] || [ ! -d "$NDK_DIR" ]; then
  echo "Android NDK not found under $SDK_ROOT/ndk (and cargo-ndk not installed)."
  exit 1
fi

HOST_TAG=""
for cand in darwin-arm64 darwin-x86_64 linux-x86_64; do
  if [ -d "$NDK_DIR/toolchains/llvm/prebuilt/$cand/bin" ]; then
    HOST_TAG="$cand"
    break
  fi
done
if [ -z "$HOST_TAG" ]; then
  echo "Unsupported NDK prebuilt toolchain directory under $NDK_DIR/toolchains/llvm/prebuilt"
  exit 1
fi

BIN="$NDK_DIR/toolchains/llvm/prebuilt/$HOST_TAG/bin"
API=24

echo "Using Android NDK ($NDK_DIR, host=$HOST_TAG, api=$API)..."

# 1. arm64-v8a (aarch64-linux-android)
CC_aarch64_linux_android="$BIN/aarch64-linux-android${API}-clang" \
CXX_aarch64_linux_android="$BIN/aarch64-linux-android${API}-clang++" \
AR_aarch64_linux_android="$BIN/llvm-ar" \
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$BIN/aarch64-linux-android${API}-clang" \
  cargo build --release -p sod-core --target aarch64-linux-android

# 2. armeabi-v7a (armv7-linux-androideabi)
CC_armv7_linux_androideabi="$BIN/armv7a-linux-androideabi${API}-clang" \
CXX_armv7_linux_androideabi="$BIN/armv7a-linux-androideabi${API}-clang++" \
AR_armv7_linux_androideabi="$BIN/llvm-ar" \
CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER="$BIN/armv7a-linux-androideabi${API}-clang" \
  cargo build --release -p sod-core --target armv7-linux-androideabi

mkdir -p "$JNI_DIR/arm64-v8a" "$JNI_DIR/armeabi-v7a"
cp "$RUST_DIR/target/aarch64-linux-android/release/libsod_core.so" "$JNI_DIR/arm64-v8a/libsod_core.so"
cp "$RUST_DIR/target/armv7-linux-androideabi/release/libsod_core.so" "$JNI_DIR/armeabi-v7a/libsod_core.so"

echo "Built Android JNI libraries into $JNI_DIR:"
ls -lh "$JNI_DIR/arm64-v8a/libsod_core.so" "$JNI_DIR/armeabi-v7a/libsod_core.so"

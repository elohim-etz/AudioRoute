#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BUILD="$ROOT/build"
DIST="$ROOT/dist"
mkdir -p "$BUILD" "$DIST"

command -v cargo >/dev/null || { echo "✖ Rust/cargo missing"; exit 1; }
command -v cargo-ndk >/dev/null || { echo "✖ cargo-ndk missing: cargo install cargo-ndk --locked"; exit 1; }
command -v javac >/dev/null || { echo "✖ JDK missing"; exit 1; }
command -v zip >/dev/null || { echo "✖ zip missing"; exit 1; }

: "${ANDROID_NDK_HOME:=${ANDROID_NDK_LATEST_HOME:-${ANDROID_NDK_ROOT:-}}}"
[ -n "${ANDROID_NDK_HOME:-}" ] && [ -d "$ANDROID_NDK_HOME" ] || {
  echo "✖ Set ANDROID_NDK_HOME to your NDK path"; exit 1; }
export ANDROID_NDK_HOME

D8="${D8:-}"
if [ -z "$D8" ]; then
  SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
  BT="$(ls -d "$SDK"/build-tools/* 2>/dev/null | sort -V | tail -1 || true)"
  [ -n "$BT" ] && [ -x "$BT/d8" ] || { echo "✖ d8 not found; install SDK build-tools or set D8=/path/to/d8"; exit 1; }
  D8="$BT/d8"
fi

echo "▶ Building Rust core…"

export ANDROID_NDK_ROOT="${ANDROID_NDK_LATEST_HOME:-$ANDROID_NDK_HOME}"
export ANDROID_NDK_HOME="$ANDROID_NDK_ROOT"

(
  cd core
  cargo ndk \
    --target arm64-v8a \
    --target armeabi-v7a \
    --target x86_64 \
    --platform 21 \
    build --release
)

declare -A ABI=(
  [aarch64-linux-android]=arm64
  [armv7-linux-androideabi]=arm
  [x86_64-linux-android]=x64
)
for TRIPLE in "${!ABI[@]}"; do
  BIN="core/target/$TRIPLE/release/audioroute"
  [ -f "$BIN" ] || { echo "✖ missing $BIN"; exit 1; }
  mkdir -p "module/bin/${ABI[$TRIPLE]}"
  cp -f "$BIN" "module/bin/${ABI[$TRIPLE]}/audioroute"
done

# ---------- Java shim -> dex ----------
echo "▶ Building routing bridge (dex)…"
mkdir -p "$BUILD/bridge" "$BUILD/dex"
javac -Xlint:-options -source 8 -target 8 -d "$BUILD/bridge" \
  bridge/src/com/audioroute/Bridge.java
find "$BUILD/bridge" -name '*.class' -print0 | xargs -0 "$D8" \
  --release --no-desugaring --min-api 21 --output "$BUILD/dex"
cp -f "$BUILD/dex/classes.dex" module/bridge/bridge.dex

# ---------- package ----------
VER="$(grep '^version=' module/module.prop | cut -d= -f2)"
ZIP="$DIST/AudioRoute-$VER.zip"
rm -f "$ZIP"
( cd module && zip -qr "$ZIP" . -x '*.gitkeep' )
echo "✔ Module ready: $ZIP"
echo "  Flash it in KernelSU / APatch / Magisk, reboot, open the WebUI."

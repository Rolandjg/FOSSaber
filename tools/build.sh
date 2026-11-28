#!/usr/bin/env bash
# Build the Rust GDExtension and copy it into res://bin/<platform>/<profile>/.
#
#   tools/build.sh [debug|release] [native|linux|windows|macos|android|all]   (defaults: debug native)
#
# Runs on Linux and macOS. "native" is the OS you're on. Windows can be cross-built from Linux
# (mingw); on Windows itself use tools/build.ps1. macOS builds only run on a Mac.
# "all" = native + android (+ windows when on Linux).
set -euo pipefail

PROFILE="${1:-debug}"
PLATFORMS="${2:-native}"

case "$(uname -s)" in
    Linux)  HOST=linux;  NDK_HOST=linux-x86_64 ;;
    Darwin) HOST=macos;  NDK_HOST=darwin-x86_64 ;;   # the NDK ships x86_64 tools only; Rosetta runs them on Apple Silicon
    *) echo "unsupported host $(uname -s): on Windows use tools/build.ps1" >&2; exit 1 ;;
esac

case "$PLATFORMS" in
    native) PLATFORMS="$HOST" ;;
    all) [[ "$HOST" == linux ]] && PLATFORMS="linux windows android" || PLATFORMS="macos android" ;;
esac

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
if [[ "$HOST" == macos ]]; then DEFAULT_SDK="$HOME/Library/Android/sdk"; else DEFAULT_SDK="$HOME/Android/Sdk"; fi
ANDROID_HOME="${ANDROID_HOME:-$DEFAULT_SDK}"
NDK_VERSION="${NDK_VERSION:-28.1.13356709}"
ANDROID_API=29   # Quest 2 runs Android 12+ (API 32); 29 is the safe floor.

CARGO_FLAGS=()
[[ "$PROFILE" == "release" ]] && CARGO_FLAGS+=(--release)

# Build one target and copy its library to bin/<platform>/<profile>/.
#   build <rust-target-or-empty-for-host> <library-file-name> <platform>
build() {
    local target="$1" artifact="$2" platform="$3" outdir
    # ${a[@]+"${a[@]}"} expands an empty array safely under `set -u` on macOS's old bash 3.2.
    if [[ -n "$target" ]]; then
        (cd "$ROOT/rust" && cargo build ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"} --target "$target")
        outdir="$ROOT/rust/target/$target/$PROFILE"
    else
        (cd "$ROOT/rust" && cargo build ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"})
        outdir="$ROOT/rust/target/$PROFILE"
    fi
    mkdir -p "$ROOT/bin/$platform/$PROFILE"
    cp "$outdir/$artifact" "$ROOT/bin/$platform/$PROFILE/"
    echo "==> bin/$platform/$PROFILE/$artifact"
}

for p in $PLATFORMS; do
    case "$p" in
        linux)
            [[ "$HOST" == linux ]] || { echo "linux builds need a Linux host" >&2; exit 1; }
            build "" libjello_saber.so linux ;;
        macos)
            [[ "$HOST" == macos ]] || { echo "macos builds need a Mac" >&2; exit 1; }
            build "" libjello_saber.dylib macos ;;
        windows)
            [[ "$HOST" == linux ]] || { echo "windows cross-builds are set up for Linux only" >&2; exit 1; }
            export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
            build x86_64-pc-windows-gnu jello_saber.dll windows ;;
        android)
            NDK_BIN="$ANDROID_HOME/ndk/$NDK_VERSION/toolchains/llvm/prebuilt/$NDK_HOST/bin"
            [[ -d "$NDK_BIN" ]] || { echo "NDK not found at $NDK_BIN (set ANDROID_HOME / NDK_VERSION)" >&2; exit 1; }
            export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK_BIN/aarch64-linux-android${ANDROID_API}-clang"
            export CC_aarch64_linux_android="$CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"
            export AR_aarch64_linux_android="$NDK_BIN/llvm-ar"
            build aarch64-linux-android libjello_saber.so android ;;
        *) echo "unknown platform: $p" >&2; exit 1 ;;
    esac
done

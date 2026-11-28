#!/usr/bin/env bash
# Download the Godot editor for this runner's OS into $RUNNER_TEMP/godot and export GODOT
# (path to the binary) through $GITHUB_ENV.
#
#   .github/scripts/install_godot.sh [templates]
#
# With "templates", also install the export templates CI needs (Linux, Windows, macOS, Android
# source) into Godot's template folder. The full .tpz is ~1.3 GB, so only those files are kept.
set -euo pipefail

VERSION="${GODOT_VERSION:?set GODOT_VERSION, e.g. 4.7.2}"
BASE="https://github.com/godotengine/godot-builds/releases/download/${VERSION}-stable"
TMP="${RUNNER_TEMP:-/tmp}"
# Git Bash on Windows: turn D:\a\_temp into /d/a/_temp so every tool agrees on the path.
command -v cygpath >/dev/null 2>&1 && TMP="$(cygpath -u "$TMP")"
DIR="$TMP/godot"
mkdir -p "$DIR"

case "$(uname -s)" in
    Linux)  ZIP="Godot_v${VERSION}-stable_linux.x86_64.zip"; BIN="$DIR/Godot_v${VERSION}-stable_linux.x86_64" ;;
    Darwin) ZIP="Godot_v${VERSION}-stable_macos.universal.zip"; BIN="$DIR/Godot.app/Contents/MacOS/Godot" ;;
    MINGW*|MSYS*|CYGWIN*)
            # The _console build prints to stdout, which the smoke test reads.
            ZIP="Godot_v${VERSION}-stable_win64.exe.zip"; BIN="$DIR/Godot_v${VERSION}-stable_win64_console.exe" ;;
    *) echo "unsupported OS $(uname -s)" >&2; exit 1 ;;
esac

if [[ ! -e "$BIN" ]]; then
    curl -fsSL --retry 3 -o "$DIR/$ZIP" "$BASE/$ZIP"
    if command -v unzip >/dev/null 2>&1; then unzip -q -o "$DIR/$ZIP" -d "$DIR"; else 7z x -y -o"$DIR" "$DIR/$ZIP" > /dev/null; fi
    rm "$DIR/$ZIP"
fi
chmod +x "$BIN" 2>/dev/null || true
echo "GODOT=$BIN" >> "${GITHUB_ENV:-/dev/null}"
"$BIN" --version

if [[ "${1:-}" == templates ]]; then
    TPL="$HOME/.local/share/godot/export_templates/${VERSION}.stable"
    if [[ -f "$TPL/android_source.zip" ]]; then
        echo "export templates already installed (cache hit)"
    else
        mkdir -p "$TPL"
        TPZ="$DIR/templates.tpz"
        curl -fsSL --retry 3 -o "$TPZ" "$BASE/Godot_v${VERSION}-stable_export_templates.tpz"
        unzip -q -o -j "$TPZ" -d "$TPL" \
            templates/version.txt \
            templates/linux_release.x86_64 templates/linux_debug.x86_64 \
            templates/windows_release_x86_64.exe templates/windows_release_x86_64_console.exe \
            templates/windows_debug_x86_64.exe templates/windows_debug_x86_64_console.exe \
            templates/macos.zip templates/android_source.zip
        rm "$TPZ"
    fi
    ls -la "$TPL"
fi

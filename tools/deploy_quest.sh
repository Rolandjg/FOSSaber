#!/usr/bin/env bash
# Build the Rust extension for Quest, export the APK, install and launch it over adb.
#
#   tools/deploy_quest.sh [debug|release] [--no-launch] [--log]
#
# Needs: Quest in developer mode + USB connected (check with `adb devices`).
# Env: GODOT (Godot binary), JAVA_HOME (JDK 17), ANDROID_HOME. Linux and macOS; Windows: deploy_quest.ps1.
set -euo pipefail

PROFILE="debug"; LAUNCH=1; LOG=0
for a in "$@"; do
    case "$a" in
        debug|release) PROFILE="$a" ;;
        --no-launch) LAUNCH=0 ;;
        --log) LOG=1 ;;
        *) echo "unknown arg: $a" >&2; exit 1 ;;
    esac
done

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PACKAGE="com.jellosaber.game"
APK="$ROOT/build/quest/jello_saber-$PROFILE.apk"

# Find Godot: $GODOT, then godot4 / godot on PATH, then the usual macOS app bundle.
if [[ -z "${GODOT:-}" ]]; then
    for g in godot4 godot /Applications/Godot.app/Contents/MacOS/Godot; do
        if command -v "$g" >/dev/null 2>&1; then GODOT="$g"; break; fi
    done
fi
[[ -n "${GODOT:-}" ]] || { echo "Godot not found: set GODOT=/path/to/godot" >&2; exit 1; }

# Find JDK 17 if JAVA_HOME isn't set (macOS's java_home helper, or a local install).
if [[ -z "${JAVA_HOME:-}" ]]; then
    if [[ -x /usr/libexec/java_home ]]; then
        JAVA_HOME="$(/usr/libexec/java_home -v 17 2>/dev/null || true)"
    elif [[ -d "$HOME/.local/opt/jdk17" ]]; then
        JAVA_HOME="$HOME/.local/opt/jdk17"
    fi
fi
[[ -n "${JAVA_HOME:-}" ]] && export JAVA_HOME

"$ROOT/tools/build.sh" "$PROFILE" android

mkdir -p "$ROOT/build/quest"
TEMPLATE_FLAG=()
[[ -d "$ROOT/android/build" ]] || TEMPLATE_FLAG=(--install-android-build-template)
echo "==> Exporting $APK"
"$GODOT" --headless --path "$ROOT" ${TEMPLATE_FLAG[@]+"${TEMPLATE_FLAG[@]}"} "--export-$PROFILE" "Meta Quest" "$APK"
[[ -f "$APK" ]] || { echo "export failed: no APK produced" >&2; exit 1; }
echo "==> $(du -h "$APK" | cut -f1) APK"

echo "==> Installing"
adb install -r "$APK"

if [[ $LAUNCH -eq 1 ]]; then
    adb shell am force-stop "$PACKAGE" || true
    adb shell monkey -p "$PACKAGE" -c android.intent.category.LAUNCHER 1 >/dev/null
    echo "==> Launched $PACKAGE — put the headset on."
fi

if [[ $LOG -eq 1 ]]; then
    adb logcat -c
    adb logcat -s godot:V GodotRust:V
fi

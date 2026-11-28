#!/usr/bin/env bash
# Screenshot what the Quest shows (the compositor's view: all layers) into $1 (default ./quest.jpg).
# Keeps the headset awake while it sits on the desk (proximity sensor faked as "worn").
# Windows: tools\quest_shot.ps1.
set -euo pipefail
OUT="${1:-quest.jpg}"
adb shell am broadcast -a com.oculus.vrpowermanager.prox_close >/dev/null
before="$(adb shell ls -t /sdcard/Oculus/Screenshots/ 2>/dev/null | head -1 || true)"
adb shell am startservice -n com.oculus.metacam/.capture.CaptureService -a TAKE_SCREENSHOT >/dev/null
for _ in $(seq 20); do
    latest="$(adb shell ls -t /sdcard/Oculus/Screenshots/ 2>/dev/null | head -1 || true)"
    [[ -n "$latest" && "$latest" != "$before" ]] && break
    sleep 0.5
done
[[ "$latest" != "$before" ]] || { echo "no screenshot taken" >&2; exit 1; }
sleep 1
adb pull "/sdcard/Oculus/Screenshots/$latest" "$OUT" >/dev/null
adb shell rm -f "/sdcard/Oculus/Screenshots/$latest"
echo "==> $OUT"

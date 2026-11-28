#!/usr/bin/env bash
# Copy BeatSaver map zips onto the Quest, into the game's user://maps/ folder.
#
#   tools/push_maps_quest.sh map1.zip [map2.zip ...]
#   tools/push_maps_quest.sh --list          # show maps already on the headset
#   tools/push_maps_quest.sh --clear         # delete them
#
# user:// is app-private on Android, so this uses `run-as`, which only works with debug APKs
# (the ones tools/deploy_quest.sh installs). Restart the game to pick up new maps.
# Windows: tools\push_maps_quest.ps1.
set -euo pipefail

PACKAGE="com.jellosaber.game"
DEST="files/maps"   # relative to the app's data dir = Godot's user:// on Android
TMP="/data/local/tmp/jello_saber_map.zip"

# Run a command as the app (inside its private data folder).
runas() { adb shell run-as "$PACKAGE" "$@"; }

[[ $# -gt 0 ]] || { sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 1; }

case "$1" in
    --list) runas ls -la "$DEST"; exit ;;
    --clear) runas rm -rf "$DEST"; echo "cleared"; exit ;;
esac

runas mkdir -p "$DEST"
for f in "$@"; do
    [[ -f "$f" ]] || { echo "not a file: $f" >&2; exit 1; }
    # Keep the name shell-safe on the device side.
    name="$(basename "$f")"
    name="${name//[^A-Za-z0-9._()-]/_}"
    adb push "$f" "$TMP" >/dev/null
    runas cp "$TMP" "$DEST/$name"
    echo "==> $name"
done
adb shell rm -f "$TMP"

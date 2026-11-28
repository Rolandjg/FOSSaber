#!/usr/bin/env bash
# Copy a mod folder (the one with mod.json and main.lua) onto the Quest, into user://mods/.
#
#   tools/push_mod_quest.sh path/to/my_mod [more mods ...]
#   tools/push_mod_quest.sh --list          # show mods already on the headset
#   tools/push_mod_quest.sh --data <id> <folder> <name>   # folder -> user://mod_data/<id>/<name>
#                                           # (e.g. a texture pack: --data voxel_farm my_pack pack)
#
# user:// is app-private on Android, so this uses `run-as`, which only works with debug APKs
# (the ones tools/deploy_quest.sh installs). Then open Mods in the game and press Reload.
# Windows: tools\push_mod_quest.ps1.
set -euo pipefail

PACKAGE="com.jellosaber.game"
DEST="files/mods"   # relative to the app's data dir = Godot's user:// on Android
TMP="/data/local/tmp/jello_saber_mod.tar"

LOCAL_TAR="$(mktemp "${TMPDIR:-/tmp}/jello_mod.XXXXXX")"
trap 'rm -f "$LOCAL_TAR"' EXIT
export COPYFILE_DISABLE=1   # macOS tar: leave out ._ resource-fork files

# Run a command as the app (inside its private data folder).
runas() { adb shell run-as "$PACKAGE" "$@"; }

[[ $# -gt 0 ]] || { sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'; exit 1; }
[[ "$1" == "--list" ]] && { runas ls -la "$DEST"; exit; }

if [[ "$1" == "--data" ]]; then
    [[ $# -eq 4 && -d "$3" ]] || { echo "usage: $0 --data <mod id> <folder> <name>" >&2; exit 1; }
    [[ "$2" =~ ^[a-z0-9_-]+$ && "$4" =~ ^[A-Za-z0-9_.-]+$ ]] || { echo "bad mod id or name" >&2; exit 1; }
    out="files/mod_data/$2/$4"
    tar -C "$3" -cf "$LOCAL_TAR" .
    adb push "$LOCAL_TAR" "$TMP" >/dev/null
    runas rm -rf "$out"
    runas mkdir -p "$out"
    runas tar -xf "$TMP" -C "$out"
    adb shell rm -f "$TMP"
    echo "==> $out"
    exit
fi

runas mkdir -p "$DEST"
for dir in "$@"; do
    [[ -f "$dir/mod.json" && -f "$dir/main.lua" ]] || { echo "not a mod folder (needs mod.json and main.lua): $dir" >&2; exit 1; }
    id="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$dir/mod.json")"
    [[ "$id" =~ ^[a-z0-9_-]+$ ]] || { echo "bad id in $dir/mod.json: $id" >&2; exit 1; }
    tar -C "$dir" -cf "$LOCAL_TAR" .
    adb push "$LOCAL_TAR" "$TMP" >/dev/null
    runas rm -rf "$DEST/$id"
    runas mkdir -p "$DEST/$id"
    runas tar -xf "$TMP" -C "$DEST/$id"
    echo "==> $id"
done
adb shell rm -f "$TMP"

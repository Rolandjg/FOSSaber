#!/usr/bin/env bash
# Set the test flags a debug build on the Quest reads at start (user://debug_args.txt), then
# restart the game. No arguments clears them.
#   tools/quest_args.sh --demo --mod=no-fail
#   tools/quest_args.sh --no-restart --menu-layer=front
# Windows: tools\quest_args.ps1.
set -euo pipefail
PACKAGE="com.jellosaber.game"
RESTART=1
ARGS=()
for a in "$@"; do
    if [[ "$a" == "--no-restart" ]]; then RESTART=0; else ARGS+=("$a"); fi
done
if [[ ${#ARGS[@]} -eq 0 ]]; then
    adb shell "run-as $PACKAGE rm -f files/debug_args.txt"
    echo "==> cleared"
else
    printf '%s\n' "${ARGS[@]}" | adb shell "run-as $PACKAGE sh -c 'cat > files/debug_args.txt'"
    echo "==> ${ARGS[*]}"
fi
if [[ $RESTART -eq 1 ]]; then
    adb shell am force-stop "$PACKAGE"
    adb shell monkey -p "$PACKAGE" -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1
    echo "==> restarted"
fi

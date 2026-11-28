#!/usr/bin/env bash
# Run the game headless in demo mode (autoplayer, bundled demo map) for a few hundred frames and
# fail on any engine error, Rust panic, or if the song never starts.
#
#   GODOT=/path/to/godot .github/scripts/smoke.sh
#
# Expects the debug GDExtension library to be in bin/<platform>/debug/ and the project imported.
set -uo pipefail

TMP="${RUNNER_TEMP:-/tmp}"
# Git Bash on Windows: turn D:\a\_temp into /d/a/_temp so every tool agrees on the path.
command -v cygpath >/dev/null 2>&1 && TMP="$(cygpath -u "$TMP")"
LOG="$TMP/smoke.log"
# A fresh user:// dir so the run never depends on what an earlier step left behind.
export XDG_DATA_HOME="$TMP/smoke-data"

"$GODOT" --headless --path . --xr-mode off --quit-after 600 -- --demo 2>&1 | tee "$LOG"
status=${PIPESTATUS[0]}

fail=0
if [[ $status -ne 0 ]]; then echo "::error::Godot exited with status $status"; fail=1; fi
if grep -nE 'SCRIPT ERROR|USER ERROR|^ERROR:|panicked' "$LOG"; then
    echo "::error::errors in the game log (see above)"; fail=1
fi
if ! grep -q '\[GameSession\] start:' "$LOG"; then
    echo "::error::the demo song never started"; fail=1
fi
exit $fail

# Set the test flags a debug build on the Quest reads at start (user://debug_args.txt), then
# restart the game. No arguments clears them. Windows version of quest_args.sh (untested).
#   powershell -ExecutionPolicy Bypass -File tools\quest_args.ps1 --demo --mod=no-fail
#   powershell -ExecutionPolicy Bypass -File tools\quest_args.ps1 --no-restart --menu-layer=front
$ErrorActionPreference = "Stop"
$Package = "com.jellosaber.game"
$Restart = $true
$flags = @()
foreach ($a in $args) {
    if ($a -eq "--no-restart") { $Restart = $false } else { $flags += $a }
}

if ($flags.Count -eq 0) {
    adb shell "run-as $Package rm -f files/debug_args.txt"
    Write-Host "==> cleared"
} else {
    # Write the file with LF line endings, push it, then copy it into the app's folder.
    $local = New-TemporaryFile
    [IO.File]::WriteAllText($local, (($flags -join "`n") + "`n"))
    adb push $local /data/local/tmp/jello_debug_args.txt | Out-Null
    adb shell "run-as $Package cp /data/local/tmp/jello_debug_args.txt files/debug_args.txt"
    adb shell rm -f /data/local/tmp/jello_debug_args.txt
    Remove-Item $local
    Write-Host "==> $($flags -join ' ')"
}

if ($Restart) {
    adb shell am force-stop $Package
    adb shell monkey -p $Package -c android.intent.category.LAUNCHER 1 | Out-Null
    Write-Host "==> restarted"
}

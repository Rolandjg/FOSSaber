# Screenshot what the Quest shows (the compositor's view: all layers) into a file (default .\quest.jpg).
# Keeps the headset awake while it sits on the desk (proximity sensor faked as "worn").
# Windows version of quest_shot.sh (untested).
#   powershell -ExecutionPolicy Bypass -File tools\quest_shot.ps1 [out.jpg]
param([string]$Out = "quest.jpg")
$ErrorActionPreference = "Stop"
$dir = "/sdcard/Oculus/Screenshots/"

# Newest file name in the headset's screenshot folder (or $null).
function Latest-Shot { (adb shell "ls -t $dir 2>/dev/null" | Select-Object -First 1) }

adb shell am broadcast -a com.oculus.vrpowermanager.prox_close | Out-Null
$before = Latest-Shot
adb shell am startservice -n com.oculus.metacam/.capture.CaptureService -a TAKE_SCREENSHOT | Out-Null
$latest = $before
for ($i = 0; $i -lt 20 -and $latest -eq $before; $i++) {
    Start-Sleep -Milliseconds 500
    $latest = Latest-Shot
}
if (-not $latest -or $latest -eq $before) { throw "no screenshot taken" }
Start-Sleep -Seconds 1   # let the file finish writing
adb pull "$dir$latest" $Out | Out-Null
adb shell rm -f "$dir$latest"
Write-Host "==> $Out"

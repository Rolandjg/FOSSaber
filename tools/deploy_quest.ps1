# Build the Rust extension for Quest, export the APK, install and launch it over adb (Windows).
#   powershell -ExecutionPolicy Bypass -File tools\deploy_quest.ps1 [debug|release] [-NoLaunch] [-Log]
# Needs: Quest in developer mode + USB connected (check with `adb devices`).
# Env: GODOT (Godot binary), JAVA_HOME (JDK 17), ANDROID_HOME. Untested on real Windows machines so far.
param(
    [ValidateSet("debug", "release")][string]$Profile = "debug",
    [switch]$NoLaunch,
    [switch]$Log
)
$ErrorActionPreference = "Stop"
$Root = Resolve-Path "$PSScriptRoot\.."
$Package = "com.jellosaber.game"
$Apk = "$Root\build\quest\jello_saber-$Profile.apk"

# Find Godot: $env:GODOT, then godot4 / godot on PATH.
$Godot = $env:GODOT
if (-not $Godot) {
    foreach ($g in @("godot4", "godot")) {
        if (Get-Command $g -ErrorAction SilentlyContinue) { $Godot = $g; break }
    }
}
if (-not $Godot) { throw "Godot not found: set `$env:GODOT to the Godot .exe" }

& "$PSScriptRoot\build.ps1" -Profile $Profile -Platform android

New-Item -ItemType Directory -Force -Path "$Root\build\quest" | Out-Null
$godotArgs = @("--headless", "--path", "$Root")
if (-not (Test-Path "$Root\android\build")) { $godotArgs += "--install-android-build-template" }
$godotArgs += @("--export-$Profile", "Meta Quest", $Apk)
Write-Host "==> Exporting $Apk"
& $Godot @godotArgs
if (-not (Test-Path $Apk)) { throw "export failed: no APK produced" }
Write-Host ("==> {0:N1} MB APK" -f ((Get-Item $Apk).Length / 1MB))

Write-Host "==> Installing"
adb install -r $Apk
if ($LASTEXITCODE -ne 0) { throw "adb install failed" }

if (-not $NoLaunch) {
    adb shell am force-stop $Package
    adb shell monkey -p $Package -c android.intent.category.LAUNCHER 1 | Out-Null
    Write-Host "==> Launched $Package - put the headset on."
}

if ($Log) {
    adb logcat -c
    adb logcat -s godot:V GodotRust:V
}

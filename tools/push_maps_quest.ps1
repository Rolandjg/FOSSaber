# Copy BeatSaver map zips onto the Quest, into the game's user://maps/ folder.
# Windows version of push_maps_quest.sh (untested).
#   powershell -ExecutionPolicy Bypass -File tools\push_maps_quest.ps1 map1.zip [map2.zip ...]
#   ... tools\push_maps_quest.ps1 --list     # show maps already on the headset
#   ... tools\push_maps_quest.ps1 --clear    # delete them
# Uses `run-as`, so it only works with debug APKs. Restart the game to pick up new maps.
$ErrorActionPreference = "Stop"
$Package = "com.jellosaber.game"
$Dest = "files/maps"   # relative to the app's data dir = Godot's user:// on Android
$Tmp = "/data/local/tmp/jello_saber_map.zip"

if ($args.Count -eq 0) { Get-Content $PSCommandPath -TotalCount 6 | ForEach-Object { $_ -replace '^# ?', '' }; exit 1 }
if ($args[0] -eq "--list") { adb shell run-as $Package ls -la $Dest; exit }
if ($args[0] -eq "--clear") { adb shell run-as $Package rm -rf $Dest; Write-Host "cleared"; exit }

adb shell run-as $Package mkdir -p $Dest
foreach ($f in $args) {
    if (-not (Test-Path $f -PathType Leaf)) { throw "not a file: $f" }
    # Keep the name shell-safe on the device side.
    $name = (Split-Path $f -Leaf) -replace '[^A-Za-z0-9._()-]', '_'
    adb push $f $Tmp | Out-Null
    adb shell run-as $Package cp $Tmp "$Dest/$name"
    Write-Host "==> $name"
}
adb shell rm -f $Tmp

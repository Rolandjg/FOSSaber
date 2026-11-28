# Copy a mod folder (the one with mod.json and main.lua) onto the Quest, into user://mods/.
# Windows version of push_mod_quest.sh (untested). Needs tar.exe (built into Windows 10+).
#   powershell -ExecutionPolicy Bypass -File tools\push_mod_quest.ps1 path\to\my_mod [more mods ...]
#   ... tools\push_mod_quest.ps1 --list                          # mods already on the headset
#   ... tools\push_mod_quest.ps1 --data <id> <folder> <name>     # folder -> user://mod_data/<id>/<name>
# Uses `run-as`, so it only works with debug APKs. Then open Mods in the game and press Reload.
$ErrorActionPreference = "Stop"
$Package = "com.jellosaber.game"
$Dest = "files/mods"   # relative to the app's data dir = Godot's user:// on Android
$Tmp = "/data/local/tmp/jello_saber_mod.tar"

# Tar up a local folder, push it, and unpack it into <out> inside the app's folder (replacing it).
function Push-Folder([string]$Folder, [string]$OutDir) {
    $local = New-TemporaryFile
    tar -C $Folder -cf $local .
    if ($LASTEXITCODE -ne 0) { throw "tar failed for $Folder" }
    adb push $local $Tmp | Out-Null
    Remove-Item $local
    adb shell run-as $Package rm -rf $OutDir
    adb shell run-as $Package mkdir -p $OutDir
    adb shell run-as $Package tar -xf $Tmp -C $OutDir
    adb shell rm -f $Tmp
}

if ($args.Count -eq 0) { Get-Content $PSCommandPath -TotalCount 6 | ForEach-Object { $_ -replace '^# ?', '' }; exit 1 }
if ($args[0] -eq "--list") { adb shell run-as $Package ls -la $Dest; exit }

if ($args[0] -eq "--data") {
    if ($args.Count -ne 4 -or -not (Test-Path $args[2] -PathType Container)) { throw "usage: push_mod_quest.ps1 --data <mod id> <folder> <name>" }
    if ($args[1] -cnotmatch '^[a-z0-9_-]+$' -or $args[3] -notmatch '^[A-Za-z0-9_.-]+$') { throw "bad mod id or name" }
    $out = "files/mod_data/$($args[1])/$($args[3])"
    Push-Folder $args[2] $out
    Write-Host "==> $out"
    exit
}

foreach ($dir in $args) {
    if (-not ((Test-Path "$dir\mod.json") -and (Test-Path "$dir\main.lua"))) {
        throw "not a mod folder (needs mod.json and main.lua): $dir"
    }
    $id = (Get-Content "$dir\mod.json" -Raw | ConvertFrom-Json).id
    if ($id -cnotmatch '^[a-z0-9_-]+$') { throw "bad id in $dir\mod.json: $id" }
    Push-Folder $dir "$Dest/$id"
    Write-Host "==> $id"
}

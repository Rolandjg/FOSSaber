# Build the Rust GDExtension on Windows and copy it into res://bin/<platform>/<profile>/.
#   powershell -ExecutionPolicy Bypass -File tools\build.ps1 [debug|release] [windows|android|all]
# Android needs the NDK (set ANDROID_HOME; NDK_VERSION defaults to the one below).
# Untested on real Windows machines so far: please report problems.
param(
    [ValidateSet("debug", "release")][string]$Profile = "debug",
    [ValidateSet("windows", "android", "all")][string]$Platform = "windows"
)
$ErrorActionPreference = "Stop"
$Root = Resolve-Path "$PSScriptRoot\.."
$AndroidApi = 29   # Quest 2 runs Android 12+ (API 32); 29 is the safe floor.
$NdkVersion = if ($env:NDK_VERSION) { $env:NDK_VERSION } else { "28.1.13356709" }
$AndroidHome = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }

# Run cargo for one target (empty = host) and copy the library to bin\<platform>\<profile>\.
function Build-Target([string]$Target, [string]$Artifact, [string]$Platform) {
    $cargoArgs = @("build")
    if ($Profile -eq "release") { $cargoArgs += "--release" }
    if ($Target) { $cargoArgs += @("--target", $Target) }
    Push-Location "$Root\rust"
    try {
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    } finally { Pop-Location }

    $from = if ($Target) { "$Root\rust\target\$Target\$Profile" } else { "$Root\rust\target\$Profile" }
    $out = "$Root\bin\$Platform\$Profile"
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    Copy-Item "$from\$Artifact" $out -Force
    Write-Host "==> bin\$Platform\$Profile\$Artifact"
}

$platforms = if ($Platform -eq "all") { @("windows", "android") } else { @($Platform) }
foreach ($p in $platforms) {
    if ($p -eq "windows") {
        Build-Target "" "jello_saber.dll" "windows"
    } else {
        $ndkBin = "$AndroidHome\ndk\$NdkVersion\toolchains\llvm\prebuilt\windows-x86_64\bin"
        if (-not (Test-Path $ndkBin)) { throw "NDK not found at $ndkBin (set ANDROID_HOME / NDK_VERSION)" }
        $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$ndkBin\aarch64-linux-android$AndroidApi-clang.cmd"
        $env:CC_aarch64_linux_android = $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER
        $env:AR_aarch64_linux_android = "$ndkBin\llvm-ar.exe"
        Build-Target "aarch64-linux-android" "libjello_saber.so" "android"
    }
}

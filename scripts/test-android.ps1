param(
    [switch]$InstallLatestApk
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$adb = if ($env:ANDROID_HOME) {
    Join-Path $env:ANDROID_HOME "platform-tools\adb.exe"
} else {
    "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe"
}
$apk = Join-Path $repoRoot "src-tauri\gen\android\app\build\outputs\apk\universal\release\app-universal-release.apk"
$flow = Join-Path $repoRoot "tests\maestro\smoke_test.yaml"
$outDir = Join-Path $repoRoot "tests\maestro\artifacts"

if (-not (Test-Path $adb)) { throw "adb not found at $adb" }
$devices = (& $adb devices) | Select-String "\tdevice$"
if (-not $devices) {
    throw "No Android phone connected via USB or Wireless ADB. Connect your phone (or run 'adb connect <ip>:<port>') and retry."
}

if ($InstallLatestApk) {
    if (-not (Test-Path $apk)) { throw "APK not found at $apk" }
    Write-Host "Installing latest signed APK..."
    & $adb install -r $apk
    if ($LASTEXITCODE -ne 0) { throw "adb install failed" }
}

New-Item -ItemType Directory -Force -Path $outDir | Out-Null
Write-Host "Running Maestro test suite on connected phone..."
maestro test (Join-Path $repoRoot "tests\maestro") --test-output-dir $outDir
if ($LASTEXITCODE -ne 0) {
    throw "Maestro test failed with exit code $LASTEXITCODE"
}
Write-Host "Maestro screenshots/output saved to: $outDir"

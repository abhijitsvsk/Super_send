param(
    [string]$ApkPath = "src-tauri\gen\android\app\build\outputs\apk\universal\release\app-universal-release.apk",
    [string]$DeviceSerial = "",
    [switch]$SkipInstall
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $RepoRoot

$adbArgs = @()
if ($DeviceSerial) { $adbArgs += @("-s", $DeviceSerial) }

function Invoke-Adb {
    param([string[]]$AdbCmdArgs)
    & adb @adbArgs @AdbCmdArgs
    if ($LASTEXITCODE -ne 0) { throw "adb $($AdbCmdArgs -join ' ') failed ($LASTEXITCODE)" }
}

Write-Host "=== Super Send Android R8 Release E2E + Logcat Crash Gate ===" -ForegroundColor Cyan

# Confirm device/emulator is online.
$devs = & adb devices
Write-Host $devs
if (-not ($devs -match "\tdevice$")) {
    throw "No Android device or emulator online. Start an emulator or connect your phone via USB."
}

if (-not $SkipInstall) {
    $fullApk = Resolve-Path $ApkPath
    Write-Host "Installing R8 release APK: $fullApk" -ForegroundColor Cyan
    Invoke-Adb @("install", "-r", $fullApk.Path)
}

# Grant camera & notifications permissions cleanly before QR/R8 check.
& adb @adbArgs shell pm grant dev.localinbox.app android.permission.CAMERA 2>$null
& adb @adbArgs shell pm grant dev.localinbox.app android.permission.POST_NOTIFICATIONS 2>$null

# Clear logcat before running flows so we catch every crash, R8 error, or ANR strictly.
Invoke-Adb @("logcat", "-c")

$outDir = Join-Path $RepoRoot "tests\maestro\artifacts_r8_gate"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

# Resolve maestro CLI.
$maestro = Get-Command maestro -ErrorAction SilentlyContinue
if (-not $maestro) {
    $fallback = Join-Path $env:USERPROFILE ".maestro\bin\maestro.bat"
    if (Test-Path $fallback) { $maestro = $fallback } else { throw "Maestro CLI not found on PATH." }
} else {
    $maestro = $maestro.Source
}

$flows = @(
    "tests\maestro\smoke_test.yaml",
    "tests\maestro\02_settings_and_theme.yaml",
    "tests\maestro\03_qr_scanner_r8_check.yaml"
)

foreach ($flow in $flows) {
    Write-Host "Running Maestro flow: $flow" -ForegroundColor Cyan
    & $maestro test $flow --test-output-dir $outDir
    if ($LASTEXITCODE -ne 0) {
        throw "Maestro flow failed: $flow"
    }
}

# Test real cold-start ACTION_SEND Share-Sheet intent (no crash allowed).
Write-Host "Testing cold-start Share-Sheet intent..." -ForegroundColor Cyan
Invoke-Adb @("shell", "am", "force-stop", "dev.localinbox.app")
Invoke-Adb @("shell", "am", "start", "-a", "android.intent.action.SEND", "-t", "text/plain", "--es", "android.intent.extra.TEXT", "https://example.com/share-e2e", "dev.localinbox.app/.MainActivity")
Start-Sleep -Seconds 3

# Strict Logcat Crash Gate!
$logPath = Join-Path $outDir "r8_logcat.txt"
& adb @adbArgs logcat -d -v time > $logPath
$patterns = @(
    "FATAL EXCEPTION",
    "ClassNotFoundException",
    "NoSuchMethodError",
    "ForegroundServiceDidNotStartInTimeException",
    "ANR in dev\.localinbox\.app",
    "AndroidRuntime: E"
)
$hits = @()
foreach ($pat in $patterns) {
    $found = Select-String -Path $logPath -Pattern $pat | Where-Object {
        $_.Line -match "localinbox|barcodescanner|mlkit|tauri|FATAL|ANR|AndroidRuntime"
    }
    if ($found) { $hits += $found }
}

if ($hits.Count -gt 0) {
    Write-Host "LOGCAT CRASH GATE FAILED!" -ForegroundColor Red
    $hits | Select-Object -First 20 | ForEach-Object { Write-Host $_.Line -ForegroundColor Red }
    exit 1
}

Write-Host "PASS: All Android R8 release flows & strict logcat crash gate PASSED! Logs: $logPath" -ForegroundColor Green

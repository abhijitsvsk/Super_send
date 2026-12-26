param(
    [Parameter(Mandatory = $false)]
    [string]$VersionName = "",
    [switch]$SkipBump
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$tauriDir = Join-Path $repoRoot "src-tauri"
$confPath = Join-Path $tauriDir "tauri.conf.json"
$keystoreProps = Join-Path $tauriDir "gen\android\keystore.properties"

if (-not (Test-Path $keystoreProps)) {
    throw "Missing $keystoreProps. Create your permanent release keystore first before running an OTA release build."
}

$conf = Get-Content -Raw $confPath | ConvertFrom-Json
if (-not $conf.bundle.android) {
    $conf.bundle | Add-Member -NotePropertyName "android" -NotePropertyValue ([pscustomobject]@{ versionCode = 1001 })
}

[int]$currentCode = $conf.bundle.android.versionCode
if (-not $SkipBump) {
    $nextCode = $currentCode + 1
    if ($nextCode -le 1000) { $nextCode = 1001 }
    if ($nextCode -ge [int]::MaxValue) { throw "versionCode overflow" }
    $conf.bundle.android.versionCode = $nextCode
    if ($VersionName -ne "") {
        $conf.version = $VersionName
    }
    $json = $conf | ConvertTo-Json -Depth 10
    [System.IO.File]::WriteAllText($confPath, $json, (New-Object System.Text.UTF8Encoding($false)))
}

$finalCode = [int]$conf.bundle.android.versionCode
$finalName = [string]$conf.version
Write-Host "Building Super Send Android ARM64 release v$finalName (versionCode=$finalCode)..."

$env:ANDROID_HOME = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
$env:NDK_HOME = if ($env:NDK_HOME) { $env:NDK_HOME } else { "$env:ANDROID_HOME\ndk\28.2.13676358" }
$env:JAVA_HOME = if ($env:JAVA_HOME) { $env:JAVA_HOME } else { "C:\Program Files\Eclipse Adoptium\jdk-17.0.21.9-hotspot" }
$env:PATH = "$env:APPDATA\npm;$env:USERPROFILE\.cargo\bin;$env:JAVA_HOME\bin;$env:ANDROID_HOME\platform-tools;$env:PATH"
$env:GRADLE_OPTS = "-Dorg.gradle.project.requireReleaseSigning=true"

Push-Location $tauriDir
try {
    npx --yes @tauri-apps/cli@2 android build --apk --target aarch64 --ci
    if ($LASTEXITCODE -ne 0) {
        throw "tauri android build failed with exit code $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

$apk = Join-Path $tauriDir "gen\android\app\build\outputs\apk\universal\release\app-universal-release.apk"
if (-not (Test-Path $apk)) {
    throw "Expected APK not found at $apk"
}

$apkItem = Get-Item $apk
$sizeBytes = [int64]$apkItem.Length
$sizeMB = [math]::Round($sizeBytes / 1MB, 2)
$sidecarPath = [System.IO.Path]::ChangeExtension($apk, ".json")
$meta = [ordered]@{
    version_name = $finalName
    version_code = $finalCode
    abi          = "arm64-v8a"
    file_name    = $apkItem.Name
    size_bytes   = $sizeBytes
    apk_path     = $apk
    built_at     = (Get-Date).ToUniversalTime().ToString("o")
}
[System.IO.File]::WriteAllText($sidecarPath, ($meta | ConvertTo-Json -Depth 4), (New-Object System.Text.UTF8Encoding($false)))

$apksigner = Get-ChildItem (Join-Path $env:ANDROID_HOME "build-tools") -Filter "apksigner.bat" -Recurse |
    Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName

Write-Host ""
Write-Host "APK Ready:"
Write-Host "  Path:        $apk"
Write-Host "  Metadata:    $sidecarPath"
Write-Host "  Version:     $finalName (versionCode=$finalCode)"
Write-Host "  Size:        $sizeMB MB"
if ($apksigner) {
    & $apksigner verify --print-certs $apk
}

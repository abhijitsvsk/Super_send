param(
    [switch]$Uninstall
)

$ErrorActionPreference = "Stop"

$exePath = "$env:LOCALAPPDATA\Super Send\Super Send.exe"
$fileKey = "HKCU:\Software\Classes\*\shell\SuperSend"
$dirKey = "HKCU:\Software\Classes\Directory\shell\SuperSend"

if ($Uninstall) {
    Remove-Item -Path $fileKey -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -Path $dirKey -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "Removed 'Send to Super Send' context menu entries."
    exit 0
}

if (-not (Test-Path $exePath)) {
    throw "Super Send.exe not found at $exePath. Install Super Send first."
}

New-Item -Path "$fileKey\command" -Force | Out-Null
Set-ItemProperty -Path $fileKey -Name "(Default)" -Value "Send to Super Send"
Set-ItemProperty -Path $fileKey -Name "Icon" -Value "`"$exePath`",0"
Set-ItemProperty -Path "$fileKey\command" -Name "(Default)" -Value "`"$exePath`" `"%1`""

New-Item -Path "$dirKey\command" -Force | Out-Null
Set-ItemProperty -Path $dirKey -Name "(Default)" -Value "Send folder to Super Send"
Set-ItemProperty -Path $dirKey -Name "Icon" -Value "`"$exePath`",0"
Set-ItemProperty -Path "$dirKey\command" -Name "(Default)" -Value "`"$exePath`" `"%1`""

Write-Host "Added 'Send to Super Send' right-click menu entries for files and folders."

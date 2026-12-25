# Super Send - Opt-In Windows Firewall Rule Helper
# Run this script in an elevated PowerShell window ("Run as Administrator")
# if Windows Defender Firewall blocks peer discovery on your private home/office Wi-Fi.
# Super Send's NSIS installer is intentionally per-user (no UAC prompt needed).

param(
  [string]$ExePath = ""
)

$ErrorActionPreference = "Stop"

if (-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
  Write-Error "Please run this script as Administrator."
  exit 1
}

if ([string]::IsNullOrWhiteSpace($ExePath)) {
  $candidates = @(
    "$env:LOCALAPPDATA\Programs\Super Send\Super Send.exe",
    "$env:LOCALAPPDATA\Super Send\Super Send.exe",
    (Join-Path $PSScriptRoot "..\target\release\Super Send.exe")
  )
  foreach ($c in $candidates) {
    if (Test-Path $c) {
      $ExePath = (Resolve-Path $c).Path
      break
    }
  }
}

if ([string]::IsNullOrWhiteSpace($ExePath) -or -not (Test-Path $ExePath)) {
  Write-Error "Could not locate Super Send.exe. Pass -ExePath 'C:\path\to\Super Send.exe'."
  exit 1
}

$ruleBase = "Super Send (Local Wi-Fi UDP)"
Get-NetFirewallRule -DisplayName "$ruleBase*" -ErrorAction SilentlyContinue | Remove-NetFirewallRule

New-NetFirewallRule `
  -DisplayName "$ruleBase - Sync & Files (42424)" `
  -Direction Inbound `
  -Action Allow `
  -Protocol UDP `
  -LocalPort 42424 `
  -Profile Private `
  -Program $ExePath `
  -Description "Allows encrypted direct local Super Send transfers on Private Wi-Fi/hotspot networks." | Out-Null

New-NetFirewallRule `
  -DisplayName "$ruleBase - Discovery Beacon (42425)" `
  -Direction Inbound `
  -Action Allow `
  -Protocol UDP `
  -LocalPort 42425 `
  -Profile Private `
  -Program $ExePath `
  -Description "Allows Ed25519-signed local LAN discovery beacons for Super Send on Private networks." | Out-Null

Write-Host "Added Private-network inbound UDP rules (42424, 42425) for:" -ForegroundColor Green
Write-Host "  $ExePath"
Write-Host "Public networks remain blocked. No internet relays are used."

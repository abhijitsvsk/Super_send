$ErrorActionPreference = "Continue"

Write-Host "=== Super Send Local Windows Diagnostics ===" -ForegroundColor Cyan

# 1. Process count (single-instance check)
$procs = @(Get-Process -Name "Super Send", "local-inbox-app" -ErrorAction SilentlyContinue)
Write-Host ("Running Super Send process count: {0}" -f $procs.Count)
$procs | Select-Object Id, Path, StartTime | Format-Table -AutoSize

# 2. UDP listeners (42424 QUIC, 42425 signed LAN beacon)
Write-Host "`nUDP Listeners (42424, 42425):" -ForegroundColor Cyan
Get-NetUDPEndpoint -LocalPort 42424, 42425 -ErrorAction SilentlyContinue |
    Select-Object LocalAddress, LocalPort, OwningProcess | Format-Table -AutoSize

# 3. Active network profiles & IPv4 addresses
Write-Host "Network Profiles & IPv4:" -ForegroundColor Cyan
Get-NetConnectionProfile | Select-Object Name, InterfaceAlias, NetworkCategory | Format-Table -AutoSize
Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.IPAddress -notlike "127.*" -and $_.IPAddress -notlike "169.254.*" } |
    Select-Object InterfaceAlias, IPAddress, PrefixLength | Format-Table -AutoSize

# 4. Windows Firewall inbound rules for Super Send
Write-Host "Firewall Rules matching Super Send / local-inbox:" -ForegroundColor Cyan
Get-NetFirewallRule -Direction Inbound -ErrorAction SilentlyContinue |
    Where-Object { $_.DisplayName -match "local-inbox|super send" } |
    Select-Object DisplayName, Enabled, Action, Profile | Format-Table -AutoSize

# 5. Local SQLite peer trust table & queued counts
$db = Join-Path $env:LOCALAPPDATA "dev.localinbox.app\local-inbox.db"
if (Test-Path $db) {
    Write-Host "`nSQLite Peer State ($db):" -ForegroundColor Cyan
    & "C:\Users\jithu\anaconda3\python.exe" -c @"
import sqlite3, sys
con = sqlite3.connect(r'$db')
for r in con.execute('SELECT node_id, display_name, trusted, last_addrs_json, last_seen_at FROM peers'):
    print('  PEER:', r)
for r in con.execute('SELECT delivery_state, count(*) FROM messages GROUP BY delivery_state'):
    print('  MSGS:', r)
"@
} else {
    Write-Host "`nSQLite DB not found at $db" -ForegroundColor Yellow
}

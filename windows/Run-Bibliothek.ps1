<#
.SYNOPSIS
    Startet S.A.M. unter Windows (Testinstallation): lädt die Zugangsdaten, startet das Programm sam.exe im
    Vordergrund und öffnet den Browser, sobald es antwortet.

.DESCRIPTION
    Wird vom Installer nach <Installationsordner>\Run-Bibliothek.ps1 kopiert und über "Bibliothek-Starten.cmd" aufgerufen.
    Die Anwendung läuft in diesem Fenster; Strg+C oder Fenster schließen beendet sie.
    Läuft unter Windows PowerShell 5.1 und PowerShell 7 (PowerShell 7 wird nicht mehr benötigt).

.PARAMETER SelfTest
    Prüft Einstellungen und Datenbank und beendet sich danach (Exit-Code 0 = OK).

.PARAMETER NoBrowser
    Browser nicht automatisch öffnen.

.PARAMETER NewSetupAccount
    Temporäres Einrichtungskonto auf einer frischen Datenbank anlegen (sam.exe --new-setup-account); vom Installer bei jeder Installation benutzt.

.PARAMETER RenewSetupAccount
    Neues Einmalkennwort und neue Frist für ein noch offenes Einrichtungskonto.

.PARAMETER RescueMode
    Notfallzugang der Schulträger-Administration einschalten (sam.exe --rescue-mode); mit -RescueMinutes, -RescueAllowFrom, -RescueReason.

.PARAMETER RescueEnd
    Notfallzugang sofort beenden.

.PARAMETER RescueStatus
    Zeigt, ob der Notfallzugang eingeschaltet ist.
#>
[CmdletBinding()]
param(
    [switch]$SelfTest,
    [switch]$NoBrowser,
    [switch]$NewSetupAccount,
    [switch]$RenewSetupAccount,
    [switch]$RescueMode,
    [int]$RescueMinutes = 0,
    [string[]]$RescueAllowFrom = @(),
    [string]$RescueReason = '',
    [switch]$RescueEnd,
    [switch]$RescueStatus
)

$ErrorActionPreference = 'Stop'
$base = $PSScriptRoot
$appDir = Join-Path $base 'app'
$samExe = Join-Path (Join-Path $appDir 'bin') 'sam.exe'
$secretsPath = Join-Path (Join-Path $base 'config') 'secrets.env'
$logDir = Join-Path $base 'logs'
$logFile = Join-Path $logDir 'bibliothek.log'

try { [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false) } catch { }

foreach ($f in $samExe, $secretsPath) {
    if (-not (Test-Path -LiteralPath $f)) { Write-Host "Datei fehlt: $f - bitte den Installer erneut ausführen." -ForegroundColor Red; exit 2 }
}

# Zugangsdaten (Datenbankkennwort usw.) nur für diesen Prozess und seine Kindprozesse setzen
foreach ($line in Get-Content -LiteralPath $secretsPath -Encoding UTF8) {
    if ($line -match '^\s*([A-Za-z_][A-Za-z0-9_]*)=(.*)$') {
        [Environment]::SetEnvironmentVariable($Matches[1], $Matches[2].Trim().Trim('"'), 'Process')
    }
}
# Programmordner (www, db, VERSION) ausdrücklich angeben
[Environment]::SetEnvironmentVariable('SAM_ROOT', $appDir, 'Process')

New-Item -ItemType Directory -Force -Path $logDir | Out-Null
# einfache Rotation: ab 5 MB wird die alte Datei zu bibliothek.log.1
try {
    if ((Test-Path -LiteralPath $logFile) -and ((Get-Item -LiteralPath $logFile).Length -gt 5MB)) {
        Move-Item -LiteralPath $logFile -Destination ($logFile + '.1') -Force
    }
} catch { }
[Environment]::SetEnvironmentVariable('BIBLIOTHEK_LOGFILE', $logFile, 'Process')

if ($SelfTest) {
    & $samExe --self-test
    exit $LASTEXITCODE
}
if ($NewSetupAccount -or $RenewSetupAccount) {
    # Das Einmalkennwort geht nur auf die Standardausgabe (nicht in die Protokolldatei)
    if ($RenewSetupAccount) { & $samExe --renew-setup-account } else { & $samExe --new-setup-account }
    exit $LASTEXITCODE
}
if ($RescueMode -or $RescueEnd -or $RescueStatus) {
    # Notfallzugang: der Code geht nur auf die Standardausgabe (nicht in die Protokolldatei). Die Windows-Testinstallation hört nur auf 127.0.0.1,
    # darum genügt dort der Standard „privat“ (enthält Loopback).
    $rArgs = @()
    if ($RescueMode) { $rArgs += '--rescue-mode' } elseif ($RescueEnd) { $rArgs += '--rescue-end' } else { $rArgs += '--rescue-status' }
    if ($RescueMinutes -gt 0) { $rArgs += @('--rescue-minutes', [string]$RescueMinutes) }
    if ($RescueAllowFrom.Count -gt 0) { $rArgs += @('--rescue-allow-from', ($RescueAllowFrom -join ',')) }
    if ($RescueReason) { $rArgs += @('--rescue-reason', $RescueReason) }
    & $samExe @rArgs
    exit $LASTEXITCODE
}

# Adresse: Port aus secrets.env (BIBLIOTHEK_HTTP_PORT, vom Installer geschrieben); die Einstellungen selbst stehen in der Datenbank
$httpPort = [Environment]::GetEnvironmentVariable('BIBLIOTHEK_HTTP_PORT', 'Process')
if (-not ($httpPort -match '^\d+$')) { $httpPort = '8080' }
$url = 'http://127.0.0.1:' + $httpPort + '/'
$port = ([uri]$url).Port

function Test-PortOpen {
    param([int]$Port)
    $c = New-Object System.Net.Sockets.TcpClient
    try {
        $t = $c.ConnectAsync('127.0.0.1', $Port)
        return ($t.Wait(500) -and $c.Connected)
    } catch { return $false } finally { $c.Close() }
}

if (Test-PortOpen $port) {
    Write-Host "Auf Port $port antwortet bereits etwas - S.A.M. läuft vermutlich schon: $url" -ForegroundColor Yellow
    if (-not $NoBrowser) { Start-Process $url }
    exit 0
}

Write-Host "S.A.M. wird gestartet ($url) ..." -ForegroundColor Cyan
Write-Host "Protokoll: $logFile"
Write-Host 'Dieses Fenster offen lassen, solange die Anwendung laufen soll. Beenden: Strg+C oder Fenster schließen.'
Write-Host ''

$proc = Start-Process -FilePath $samExe -WorkingDirectory $appDir -NoNewWindow -PassThru
$opened = $false
$deadline = [DateTime]::UtcNow.AddSeconds(60)
while (-not $proc.HasExited) {
    if (-not $opened -and [DateTime]::UtcNow -lt $deadline -and (Test-PortOpen $port)) {
        $opened = $true
        Write-Host "Die Anwendung antwortet: $url" -ForegroundColor Green
        if (-not $NoBrowser) { Start-Process $url }
    }
    Start-Sleep -Milliseconds 700
}
$proc.WaitForExit()
exit $proc.ExitCode

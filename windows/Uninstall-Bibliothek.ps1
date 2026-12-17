<#
.SYNOPSIS
    Entfernt die Windows-Testinstallation von S.A.M. (Bibliothek).

.DESCRIPTION
    Beendet die Anwendung (sam.exe), entfernt Verknüpfungen, URL-Reservierungen älterer Installationen (PowerShell-Version)
    und den Installationsordner.
    Auf Wunsch werden außerdem die Datenbank "bibliothek" samt Datenbankbenutzer gelöscht und - nur, wenn der
    Installer ihn selbst eingerichtet hat - der PostgreSQL-Server deinstalliert.
    Läuft unter Windows PowerShell 5.1 und PowerShell 7; fragt bei Bedarf selbst nach Administratorrechten.

.PARAMETER Yes
    Keine Rückfragen: Anwendung und Datenbank werden entfernt, PostgreSQL bleibt (außer mit -RemovePostgres).
.PARAMETER RemovePostgres
    Auch den vom Installer eingerichteten PostgreSQL-Server deinstallieren.
.PARAMETER KeepDatabase
    Datenbank und Datenbankbenutzer nicht löschen.
#>
[CmdletBinding()]
param(
    [switch]$Yes,
    [switch]$RemovePostgres,
    [switch]$KeepDatabase,
    [switch]$Relaunched
)

$ErrorActionPreference = 'Stop'
$base = $PSScriptRoot
try { Set-Location -LiteralPath $env:SystemRoot } catch { }   # nicht im Installationsordner stehen bleiben (sonst lässt er sich nicht löschen)

function Test-IsAdmin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    return (New-Object Security.Principal.WindowsPrincipal($id)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not (Test-IsAdmin)) {
    $parts = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ('"' + $PSCommandPath + '"'))
    if ($Yes) { $parts += '-Yes' }
    if ($RemovePostgres) { $parts += '-RemovePostgres' }
    if ($KeepDatabase) { $parts += '-KeepDatabase' }
    $parts += '-Relaunched'
    try {
        $p = Start-Process -FilePath 'powershell.exe' -ArgumentList ($parts -join ' ') -Verb RunAs -Wait -PassThru
        exit $p.ExitCode
    } catch {
        Write-Host 'Die Abfrage der Benutzerkontensteuerung wurde abgebrochen.' -ForegroundColor Red
        exit 1
    }
}

function Confirm-Yes {
    param([string]$Question, [bool]$Default = $false)
    if ($Yes) { return $Default }
    $suffix = if ($Default) { ' [J/n] ' } else { ' [j/N] ' }
    $a = (Read-Host ($Question + $suffix)).Trim().ToLowerInvariant()
    if (-not $a) { return $Default }
    return ($a -eq 'j' -or $a -eq 'y' -or $a -eq 'ja' -or $a -eq 'yes')
}

function Invoke-Native {
    param([string]$Exe, [string[]]$Arguments)
    $old = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $out = & $Exe @Arguments 2>&1 | ForEach-Object { [string]$_ }
        $code = $LASTEXITCODE
    } finally { $ErrorActionPreference = $old }
    return @{ Code = $code; Output = (@($out) -join [Environment]::NewLine) }
}

function Read-SecretValue {
    param([string]$Path, [string]$Key)
    if (-not (Test-Path -LiteralPath $Path)) { return '' }
    foreach ($l in Get-Content -LiteralPath $Path -Encoding UTF8) {
        if ($l -match ('^\s*' + [regex]::Escape($Key) + '=(.*)$')) { return $Matches[1].Trim().Trim('"') }
    }
    return ''
}

$exitCode = 0
try {
    Write-Host ''
    Write-Host '=== S.A.M. (Bibliothek) deinstallieren ===' -ForegroundColor Cyan
    $statePath = Join-Path $base 'install-state.json'
    $state = $null
    if (Test-Path -LiteralPath $statePath) { $state = Get-Content -LiteralPath $statePath -Raw -Encoding UTF8 | ConvertFrom-Json }
    Write-Host ('Installationsordner: ' + $base)
    if (-not (Confirm-Yes 'Die Anwendung samt Konfiguration und Protokollen jetzt entfernen?' $true)) { Write-Host 'Abgebrochen.'; exit 0 }

    # 1. Anwendung beenden (sam.exe; auch Prozesse der früheren PowerShell-Version)
    $samExe = Join-Path (Join-Path (Join-Path $base 'app') 'bin') 'sam.exe'
    $legacyScript = Join-Path (Join-Path $base 'app') 'Start-Bibliothek.ps1'
    foreach ($p in Get-CimInstance -ClassName Win32_Process -ErrorAction SilentlyContinue) {
        if ($p.ProcessId -eq $PID) { continue }
        $path = [string]$p.ExecutablePath
        $cl = [string]$p.CommandLine
        if (($path -and ($path -ieq $samExe)) -or ($cl -and $cl.IndexOf($legacyScript, [StringComparison]::OrdinalIgnoreCase) -ge 0)) {
            try { Stop-Process -Id $p.ProcessId -Force -ErrorAction Stop } catch { }
        }
    }

    # 2. Datenbank (und Benutzer) löschen
    if ($state -and $state.pg -and -not $KeepDatabase) {
        $dropDb = Confirm-Yes 'Die Datenbank "bibliothek" mit allen Medien, Ausleihen und Reservierungen LÖSCHEN?' $true
        if ($dropDb) {
            $pgBin = [string]$state.pg.bin
            $psql = Join-Path $pgBin 'psql.exe'
            $super = $env:BIBLIOTHEK_PG_SUPERPASSWORD
            if (-not $super) { $super = Read-SecretValue (Join-Path (Join-Path $base 'config') 'pg-admin.secret') 'PG_SUPERPASSWORD' }
            if (-not $super -and -not $Yes) {
                $sec = Read-Host ("Kennwort des PostgreSQL-Benutzers '" + $state.pg.superUser + "'") -AsSecureString
                $bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec)
                try { $super = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr) } finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr) }
            }
            if (-not (Test-Path -LiteralPath $psql) -or -not $super) {
                Write-Host 'Datenbank wurde NICHT gelöscht (psql.exe oder Kennwort nicht verfügbar).' -ForegroundColor Yellow
            } else {
                $env:PGPASSWORD = $super
                $env:PGCLIENTENCODING = 'UTF8'
                $common = @('-X', '-q', '-h', [string]$state.pg.host, '-p', [string]$state.pg.port, '-U', [string]$state.pg.superUser, '-d', 'postgres', '-v', 'ON_ERROR_STOP=1')
                $r1 = Invoke-Native $psql ($common + @('-c', 'DROP DATABASE IF EXISTS bibliothek WITH (FORCE);'))
                $r2 = Invoke-Native $psql ($common + @('-c', 'DROP ROLE IF EXISTS bibliothek;'))
                Remove-Item Env:\PGPASSWORD -ErrorAction SilentlyContinue
                if ($r1.Code -eq 0 -and $r2.Code -eq 0) { Write-Host 'Datenbank und Datenbankbenutzer gelöscht.' }
                else { Write-Host ('Löschen der Datenbank fehlgeschlagen: ' + $r1.Output + ' ' + $r2.Output) -ForegroundColor Yellow }
            }
        }
    }

    # 3. PostgreSQL deinstallieren (nur wenn vom Installer eingerichtet)
    if ($state -and $state.pg -and $state.pg.installedByInstaller) {
        $doPg = $RemovePostgres.IsPresent
        if (-not $doPg -and -not $Yes) { $doPg = Confirm-Yes 'Auch den vom Installer eingerichteten PostgreSQL-Server deinstallieren?' $false }
        if ($doPg) {
            $un = Join-Path ([string]$state.pg.base) 'uninstall-postgresql.exe'
            if (Test-Path -LiteralPath $un) {
                Write-Host 'Deinstalliere PostgreSQL ...'
                $p = Start-Process -FilePath $un -ArgumentList '--mode unattended' -Wait -PassThru
                Write-Host ('PostgreSQL-Deinstallation beendet (Exit-Code ' + $p.ExitCode + '). Der Datenordner wird dabei meist NICHT gelöscht (C:\Program Files\PostgreSQL\16\data).')
            } else {
                Write-Host ('uninstall-postgresql.exe nicht gefunden: ' + $un + ' - bitte über "Apps & Features" entfernen.') -ForegroundColor Yellow
            }
        }
    }

    # 4. URL-Reservierungen (nur Installationen der PowerShell-Version hatten welche) und Verknüpfungen
    if ($state -and $state.urls -and @($state.urls).Count -gt 0) {
        foreach ($u in @($state.urls)) { [void](Invoke-Native 'netsh.exe' @('http', 'delete', 'urlacl', ('url=' + [string]$u))) }
        Write-Host 'URL-Reservierungen entfernt.'
    }
    try {
        $desk = [Environment]::GetFolderPath('CommonDesktopDirectory')
        $menu = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Bibliothek'
        Remove-Item -LiteralPath (Join-Path $desk 'Bibliothek starten.lnk') -Force -ErrorAction SilentlyContinue
        if (Test-Path -LiteralPath $menu) { Remove-Item -LiteralPath $menu -Recurse -Force -ErrorAction SilentlyContinue }
        Write-Host 'Verknüpfungen entfernt.'
    } catch { }

    # 5. Installationsordner löschen (verzögert, weil dieses Skript selbst darin liegt)
    Write-Host 'Entferne den Installationsordner ...'
    $cmdLine = '/c ping 127.0.0.1 -n 4 >nul & rmdir /s /q "' + $base + '"'
    Start-Process -FilePath 'cmd.exe' -ArgumentList $cmdLine -WindowStyle Hidden
    Write-Host 'Fertig. (Der Ordner verschwindet in wenigen Sekunden.)' -ForegroundColor Green
} catch {
    Write-Host ('FEHLER: ' + $_.Exception.Message) -ForegroundColor Red
    $exitCode = 1
}
if ($Relaunched) { Write-Host ''; [void](Read-Host 'Zum Schließen Enter drücken') }
exit $exitCode

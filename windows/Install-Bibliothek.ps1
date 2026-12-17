<#
.SYNOPSIS
    Installiert S.A.M. (Bibliothek) als lokale TESTUMGEBUNG unter Windows (Windows 10/11, Windows Server 2019+).

.DESCRIPTION
    Richtet ein: das Programm sam.exe, PostgreSQL 16, Datenbank und Schema, Anfangseinstellungen (Server nur über localhost,
    Test-Mails als Dateien), Start-/Beenden-Skripte und Verknüpfungen. PowerShell 7, Npgsql-DLLs und eine URL-Reservierung
    braucht die Rust-Version nicht mehr; eine Installation der PowerShell-Version wird beim erneuten Ausführen umgestellt.
    Bei einer Neuinstallation entsteht das temporäre
    Einrichtungskonto „einrichtung“ (Einmalkennwort am Ende); damit legt man unter Schulträger → Benutzerkonten lokale Konten an
    (ab 18.0; den früheren Testmodus mit Testbenutzern gibt es nicht mehr).
    Es gibt bewusst keinen Dienst und keinen nginx: Die Anwendung läuft beim Testen in einem Konsolenfenster.

    Das Skript ist wiederholbar (Aktualisierung): Konfiguration, Kennwörter, Datenbank und Daten bleiben erhalten.
    Es läuft unter Windows PowerShell 5.1 (Standard) und startet sich bei Bedarf selbst mit Administratorrechten neu.

    Start: Doppelklick auf Install-Windows.cmd im Projektordner. Das Programm kommt aus bin\sam.exe (fertiges Paket),
    sonst aus target\release\sam.exe; im Quellcode-Ordner wird es mit cargo gebaut, falls Rust installiert ist.

.PARAMETER InstallDir
    Zielordner (Standard C:\Bibliothek).
.PARAMETER HttpPort
    Port der Weboberfläche auf 127.0.0.1 (Standard 8080).
.PARAMETER PgPort
    Port für einen NEU installierten PostgreSQL-Server (Standard: 5432, falls belegt der nächste freie).
.PARAMETER PgInstaller
    Pfad zu einer bereits heruntergeladenen postgresql-16.x-x-windows-x64.exe (Offline-Installation).
.PARAMETER UseExistingPostgres
    Keinen PostgreSQL installieren, sondern einen vorhandenen Server verwenden (Kennwort des Superusers wird abgefragt oder
    aus der Umgebungsvariablen BIBLIOTHEK_PG_SUPERPASSWORD gelesen). Ohne diesen Schalter wird ein per Installer
    eingerichteter PostgreSQL (>= 14) automatisch erkannt und verwendet.
.PARAMETER PgBinDir
    Ordner mit psql.exe (nur nötig, wenn er nicht automatisch gefunden wird).
.PARAMETER PgHost
    Host eines vorhandenen Servers (Standard 127.0.0.1).
.PARAMETER PgSuperUser
    Superuser des vorhandenen Servers (Standard postgres).
.PARAMETER SamExe
    Pfad zu sam.exe (Standard: bin\sam.exe im Projektordner, sonst target\release\sam.exe).
.PARAMETER BinSource
    Veraltet und ohne Wirkung (früher: Ordner mit den Npgsql-DLLs).
.PARAMETER NoShortcuts
    Keine Verknüpfungen anlegen.
.PARAMETER NoLaunch
    Die Anwendung am Ende nicht starten.
.PARAMETER SetupAccount
    Veraltet und ohne Wirkung (ab 18.0). Bei einer NEUinstallation (leere Datenbank) legt der Installer das temporäre Einrichtungskonto
    „einrichtung“ jetzt immer an und zeigt sein Einmalkennwort am Ende einmal an (nicht im Ablaufprotokoll, nicht in einer Datei).
    Bei Updates entsteht nie eines.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = 'C:\Bibliothek',
    [int]$HttpPort = 8080,
    [int]$PgPort = 0,
    [string]$PgInstaller = '',
    [switch]$UseExistingPostgres,
    [string]$PgBinDir = '',
    [string]$PgHost = '127.0.0.1',
    [string]$PgSuperUser = 'postgres',
    [string]$SamExe = '',
    [string]$BinSource = '',
    [switch]$NoShortcuts,
    [switch]$NoLaunch,
    [switch]$SetupAccount,
    [string]$ForUserSid = '',
    [switch]$Relaunched
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$script:BoundParams = $PSBoundParameters
# Relativen Pfad vor dem Neustart mit Administratorrechten auflösen (der neue Prozess beginnt in einem anderen Ordner)
if ($SamExe) { $SamExe = [System.IO.Path]::GetFullPath($SamExe); $script:BoundParams['SamExe'] = $SamExe }

# Festgelegte Versionen / Quellen
$PgInstallerVersion = '16.8-1'
$PgInstallerUrl = 'https://get.enterprisedb.com/postgresql/postgresql-16.8-1-windows-x64.exe'
$PgInstallerSha256 = '821B114D87D00A4781BE224F9EDB30E3D2B54F7526A3E2DE0598F77BEC741530'

try { [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 } catch { }

# ---------------------------------------------------------------------------------------------------------------------
# Ausgabe
# ---------------------------------------------------------------------------------------------------------------------
function Write-Step { param([string]$Text) Write-Host ''; Write-Host ('==> ' + $Text) -ForegroundColor Cyan }
function Write-Info { param([string]$Text) Write-Host ('    ' + $Text) }
function Write-Warn { param([string]$Text) Write-Host ('    WARNUNG: ' + $Text) -ForegroundColor Yellow }
function Stop-Install { param([string]$Text) throw $Text }

function Test-WindowsHost {
    return (([Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT) -and [Environment]::Is64BitOperatingSystem)
}

function Test-IsAdmin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    return (New-Object Security.Principal.WindowsPrincipal($id)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

# Startet das Skript mit Administratorrechten neu (UAC-Abfrage) und gibt dessen Exit-Code zurück.
function Restart-Elevated {
    $parts = New-Object System.Collections.Generic.List[string]
    foreach ($a in '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File') { $parts.Add($a) }
    $parts.Add('"' + $PSCommandPath + '"')
    foreach ($k in $script:BoundParams.Keys) {
        if ($k -in 'ForUserSid', 'Relaunched') { continue }
        $v = $script:BoundParams[$k]
        if ($v -is [System.Management.Automation.SwitchParameter]) {
            if ($v.IsPresent) { $parts.Add('-' + $k) }
        } else {
            $parts.Add('-' + $k)
            $parts.Add('"' + ([string]$v).TrimEnd('\') + '"')
        }
    }
    $parts.Add('-ForUserSid'); $parts.Add([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)
    $parts.Add('-Relaunched')
    Write-Host 'Es werden Administratorrechte benötigt (PostgreSQL-Dienst, Programmordner). Bitte die Windows-Abfrage bestätigen ...'
    try {
        $p = Start-Process -FilePath 'powershell.exe' -ArgumentList ($parts.ToArray() -join ' ') -Verb RunAs -Wait -PassThru
        return $p.ExitCode
    } catch {
        Write-Host 'Die Abfrage der Benutzerkontensteuerung wurde abgebrochen oder ist fehlgeschlagen.' -ForegroundColor Red
        return 1
    }
}

# ---------------------------------------------------------------------------------------------------------------------
# Hilfsfunktionen
# ---------------------------------------------------------------------------------------------------------------------
# Zufallskennwort aus Buchstaben und Ziffern (enthält garantiert Groß-, Kleinbuchstaben und Ziffern: erfüllt Kennwortrichtlinien)
function New-RandomPassword {
    param([int]$Length = 24)
    $chars = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789'.ToCharArray()
    $rng = New-Object System.Security.Cryptography.RNGCryptoServiceProvider
    try {
        while ($true) {
            $bytes = New-Object byte[] $Length
            $rng.GetBytes($bytes)
            $sb = New-Object System.Text.StringBuilder
            foreach ($b in $bytes) { [void]$sb.Append($chars[$b % $chars.Length]) }
            $s = $sb.ToString()
            if ($s -cmatch '[A-Z]' -and $s -cmatch '[a-z]' -and $s -match '[0-9]') { return $s }
        }
    } finally { $rng.Dispose() }
}

# Ruft ein Programm auf, ohne dass Windows PowerShell 5.1 Ausgaben auf stderr als Fehler wertet. Liefert @{ Code; Output }.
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

function Write-TextFile {
    param([string]$Path, [string]$Text, [bool]$Bom = $false)
    $enc = New-Object System.Text.UTF8Encoding($Bom)
    [System.IO.File]::WriteAllText($Path, $Text, $enc)
}

# Batch-Dateien: reines ASCII, Windows-Zeilenenden
function Write-BatchFile {
    param([string]$Path, [string]$Text)
    $t = ($Text -replace "`r?`n", "`r`n")
    [System.IO.File]::WriteAllText($Path, $t, [System.Text.Encoding]::ASCII)
}

function Save-Download {
    param([string]$Url, [string]$OutFile)
    $wc = New-Object System.Net.WebClient
    try {
        $wc.Headers.Add('User-Agent', 'Bibliothek-Installer')
        $px = [System.Net.WebRequest]::GetSystemWebProxy()
        $px.Credentials = [System.Net.CredentialCache]::DefaultNetworkCredentials
        $wc.Proxy = $px
        $wc.DownloadFile($Url, $OutFile)
    } finally { $wc.Dispose() }
}

function Get-ListeningPorts {
    $set = New-Object 'System.Collections.Generic.HashSet[int]'
    foreach ($e in [System.Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners()) { [void]$set.Add([int]$e.Port) }
    return , $set   # Komma: die Menge nicht in Einzelwerte zerlegen
}

function Set-RestrictedAcl {
    param([string]$Path, [string]$UserSid)
    # Nur SYSTEM, Administratoren und der Installationsbenutzer (SIDs statt Namen: unabhängig von der Windows-Sprache)
    $a = New-Object System.Collections.Generic.List[string]
    $a.Add($Path); $a.Add('/inheritance:r')
    foreach ($g in '*S-1-5-18:(OI)(CI)F', '*S-1-5-32-544:(OI)(CI)F') { $a.Add('/grant:r'); $a.Add($g) }
    if ($UserSid) { $a.Add('/grant:r'); $a.Add('*' + $UserSid + ':(OI)(CI)M') }
    $r = Invoke-Native 'icacls.exe' $a.ToArray()
    if ($r.Code -ne 0) { Write-Warn ("Zugriffsrechte für $Path konnten nicht gesetzt werden: " + $r.Output) }
}

# Die PowerShell-Version brauchte für HttpListener eine URL-Reservierung (netsh http add urlacl); sam.exe nicht mehr.
function Remove-UrlReservation {
    param([string]$Url)
    [void](Invoke-Native 'netsh.exe' @('http', 'delete', 'urlacl', ('url=' + $Url)))
}

# ---------------------------------------------------------------------------------------------------------------------
# Programm sam.exe
# ---------------------------------------------------------------------------------------------------------------------
function Get-SamInfo {
    param([string]$Path)
    if (-not $Path -or -not (Test-Path -LiteralPath $Path)) { return $null }
    $r = Invoke-Native $Path @('--version')
    if ($r.Code -ne 0) { return $null }
    $m = [regex]::Match($r.Output, 'sam\s+(\S+)')
    if (-not $m.Success) { return $null }
    return @{ Path = (Resolve-Path -LiteralPath $Path).Path; Version = $m.Groups[1].Value }
}

# Sucht sam.exe (Parameter, fertiges Paket, vorhandener Build) und baut es im Quellcode-Ordner bei Bedarf mit cargo
function Find-SamExe {
    param([string]$SrcDir)
    $cands = New-Object System.Collections.Generic.List[string]
    if ($SamExe) { $cands.Add($SamExe) } else {
        foreach ($rel in 'bin\sam.exe', 'target\release\sam.exe', 'target\x86_64-pc-windows-msvc\release\sam.exe', 'target\x86_64-pc-windows-gnu\release\sam.exe') {
            $cands.Add((Join-Path $SrcDir $rel))
        }
    }
    foreach ($c in $cands) {
        if (Test-Path -LiteralPath $c) {
            $i = Get-SamInfo $c
            if ($i) { return $i }
            Write-Warn ($c + ' lässt sich nicht starten (erwartet wird ein 64-Bit-Windows-Programm).')
        }
    }
    if ($SamExe) { Stop-Install ('sam.exe nicht gefunden oder nicht startbar: ' + $SamExe) }
    if (Test-Path -LiteralPath (Join-Path $SrcDir 'Cargo.toml')) {
        $cargo = ''
        $cmd = Get-Command 'cargo.exe' -ErrorAction SilentlyContinue
        if ($cmd) { $cargo = [string]$cmd.Source }
        elseif ($env:USERPROFILE -and (Test-Path -LiteralPath (Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'))) { $cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe' }
        if ($cargo) {
            Write-Info ('Baue sam.exe aus dem Quellcode mit ' + $cargo + ' (das dauert einige Minuten) ...')
            $old = Get-Location
            try {
                Set-Location -LiteralPath $SrcDir
                $r = Invoke-Native $cargo @('build', '--release', '--locked')
            } finally { Set-Location $old }
            if ($r.Code -ne 0) { Stop-Install ('Der Build ist fehlgeschlagen (Exit-Code ' + $r.Code + '): ' + $r.Output) }
            $i = Get-SamInfo (Join-Path $SrcDir 'target\release\sam.exe')
            if ($i) { return $i }
        }
    }
    Stop-Install 'sam.exe nicht gefunden. Bitte das fertige Windows-Paket (mit bin\sam.exe) verwenden, mit -SamExe den Pfad angeben oder Rust installieren (https://rustup.rs) und den Installer im Quellcode-Ordner erneut starten.'
}

# ---------------------------------------------------------------------------------------------------------------------
# PostgreSQL
# ---------------------------------------------------------------------------------------------------------------------
function Get-PgConfPort {
    param([string]$DataDir)
    $conf = Join-Path $DataDir 'postgresql.conf'
    try {
        if (Test-Path -LiteralPath $conf) {
            foreach ($l in Get-Content -LiteralPath $conf -ErrorAction Stop) {
                if ($l -match '^\s*port\s*=\s*(\d+)') { return [int]$Matches[1] }
            }
        }
    } catch { }
    return 5432
}

function Find-ExistingPostgres {
    $found = @()
    $key = 'HKLM:\SOFTWARE\PostgreSQL\Installations'
    if (Test-Path $key) {
        foreach ($k in Get-ChildItem $key) {
            $p = Get-ItemProperty $k.PSPath
            $base = [string]$p.'Base Directory'
            if (-not $base) { continue }
            $bin = Join-Path $base 'bin'
            if (-not (Test-Path -LiteralPath (Join-Path $bin 'psql.exe'))) { continue }
            $major = 0
            if (([string]$p.'Version') -match '^(\d+)') { $major = [int]$Matches[1] }
            elseif ($k.PSChildName -match '(\d+)$') { $major = [int]$Matches[1] }
            $data = [string]$p.'Data Directory'
            $found += New-Object psobject -Property @{ Base = $base; Bin = $bin; Data = $data; Service = [string]$p.'Service ID'; Major = $major; Port = (Get-PgConfPort $data) }
        }
    }
    return @($found | Sort-Object -Property Major -Descending)
}

function Wait-PgReady {
    param([string]$Bin, [string]$HostName, [int]$Port, [int]$Seconds = 90)
    $isready = Join-Path $Bin 'pg_isready.exe'
    $end = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $end) {
        $r = Invoke-Native $isready @('-h', $HostName, '-p', [string]$Port, '-q')
        if ($r.Code -eq 0) { return $true }
        Start-Sleep -Seconds 2
    }
    return $false
}

# psql mit Anmeldedaten in Umgebungsvariablen (nicht auf der Kommandozeile). SQL wird als UTF-8-Datei übergeben.
function Invoke-Psql {
    param([hashtable]$Conn, [string]$User, [string]$Password, [string]$Database, [string]$Sql, [hashtable]$Vars = @{}, [switch]$Tuples)
    $tmp = Join-Path $env:TEMP ('bib-' + [guid]::NewGuid().ToString('N') + '.sql')
    Write-TextFile $tmp ($Sql -replace "`r`n", "`n")
    $env:PGPASSWORD = $Password
    $env:PGCLIENTENCODING = 'UTF8'
    $env:PGCONNECT_TIMEOUT = '15'
    try {
        $a = New-Object System.Collections.Generic.List[string]
        foreach ($x in '-X', '-q', '-h', $Conn.Host, '-p', [string]$Conn.Port, '-U', $User, '-d', $Database, '-v', 'ON_ERROR_STOP=1') { $a.Add($x) }
        if ($Tuples) { $a.Add('-tA') }
        foreach ($k in $Vars.Keys) { $a.Add('-v'); $a.Add($k + '=' + $Vars[$k]) }
        $a.Add('-f'); $a.Add($tmp)
        return (Invoke-Native (Join-Path $Conn.Bin 'psql.exe') $a.ToArray())
    } finally {
        Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
        Remove-Item Env:\PGPASSWORD -ErrorAction SilentlyContinue
    }
}

function Install-PostgresFresh {
    param([int]$WantedPort)
    $listening = Get-ListeningPorts
    $port = $WantedPort
    if ($port -le 0) {
        $port = 5432
        while ($listening.Contains($port) -and $port -lt 5460) { $port++ }
    }
    if ($listening.Contains($port)) { Stop-Install ("Port $port ist belegt. Bitte mit -PgPort einen freien Port angeben.") }

    $exe = $PgInstaller
    $cleanup = $false
    if (-not $exe) {
        $exe = Join-Path $env:TEMP ('postgresql-' + $PgInstallerVersion + '-windows-x64.exe')
        $cleanup = $true
        $haveGood = $false
        if (Test-Path -LiteralPath $exe) {
            if ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -eq $PgInstallerSha256) { $haveGood = $true }
        }
        if (-not $haveGood) {
            Write-Info 'Lade den PostgreSQL-16-Installer von EnterpriseDB herunter (ca. 330 MB, das dauert einige Minuten) ...'
            try {
                Save-Download $PgInstallerUrl $exe
            } catch {
                Write-Warn ('Download fehlgeschlagen: ' + $_.Exception.Message)
                $exe = $null
            }
            if ($exe) {
                $h = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
                if ($h -ne $PgInstallerSha256) {
                    Remove-Item -LiteralPath $exe -Force -ErrorAction SilentlyContinue
                    Stop-Install ("Die Prüfsumme des heruntergeladenen PostgreSQL-Installers stimmt nicht (erwartet $PgInstallerSha256, erhalten $h). Bitte erneut versuchen oder den Installer manuell laden und mit -PgInstaller angeben.")
                }
            }
        }
    } else {
        if (-not (Test-Path -LiteralPath $exe)) { Stop-Install "PgInstaller nicht gefunden: $exe" }
        $exe = (Resolve-Path -LiteralPath $exe).Path
    }

    if (-not $exe) {
        # Rückfall: winget (lädt die jeweils aktuelle 16er-Version)
        $winget = Get-Command 'winget.exe' -ErrorAction SilentlyContinue
        if (-not $winget) {
            Stop-Install 'PostgreSQL konnte nicht heruntergeladen werden und winget ist nicht vorhanden. Bitte postgresql-16.x-x-windows-x64.exe von https://www.enterprisedb.com/downloads/postgres-postgresql-downloads laden und mit -PgInstaller "Pfad" angeben.'
        }
        $super = New-RandomPassword 24
        Write-Info 'Installation über winget (PostgreSQL.PostgreSQL.16) ...'
        $override = '--mode unattended --unattendedmodeui none --superpassword ' + $super + ' --serverport ' + $port + ' --disable-components pgAdmin,stackbuilder --create_shortcuts 0'
        $r = Invoke-Native $winget.Source @('install', '--id', 'PostgreSQL.PostgreSQL.16', '--exact', '--silent', '--accept-package-agreements', '--accept-source-agreements', '--override', $override)
        if ($r.Code -ne 0) { Stop-Install ('winget-Installation von PostgreSQL fehlgeschlagen (Exit-Code ' + $r.Code + '): ' + $r.Output) }
    } else {
        $super = New-RandomPassword 24
        Write-Info ('Installiere PostgreSQL 16 (still, Dienst "postgresql-x64-16", Port ' + $port + ') - das dauert einige Minuten ...')
        $argText = '--mode unattended --unattendedmodeui none --superpassword ' + $super + ' --serverport ' + $port + ' --disable-components pgAdmin,stackbuilder --create_shortcuts 0'
        $p = Start-Process -FilePath $exe -ArgumentList $argText -Wait -PassThru
        if ($p.ExitCode -ne 0) {
            $log = Join-Path $env:TEMP 'install-postgresql.log'
            $tail = ''
            if (Test-Path -LiteralPath $log) { $tail = (Get-Content -LiteralPath $log -Tail 15 -ErrorAction SilentlyContinue) -join [Environment]::NewLine }
            Stop-Install ('Die PostgreSQL-Installation ist fehlgeschlagen (Exit-Code ' + $p.ExitCode + '). Protokoll: ' + $log + [Environment]::NewLine + $tail + [Environment]::NewLine + 'Tipp: Auf Rechnern mit Gruppenrichtlinien, die lokale Benutzer verbieten, einen vorhandenen Server mit -UseExistingPostgres verwenden.')
        }
        if ($cleanup) { Remove-Item -LiteralPath $exe -Force -ErrorAction SilentlyContinue }
    }

    $inst = @(Find-ExistingPostgres | Where-Object { $_.Major -eq 16 })
    if ($inst.Count -gt 0) {
        $base = $inst[0].Base; $bin = $inst[0].Bin; $svc = $inst[0].Service
    } else {
        # Rückfall: Standardordner des Installers
        $base = Join-Path (Join-Path $env:ProgramFiles 'PostgreSQL') '16'
        $bin = Join-Path $base 'bin'
        $svc = ''
        if (-not (Test-Path -LiteralPath (Join-Path $bin 'psql.exe'))) { Stop-Install 'PostgreSQL wurde installiert, ist aber weder in der Registrierung noch im Standardordner (C:\Program Files\PostgreSQL\16) zu finden.' }
    }
    if (-not $svc) { $svc = 'postgresql-x64-16' }
    return @{ Base = $base; Bin = $bin; Service = $svc; Port = $port; SuperUser = 'postgres'; SuperPassword = $super; InstalledByUs = $true }
}

# ---------------------------------------------------------------------------------------------------------------------
# Anwendung
# ---------------------------------------------------------------------------------------------------------------------
function Stop-RunningApp {
    param([string]$Dir)
    $samExe = Join-Path (Join-Path (Join-Path $Dir 'app') 'bin') 'sam.exe'
    $legacyScript = Join-Path (Join-Path $Dir 'app') 'Start-Bibliothek.ps1'   # PowerShell-Version bis 19.2
    foreach ($p in Get-CimInstance -ClassName Win32_Process -ErrorAction SilentlyContinue) {
        if ($p.ProcessId -eq $PID) { continue }
        $path = [string]$p.ExecutablePath
        $cl = [string]$p.CommandLine
        if (($path -and ($path -ieq $samExe)) -or ($cl -and $cl.IndexOf($legacyScript, [StringComparison]::OrdinalIgnoreCase) -ge 0)) {
            try { Stop-Process -Id $p.ProcessId -Force -ErrorAction Stop; Write-Info ("Laufende Anwendung beendet (Prozess " + $p.ProcessId + ").") } catch { }
        }
    }
}

function Copy-AppFiles {
    param([string]$Src, [string]$Dst, [string]$SamPath)
    $app = Join-Path $Dst 'app'
    $binDir = Join-Path $app 'bin'
    New-Item -ItemType Directory -Force -Path $binDir | Out-Null
    foreach ($d in 'www', 'db', 'config') {
        $t = Join-Path $app $d
        if (Test-Path -LiteralPath $t) { Remove-Item -LiteralPath $t -Recurse -Force }
        Copy-Item -LiteralPath (Join-Path $Src $d) -Destination $t -Recurse -Force
    }
    # Dateien der PowerShell-Version (bis 19.2), die sam.exe ersetzt
    $legacy = 0
    foreach ($n in 'lib', 'Start-Bibliothek.ps1', 'Restore-Bibliothek.ps1') {
        $t = Join-Path $app $n
        if (Test-Path -LiteralPath $t) { Remove-Item -LiteralPath $t -Recurse -Force; $legacy++ }
    }
    foreach ($f in @(Get-ChildItem -LiteralPath $binDir -Filter '*.dll' -ErrorAction SilentlyContinue)) { Remove-Item -LiteralPath $f.FullName -Force; $legacy++ }
    if ($legacy -gt 0) { Write-Info 'Dateien der PowerShell-Version entfernt (lib, Start-/Restore-Bibliothek.ps1, bin\*.dll).' }
    $target = Join-Path $binDir 'sam.exe'
    if (-not ($SamPath -ieq $target)) { Copy-Item -LiteralPath $SamPath -Destination $target -Force }
    # COMMIT (Stand des Pakets, für den Vergleich unter Schulträger → Updates) nie vom vorherigen Stand stehen lassen
    $oldCommit = Join-Path $app 'COMMIT'
    if (Test-Path -LiteralPath $oldCommit) { Remove-Item -LiteralPath $oldCommit -Force }
    foreach ($f in 'README.md', 'VERSION', 'CHANGELOG.md', 'COMMIT') {
        if (Test-Path -LiteralPath (Join-Path $Src $f)) { Copy-Item -LiteralPath (Join-Path $Src $f) -Destination $app -Force }
    }
    foreach ($f in 'Run-Bibliothek.ps1', 'Stop-Bibliothek.ps1', 'Uninstall-Bibliothek.ps1') {
        Copy-Item -LiteralPath (Join-Path (Join-Path $Src 'windows') $f) -Destination (Join-Path $Dst $f) -Force
    }
    # Aus dem Internet geladene Dateien tragen eine Zonenkennung; hier entfernen, damit nichts blockiert wird
    Get-ChildItem -LiteralPath $Dst -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue
}

# Anfangseinstellungen der Windows-Installation (Server nur auf localhost). Es gibt keine Konfigurationsdatei: Diese Werte werden als Einträge in die
# Datenbank (Tabelle app_settings) geschrieben und lassen sich danach in der Oberfläche ändern. Anmeldung mit dem Einrichtungskonto und danach mit
# lokalen Konten (Schulträger → Benutzerkonten) oder – nach Eintrag unter Einstellungen – mit dem Active Directory.
function New-InitialSettings {
    param([int]$HttpPort, [string]$PickupDir = 'mail-out')
    $cfg = [ordered]@{
        'Server.Prefix'                = @(('http://127.0.0.1:' + $HttpPort + '/'), ('http://localhost:' + $HttpPort + '/'))
        'Server.Workers'               = 4
        'Server.TrustProxy'            = $false
        'Library.Metadata.UserAgent'   = 'Bibliothek-Test/5.0 (+mailto:test@localhost.invalid)'
        # Testbetrieb: Benachrichtigungs-Mails werden nicht versendet, sondern als .eml-Dateien in diesen Ordner gelegt (mit dem Windows-Explorer/Outlook ansehen).
        # Für den echten Versand Mail.Mode in der Oberfläche auf 'Smtp' stellen (Passwort in secrets.env: BIBLIOTHEK_SMTP_PASSWORD).
        'Mail.Mode'                    = 'Pickup'
        'Mail.PickupDirectory'         = $PickupDir
        'Mail.From'                    = 'bibliothek@localhost.invalid'
        'Mail.FromName'                = 'Bibliothek (Test)'
        'Mail.BaseUrl'                 = ('http://127.0.0.1:' + $HttpPort + '/')
    }
    return $cfg
}

# SQL, das die Anfangseinstellungen einträgt, ohne vorhandene Werte zu überschreiben (Werte als Dollar-Zeichenketten: Anführungszeichen sind unkritisch)
function ConvertTo-SettingsSql {
    param($Settings)
    $lines = New-Object System.Collections.Generic.List[string]
    foreach ($k in $Settings.Keys) {
        $json = ConvertTo-Json -InputObject $Settings[$k] -Depth 8 -Compress
        if ($json.Contains('$bibjson$')) { throw 'Ungültiger Wert in den Anfangseinstellungen.' }
        $lines.Add("INSERT INTO app_settings (key, value, updated_by) VALUES ('" + $k + "', " + '$bibjson$' + $json + '$bibjson$' + "::jsonb, 'installer') ON CONFLICT (key) DO NOTHING;")
    }
    return ($lines -join "`n") + "`n"
}

function Read-SecretValue {
    param([string]$Path, [string]$Key)
    if (-not (Test-Path -LiteralPath $Path)) { return '' }
    foreach ($l in Get-Content -LiteralPath $Path -Encoding UTF8) {
        if ($l -match ('^\s*' + [regex]::Escape($Key) + '=(.*)$')) { return $Matches[1].Trim().Trim('"') }
    }
    return ''
}

# ---------------------------------------------------------------------------------------------------------------------
# Hauptablauf
# ---------------------------------------------------------------------------------------------------------------------
function Install-Main {
    Write-Host ''
    Write-Host '=============================================================================' -ForegroundColor Cyan
    Write-Host ' S.A.M. - Bibliothek des Schulträgers - Windows-Testinstallation' -ForegroundColor Cyan
    Write-Host '=============================================================================' -ForegroundColor Cyan

    # Ausgaben von sam.exe sind UTF-8
    try { [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false) } catch { }

    # ---- Voraussetzungen
    Write-Step 'Voraussetzungen prüfen'
    if (-not (Test-WindowsHost)) { Stop-Install 'Dieser Installer ist nur für 64-Bit-Windows.' }
    $SrcDir = Split-Path -Parent $PSScriptRoot
    foreach ($need in 'www', 'db', 'config', 'windows') {
        if (-not (Test-Path -LiteralPath (Join-Path $SrcDir $need))) { Stop-Install ("Im Projektordner fehlt '$need' ($SrcDir). Bitte den Installer aus dem entpackten, vollständigen Projektordner starten.") }
    }
    $installFull = [System.IO.Path]::GetFullPath($InstallDir).TrimEnd('\')
    if ($installFull.Length -le 3) { Stop-Install 'Bitte einen Unterordner als Zielordner angeben (z. B. C:\Bibliothek).' }
    if ($installFull.StartsWith($SrcDir.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase) -or ($installFull -ieq $SrcDir.TrimEnd('\'))) { Stop-Install 'Der Zielordner darf nicht innerhalb des Projektordners liegen.' }
    $userSid = $ForUserSid
    if (-not $userSid) { $userSid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value }
    Write-Info ('Projektordner: ' + $SrcDir)
    Write-Info ('Zielordner:    ' + $installFull)
    New-Item -ItemType Directory -Force -Path $installFull | Out-Null
    $configDir = Join-Path $installFull 'config'
    $logsDir = Join-Path $installFull 'logs'
    $secretsPath = Join-Path $configDir 'secrets.env'
    $statePath = Join-Path $installFull 'install-state.json'
    $isUpdate = Test-Path -LiteralPath $statePath

    # Vorherigen Zustand lesen (Aktualisierung)
    $prev = $null
    if (Test-Path -LiteralPath $statePath) { try { $prev = Get-Content -LiteralPath $statePath -Raw -Encoding UTF8 | ConvertFrom-Json } catch { } }
    Stop-RunningApp $installFull

    if ($BinSource) { Write-Info 'Hinweis: -BinSource ist ohne Wirkung (die Rust-Version braucht keine Npgsql-DLLs).' }

    # ---- Programm
    Write-Step 'Programm sam.exe'
    $sam = Find-SamExe $SrcDir
    Write-Info ('sam ' + $sam.Version + ': ' + $sam.Path)
    # Windows PowerShell dieses Installers startet später Run-Bibliothek.ps1 (Selbsttest, Einrichtungskonto)
    $psExe = (Get-Process -Id $PID).Path

    # ---- PostgreSQL
    Write-Step 'PostgreSQL'
    $pg = $null
    $pgSecretPath = Join-Path $configDir 'pg-admin.secret'
    New-Item -ItemType Directory -Force -Path $configDir | Out-Null
    $existing = @(Find-ExistingPostgres | Where-Object { $_.Major -ge 14 })
    $useExisting = $UseExistingPostgres.IsPresent
    if (-not $useExisting -and $existing.Count -gt 0) { $useExisting = $true; Write-Info ('Vorhandenen PostgreSQL ' + $existing[0].Major + ' gefunden - wird verwendet.') }

    if ($useExisting) {
        $bin = $PgBinDir
        $port = 5432
        $svc = ''
        $pgBase = ''
        if ($existing.Count -gt 0) {
            if (-not $bin) { $bin = $existing[0].Bin }
            $port = $existing[0].Port
            $svc = $existing[0].Service
            $pgBase = $existing[0].Base
        }
        if (-not $bin) {
            $c = Get-Command 'psql.exe' -ErrorAction SilentlyContinue
            if ($c) { $bin = Split-Path -Parent $c.Source }
        }
        if (-not $bin -or -not (Test-Path -LiteralPath (Join-Path $bin 'psql.exe'))) { Stop-Install 'psql.exe nicht gefunden. Bitte mit -PgBinDir den bin-Ordner des PostgreSQL angeben.' }
        if ($PgPort -gt 0) { $port = $PgPort }
        $super = $env:BIBLIOTHEK_PG_SUPERPASSWORD
        if (-not $super) { $super = Read-SecretValue $pgSecretPath 'PG_SUPERPASSWORD' }
        if (-not $super) {
            $sec = Read-Host ("Kennwort des PostgreSQL-Benutzers '" + $PgSuperUser + "' (Server " + $PgHost + ':' + $port + ')') -AsSecureString
            $bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec)
            try { $super = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr) } finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr) }
        }
        if ($svc) {
            $s = Get-Service -Name $svc -ErrorAction SilentlyContinue
            if ($s -and $s.Status -ne 'Running') { Write-Info "Starte Dienst $svc ..."; Start-Service -Name $svc }
        }
        $installedByUs = $false
        if ($prev -and $prev.pg -and $prev.pg.installedByInstaller) { $installedByUs = $true }
        $pg = @{ Host = $PgHost; Port = $port; Bin = $bin; SuperUser = $PgSuperUser; SuperPassword = $super; Service = $svc; InstalledByUs = $installedByUs; Base = $pgBase }
    } else {
        $n = Install-PostgresFresh $PgPort
        $pg = @{ Host = '127.0.0.1'; Port = $n.Port; Bin = $n.Bin; SuperUser = $n.SuperUser; SuperPassword = $n.SuperPassword; Service = $n.Service; InstalledByUs = $true; Base = $n.Base }
        # Superuser-Kennwort für spätere Aktualisierungen/Deinstallation ablegen (Datei wird unten mit Zugriffsrechten versehen)
        Write-TextFile $pgSecretPath ('PG_SUPERPASSWORD=' + $n.SuperPassword + [Environment]::NewLine)
    }
    Write-Info 'Warte auf den Datenbankserver ...'
    if (-not (Wait-PgReady $pg.Bin $pg.Host $pg.Port 90)) { Stop-Install ('Der PostgreSQL-Server antwortet nicht auf ' + $pg.Host + ':' + $pg.Port + ' (Dienst ' + $pg.Service + ' gestartet?).') }
    $t = Invoke-Psql $pg $pg.SuperUser $pg.SuperPassword 'postgres' 'SELECT 1;' -Tuples
    if ($t.Code -ne 0) { Stop-Install ("Anmeldung am PostgreSQL-Server als '" + $pg.SuperUser + "' fehlgeschlagen (Kennwort richtig?): " + $t.Output) }
    $ver = (Invoke-Psql $pg $pg.SuperUser $pg.SuperPassword 'postgres' 'SHOW server_version;' -Tuples).Output.Trim()
    Write-Info ('PostgreSQL ' + $ver + ' auf ' + $pg.Host + ':' + $pg.Port)

    # ---- Dateien
    Write-Step 'Anwendung kopieren'
    Copy-AppFiles $SrcDir $installFull $sam.Path
    New-Item -ItemType Directory -Force -Path $logsDir | Out-Null
    $samInstalled = Join-Path (Join-Path (Join-Path $installFull 'app') 'bin') 'sam.exe'

    # ---- Datenbank
    Write-Step 'Datenbank und Schema'
    $dbPass = Read-SecretValue $secretsPath 'BIBLIOTHEK_DB_PASSWORD'
    if (-not $dbPass) { $dbPass = New-RandomPassword 24 }
    $roleSql = @'
SELECT format('CREATE ROLE %I LOGIN PASSWORD %L', 'bibliothek', :'pw')
 WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'bibliothek') \gexec
SELECT format('ALTER ROLE %I PASSWORD %L', 'bibliothek', :'pw')
 WHERE EXISTS (SELECT FROM pg_roles WHERE rolname = 'bibliothek') \gexec
'@
    $r = Invoke-Psql $pg $pg.SuperUser $pg.SuperPassword 'postgres' $roleSql @{ pw = $dbPass }
    if ($r.Code -ne 0) { Stop-Install ('Datenbankbenutzer konnte nicht angelegt werden: ' + $r.Output) }

    $exists = (Invoke-Psql $pg $pg.SuperUser $pg.SuperPassword 'postgres' "SELECT 1 FROM pg_database WHERE datname = 'bibliothek';" -Tuples).Output.Trim()
    if ($exists -ne '1') {
        # Deutsche Sortierung bevorzugt (ICU), bei Fehlern schrittweise einfachere Varianten
        $variants = @(
            "CREATE DATABASE bibliothek OWNER bibliothek TEMPLATE template0 ENCODING 'UTF8' LOCALE_PROVIDER icu ICU_LOCALE 'de-DE' LC_COLLATE 'German_Germany' LC_CTYPE 'German_Germany';",
            "CREATE DATABASE bibliothek OWNER bibliothek TEMPLATE template0 ENCODING 'UTF8' LOCALE_PROVIDER icu ICU_LOCALE 'de-DE' LC_COLLATE 'C' LC_CTYPE 'C';",
            "CREATE DATABASE bibliothek OWNER bibliothek TEMPLATE template0 ENCODING 'UTF8';"
        )
        $created = $false
        $lastErr = ''
        foreach ($v in $variants) {
            $r = Invoke-Psql $pg $pg.SuperUser $pg.SuperPassword 'postgres' $v
            if ($r.Code -eq 0) { $created = $true; break }
            $lastErr = $r.Output
        }
        if (-not $created) { Stop-Install ('Datenbank konnte nicht angelegt werden: ' + $lastErr) }
        Write-Info 'Datenbank "bibliothek" angelegt.'
    } else {
        Write-Info 'Datenbank "bibliothek" vorhanden.'
    }
    $appConn = @{ Host = $pg.Host; Port = $pg.Port; Bin = $pg.Bin }
    $schemaFile = Join-Path (Join-Path (Join-Path $installFull 'app') 'db') 'schema.sql'
    $schemaSql = [System.IO.File]::ReadAllText($schemaFile, [System.Text.Encoding]::UTF8)
    $r = Invoke-Psql $appConn 'bibliothek' $dbPass 'bibliothek' $schemaSql
    if ($r.Code -ne 0) { Stop-Install ('Das Schema konnte nicht eingespielt werden: ' + $r.Output) }
    Write-Info 'Schema eingespielt (idempotent).'

    # ---- Einstellungen (Datenbank) und Umgebung
    Write-Step 'Einstellungen'
    # Port der Anwendung: bei einer Aktualisierung der bisher verwendete (secrets.env), sonst der Parameter
    $keepPort = 0
    $prevPort = Read-SecretValue $secretsPath 'BIBLIOTHEK_HTTP_PORT'
    if ($prevPort -match '^\d+$') { $keepPort = [int]$prevPort }
    if ($keepPort -gt 0 -and $keepPort -ne $HttpPort) { Write-Warn ("Die vorhandene Installation verwendet Port $keepPort (Parameter -HttpPort $HttpPort wird ignoriert)."); $HttpPort = $keepPort }
    # Umgebung: Datenbank-Angaben und Kennwörter (nur Prozess des Dienstes; Datei mit eingeschränkten Rechten)
    $envLines = @(('BIBLIOTHEK_DB_PASSWORD=' + $dbPass), ('BIBLIOTHEK_AD_PASSWORD=' + (Read-SecretValue $secretsPath 'BIBLIOTHEK_AD_PASSWORD')),
        ('BIBLIOTHEK_DB_HOST=' + $pg.Host), ('BIBLIOTHEK_DB_PORT=' + $pg.Port), ('BIBLIOTHEK_DB_SSLMODE=Disable'), ('BIBLIOTHEK_HTTP_PORT=' + $HttpPort))   # Klammern nötig: das Komma bindet stärker als +
    $smtpPw = Read-SecretValue $secretsPath 'BIBLIOTHEK_SMTP_PASSWORD'
    if ($smtpPw) { $envLines += ('BIBLIOTHEK_SMTP_PASSWORD=' + $smtpPw) }
    Write-TextFile $secretsPath (($envLines -join [Environment]::NewLine) + [Environment]::NewLine)
    $initDone = $false
    $hasSettings = (Invoke-Psql $appConn 'bibliothek' $dbPass 'bibliothek' "SELECT count(*) FROM app_settings WHERE key NOT LIKE 'System.%';" -Tuples).Output.Trim()
    if ($hasSettings -eq '0') {
        $initSql = ConvertTo-SettingsSql (New-InitialSettings -HttpPort $HttpPort -PickupDir (Join-Path $installFull 'mail-out'))
        $r = Invoke-Psql $appConn 'bibliothek' $dbPass 'bibliothek' $initSql
        if ($r.Code -ne 0) { Stop-Install ('Die Anfangseinstellungen konnten nicht gespeichert werden: ' + $r.Output) }
        $initDone = $true
        Write-Info 'Anfangseinstellungen in der Datenbank gespeichert (Änderungen später in der Oberfläche: Schulträger → Einstellungen).'
    } else {
        Write-Info 'Vorhandene Einstellungen in der Datenbank bleiben erhalten.'
    }
    Set-RestrictedAcl $configDir $userSid
    # Das Protokollverzeichnis muss für den Benutzer beschreibbar sein
    [void](Invoke-Native 'icacls.exe' @($logsDir, '/grant', ('*' + $userSid + ':(OI)(CI)M')))
    # Ordner für Test-Mails (Mail.Mode = Pickup)
    $mailOutDir = Join-Path $installFull 'mail-out'
    New-Item -ItemType Directory -Force -Path $mailOutDir | Out-Null
    [void](Invoke-Native 'icacls.exe' @($mailOutDir, '/grant', ('*' + $userSid + ':(OI)(CI)M')))

    # Adressen der Anwendung (Port wie oben bestimmt)
    $prefixes = @(('http://127.0.0.1:' + $HttpPort + '/'), ('http://localhost:' + $HttpPort + '/'))
    $firstUrl = $prefixes[0]
    $usedPort = ([uri]$firstUrl).Port
    if (-not $isUpdate) {
        $busy = Get-ListeningPorts
        if ($busy.Contains($usedPort)) { Stop-Install ("Port $usedPort ist belegt. Bitte mit -HttpPort einen freien Port angeben.") }
    }

    # sam.exe öffnet den Port selbst (ohne HttpListener): URL-Reservierungen einer früheren PowerShell-Installation werden nicht mehr gebraucht
    if ($prev -and $prev.urls -and @($prev.urls).Count -gt 0) {
        Write-Step 'URL-Reservierungen der PowerShell-Version entfernen'
        foreach ($u in @($prev.urls)) { Remove-UrlReservation ([string]$u); Write-Info ('entfernt: ' + $u) }
    }

    # ---- Start-/Beenden-Skripte
    Write-Step 'Start- und Beenden-Skripte'
    $startCmd = Join-Path $installFull 'Bibliothek-Starten.cmd'
    $stopCmd = Join-Path $installFull 'Bibliothek-Beenden.cmd'
    $logCmd = Join-Path $installFull 'Bibliothek-Protokoll.cmd'
    $uninstCmd = Join-Path $installFull 'Bibliothek-Deinstallieren.cmd'
    Write-BatchFile $startCmd ('@echo off' + "`n" +
        'chcp 65001 >nul' + "`n" +
        'title S.A.M. (Testserver) - Fenster offen lassen, solange die Anwendung laufen soll' + "`n" +
        'powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-Bibliothek.ps1" %*' + "`n" +
        'echo.' + "`n" +
        'echo Die Anwendung wurde beendet. Protokoll: %~dp0logs\bibliothek.log' + "`n" +
        'pause' + "`n")
    Write-BatchFile $stopCmd ('@echo off' + "`n" +
        'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Stop-Bibliothek.ps1"' + "`n" +
        'pause' + "`n")
    Write-BatchFile $logCmd ('@echo off' + "`n" +
        'if exist "%~dp0logs\bibliothek.log" (start "" notepad.exe "%~dp0logs\bibliothek.log") else (echo Noch kein Protokoll vorhanden. & pause)' + "`n")
    Write-BatchFile $uninstCmd ('@echo off' + "`n" +
        'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Uninstall-Bibliothek.ps1"' + "`n")

    # ---- Zustand für die Deinstallation
    $state = [ordered]@{
        installDir = $installFull
        sam        = $samInstalled
        version    = $sam.Version
        prefixes   = @($prefixes)
        forUserSid = $userSid
        pg         = [ordered]@{
            installedByInstaller = [bool]$pg.InstalledByUs
            host                 = $pg.Host
            port                 = $pg.Port
            bin                  = $pg.Bin
            base                 = $pg.Base
            service              = $pg.Service
            superUser            = $pg.SuperUser
        }
        installedUtc = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    }
    Write-TextFile $statePath (($state | ConvertTo-Json -Depth 6) + [Environment]::NewLine)

    # ---- Verknüpfungen
    $startLnk = ''
    if (-not $NoShortcuts) {
        Write-Step 'Verknüpfungen'
        try {
            $ws = New-Object -ComObject WScript.Shell
            $desk = [Environment]::GetFolderPath('CommonDesktopDirectory')
            $menu = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Bibliothek'
            New-Item -ItemType Directory -Force -Path $menu | Out-Null
            $items = @(
                @{ Dir = $desk; Name = 'Bibliothek starten'; Target = $startCmd },
                @{ Dir = $menu; Name = 'Bibliothek starten'; Target = $startCmd },
                @{ Dir = $menu; Name = 'Bibliothek beenden'; Target = $stopCmd },
                @{ Dir = $menu; Name = 'Bibliothek Protokoll'; Target = $logCmd },
                @{ Dir = $menu; Name = 'Bibliothek deinstallieren'; Target = $uninstCmd }
            )
            foreach ($it in $items) {
                $lnk = $ws.CreateShortcut((Join-Path $it.Dir ($it.Name + '.lnk')))
                $lnk.TargetPath = $it.Target
                $lnk.WorkingDirectory = $installFull
                $lnk.Save()
                if ($it.Dir -eq $desk) { $startLnk = Join-Path $it.Dir ($it.Name + '.lnk') }
            }
            Write-Info 'Desktop: "Bibliothek starten"; Startmenü: Ordner "Bibliothek".'
        } catch { Write-Warn ('Verknüpfungen konnten nicht angelegt werden: ' + $_.Exception.Message) }
    }

    # ---- Temporäres Einrichtungskonto (ab 18.0 immer versucht; es entsteht nur auf einer frischen Datenbank – die Anwendung prüft das selbst)
    # Das Kennwort bleibt in $script:SetupCredentials und wird erst NACH dem Ende des Ablaufprotokolls (Start-Transcript) angezeigt.
    if ($SetupAccount) { Write-Info 'Hinweis: -SetupAccount ist ab 18.0 ohne Wirkung (das Einrichtungskonto entsteht bei Neuinstallationen immer).' }
    if ($true) {
        Write-Step 'Temporäres Einrichtungskonto'
        $sa = Invoke-Native $psExe @('-NoLogo', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $installFull 'Run-Bibliothek.ps1'), '-NewSetupAccount')
        $cred = @{}
        foreach ($line in ($sa.Output -split "`r?`n")) {
            if ($line -match '^SAM_SETUP_(USER|PASSWORD|EXPIRES)=(.*)$') { $cred[$Matches[1]] = $Matches[2].Trim() } elseif ($line.Trim()) { Write-Info $line }
        }
        if ($sa.Code -eq 0 -and $cred['PASSWORD']) { $script:SetupCredentials = $cred; Write-Info 'Einrichtungskonto angelegt (Zugangsdaten ganz am Ende, außerhalb des Ablaufprotokolls).' }
        elseif ($sa.Code -eq 3) { Write-Info 'Keine Neuinstallation - kein Einrichtungskonto angelegt, vorhandene Daten unverändert.' }
        else { Write-Warn 'Das Einrichtungskonto konnte nicht angelegt werden (Meldung siehe oben).' }
    }

    # ---- Selbsttest
    Write-Step 'Selbsttest (Konfiguration, Datenbank, Schema)'
    $st = Invoke-Native $psExe @('-NoLogo', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $installFull 'Run-Bibliothek.ps1'), '-SelfTest')
    Write-Host $st.Output
    $selftestOk = ($st.Code -eq 0)
    if ($selftestOk) { Write-Info 'Selbsttest erfolgreich.' } else { Write-Warn 'Der Selbsttest ist fehlgeschlagen (Meldung siehe oben).' }

    # ---- Zusammenfassung
    Write-Host ''
    Write-Host '=============================================================================' -ForegroundColor Green
    Write-Host ' Installation abgeschlossen.' -ForegroundColor Green
    Write-Host ('   Starten:        Desktop-Verknüpfung "Bibliothek starten" oder ' + $startCmd)
    Write-Host ('   Adresse:        ' + $firstUrl)
    Write-Host ('   Programm:       ' + $samInstalled + ' (sam ' + $sam.Version + ')')
    Write-Host ('   Einstellungen:  in der Oberfläche (Schulträger → Einstellungen); Zugangsdaten: ' + $secretsPath)
    Write-Host ('   Protokoll:      ' + (Join-Path $logsDir 'bibliothek.log'))
    if ($initDone) { Write-Host ('   Test-Mails:     ' + $mailOutDir + '  (Benachrichtigungen landen als .eml-Dateien hier; Versand per SMTP: Schulträger → Einstellungen → E-Mail)') }
    Write-Host ('   Datenbank:      PostgreSQL ' + $pg.Host + ':' + $pg.Port + ', Datenbank "bibliothek"')
    Write-Host '   Anmeldung:      lokale Konten (Schulträger → Benutzerkonten); Active Directory unter Einstellungen → Active Directory'
    $oldCred = Join-Path $configDir 'Zugangsdaten-Testmodus.txt'
    if (Test-Path -LiteralPath $oldCred) {
        Write-Host ''
        Write-Host ('   HINWEIS: ' + $oldCred + ' stammt aus dem früheren Testmodus. Die Testbenutzer werden beim ersten Start') -ForegroundColor Yellow
        Write-Host '   zu lokalen Konten (gleiche Namen und Kennwörter; das Kennwort muss bei der ersten Anmeldung geändert werden).' -ForegroundColor Yellow
        Write-Host '   Danach wird die Datei nicht mehr gebraucht und sollte gelöscht werden (sie enthält Kennwörter im Klartext).' -ForegroundColor Yellow
    }
    Write-Host '=============================================================================' -ForegroundColor Green

    if (-not $NoLaunch -and $startLnk -and $selftestOk) {
        # über den Explorer starten, damit die Anwendung NICHT mit Administratorrechten läuft
        try { Start-Process -FilePath 'explorer.exe' -ArgumentList ('"' + $startLnk + '"') } catch { }
    }
    return $(if ($selftestOk) { 0 } else { 1 })
}

# ---------------------------------------------------------------------------------------------------------------------
# Einstieg (wird nicht ausgeführt, wenn das Skript zum Testen "dot-sourced" wird)
# ---------------------------------------------------------------------------------------------------------------------
if ($MyInvocation.InvocationName -ne '.') {
    if (-not (Test-IsAdmin)) {
        exit (Restart-Elevated)
    }
    $exitCode = 1
    $transcript = Join-Path $env:TEMP 'bibliothek-install.log'
    try { Start-Transcript -Path $transcript -Force | Out-Null } catch { }
    try {
        $res = @(Install-Main)
        $exitCode = [int]$res[$res.Count - 1]
    } catch {
        Write-Host ''
        Write-Host ('FEHLER: ' + $_.Exception.Message) -ForegroundColor Red
        Write-Host ('Ablaufprotokoll: ' + $transcript) -ForegroundColor Red
        $exitCode = 1
    } finally {
        try { Stop-Transcript | Out-Null } catch { }
    }
    # Einmalkennwort des Einrichtungskontos erst nach dem Ablaufprotokoll zeigen (es soll in keiner Datei landen)
    if ($script:SetupCredentials) {
        $c = $script:SetupCredentials
        Write-Host ''
        Write-Host ' TEMPORÄRES EINRICHTUNGSKONTO (nur jetzt sichtbar, nirgends gespeichert - bitte notieren):' -ForegroundColor Yellow
        Write-Host ('   Benutzername:   ' + $c['USER'])
        Write-Host ('   Einmalkennwort: ' + $c['PASSWORD'])
        Write-Host ('   Gültig bis:     ' + $c['EXPIRES'])
        Write-Host '   Bei der ersten Anmeldung muss das Kennwort geändert werden. Danach unter Schulträger → Benutzerkonten ein eigenes'
        Write-Host '   Konto mit der Rolle „Schulträger-Administration“ anlegen; dessen erste Anmeldung schließt das Einrichtungskonto.'
        $script:SetupCredentials = $null
    }
    if ($Relaunched) { Write-Host ''; [void](Read-Host 'Zum Schließen Enter drücken') }
    exit $exitCode
}

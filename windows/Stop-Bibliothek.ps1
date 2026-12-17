# Beendet S.A.M. dieser Installation (Programm app\bin\sam.exe; auch noch laufende Prozesse der früheren
# PowerShell-Version, die app\Start-Bibliothek.ps1 ausführen). Läuft unter Windows PowerShell 5.1 und PowerShell 7.
$ErrorActionPreference = 'Continue'
$base = $PSScriptRoot
$samExe = Join-Path (Join-Path (Join-Path $base 'app') 'bin') 'sam.exe'
$legacyScript = Join-Path (Join-Path $base 'app') 'Start-Bibliothek.ps1'

$found = 0
foreach ($p in Get-CimInstance -ClassName Win32_Process -ErrorAction SilentlyContinue) {
    if ($p.ProcessId -eq $PID) { continue }
    $path = [string]$p.ExecutablePath
    $cl = [string]$p.CommandLine
    $isSam = ($path -and ($path -ieq $samExe))
    $isLegacy = ($cl -and $cl.IndexOf($legacyScript, [StringComparison]::OrdinalIgnoreCase) -ge 0)
    if ($isSam -or $isLegacy) {
        try {
            Stop-Process -Id $p.ProcessId -Force -ErrorAction Stop
            $found++
        } catch {
            Write-Host "Prozess $($p.ProcessId) konnte nicht beendet werden: $($_.Exception.Message)" -ForegroundColor Yellow
        }
    }
}
if ($found -gt 0) { Write-Host "S.A.M. beendet ($found Prozess(e))." } else { Write-Host 'S.A.M. läuft nicht.' }
Start-Sleep -Seconds 2

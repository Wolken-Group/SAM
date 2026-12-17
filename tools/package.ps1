#requires -Version 7
# Windows-Gegenstück zu tools/package.sh: dist\sam-<Version>-windows-x86_64.zip und .zip.sha256
# Aufruf: pwsh tools/package.ps1 [-Bin target\release\sam.exe] [-Out dist]
param(
    [string]$Bin = '',
    [string]$Out = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Bin) { $Bin = Join-Path $root 'target/release/sam.exe' }
if (-not $Out) { $Out = Join-Path $root 'dist' }
if (-not (Test-Path -LiteralPath $Bin)) { throw "Programm fehlt: $Bin (zuerst: cargo build --release --locked)" }

$version = (Get-Content -LiteralPath (Join-Path $root 'VERSION') -Raw).Trim()
$name = "sam-$version-windows-x86_64.zip"
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path -LiteralPath $Out).Path
$stage = Join-Path ([System.IO.Path]::GetTempPath()) ('sam-paket-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path (Join-Path $stage 'bin') | Out-Null
try {
    Copy-Item -LiteralPath $Bin -Destination (Join-Path $stage 'bin/sam.exe')
    foreach ($d in 'www', 'db', 'config', 'windows') { Copy-Item -LiteralPath (Join-Path $root $d) -Destination $stage -Recurse }
    foreach ($f in 'Install-Windows.cmd', 'VERSION', 'CHANGELOG.md', 'README.md') { Copy-Item -LiteralPath (Join-Path $root $f) -Destination $stage }
    $sha = git -C $root rev-parse HEAD
    if ($LASTEXITCODE -eq 0) { [System.IO.File]::WriteAllText((Join-Path $stage 'COMMIT'), "$sha`n") }
    $zip = Join-Path $Out $name
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -Force
    $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    [System.IO.File]::WriteAllText("$zip.sha256", "$hash  $name`n")
    Write-Host $zip
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}

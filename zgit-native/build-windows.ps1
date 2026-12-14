[CmdletBinding()]
param()
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Run this script on Windows x64.' }
$target = 'x86_64-pc-windows-msvc'
$previousCARGO_TARGET_DIR = $env:CARGO_TARGET_DIR
$previousTEMP = $env:TEMP
$previousTMP = $env:TMP
Push-Location $PSScriptRoot
try {
    $env:CARGO_TARGET_DIR = Join-Path $PSScriptRoot 'target'
    $env:TEMP = Join-Path $PSScriptRoot 'build\windows\tmp'
    $env:TMP = $env:TEMP
    New-Item -ItemType Directory -Force -Path $env:TEMP, 'dist\windows' | Out-Null
    & cargo build --release --locked --target $target
    if ($LASTEXITCODE -ne 0) { throw 'Cargo could not build ZGit.' }
    Copy-Item -LiteralPath "target\$target\release\zgit-app.exe" -Destination 'dist\windows\ZGit.exe' -Force
} finally {
    $env:CARGO_TARGET_DIR = $previousCARGO_TARGET_DIR
    $env:TEMP = $previousTEMP
    $env:TMP = $previousTMP
    Pop-Location
}

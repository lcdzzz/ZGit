[CmdletBinding()]
param([switch]$ZipOnly, [string]$Iscc)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    & .\build-windows.ps1
    $exe = 'dist\windows\ZGit.exe'
    $zip = 'dist\windows\ZGit-windows-x64.zip'
    Compress-Archive -LiteralPath $exe -DestinationPath $zip -Force
    Get-FileHash -LiteralPath $exe, $zip -Algorithm SHA256
    if (!$ZipOnly) {
        if (!$Iscc) {
            $command = Get-Command ISCC.exe -ErrorAction SilentlyContinue
            if ($command) { $Iscc = $command.Source }
            else { $Iscc = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe' }
        }
        if (!(Test-Path -LiteralPath $Iscc -PathType Leaf)) { throw 'Install Inno Setup 6.3 or later, supply -Iscc or use -ZipOnly.' }
        & $Iscc 'native\windows\ZGit.iss'
        if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed.' }
        Get-FileHash -LiteralPath 'dist\windows\ZGit-windows-x64-setup.exe' -Algorithm SHA256
    }
} finally {
    Pop-Location
}

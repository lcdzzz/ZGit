[CmdletBinding()]
param([switch]$Package, [string]$Iscc, [switch]$Desktop)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'
$previousCARGO_TARGET_DIR = $env:CARGO_TARGET_DIR
$previousTEMP = $env:TEMP
$previousTMP = $env:TMP
$previousZGIT_TEST_EXE = $env:ZGIT_TEST_EXE
Push-Location $PSScriptRoot
try {
    if ($Package) { & .\package-windows.ps1 -Iscc $Iscc }
    else { & .\package-windows.ps1 -ZipOnly }
    $env:CARGO_TARGET_DIR = Join-Path $PSScriptRoot 'target'
    $env:TEMP = Join-Path $PSScriptRoot 'build\windows\tmp'
    $env:TMP = $env:TEMP
    $env:ZGIT_TEST_EXE = Join-Path $PSScriptRoot 'dist\windows\ZGit.exe'
    $exe = Get-Item -LiteralPath $env:ZGIT_TEST_EXE
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($exe.FullName))
    try {
        $reader.BaseStream.Position = 60
        $pe = $reader.ReadInt32()
        $reader.BaseStream.Position = $pe
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) { throw 'Expected an x64 PE file.' }
        $reader.BaseStream.Position = $pe + 24 + 68
        if ($reader.ReadUInt16() -ne 2) { throw 'Expected the Windows GUI subsystem.' }
    } finally { $reader.Dispose() }
    $metadata = & cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read the package version.' }
    if ($exe.VersionInfo.ProductVersion -ne ($metadata | ConvertFrom-Json).packages[0].version) { throw 'Incorrect version resource.' }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead((Join-Path $PSScriptRoot 'dist\windows\ZGit-windows-x64.zip'))
    try {
        if ($zip.Entries.Count -ne 1 -or $zip.Entries[0].FullName -ne 'ZGit.exe') { throw 'Invalid ZIP contents.' }
        $stream = $zip.Entries[0].Open()
        try {
            if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $exe.FullName).Hash) { throw 'ZIP hash mismatch.' }
        } finally { $stream.Dispose() }
    } finally { $zip.Dispose() }
    & cargo fmt --check
    if ($LASTEXITCODE -ne 0) { throw 'Formatting failed.' }
    & cargo clippy --release --locked --all-targets --target $target -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw 'Clippy failed.' }
    & cargo test --release --locked --target $target -- --include-ignored --test-threads=1 --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed.' }
    if ($Desktop) {
        $app = Start-Process -FilePath $exe.FullName -PassThru
        try {
            Start-Sleep -Seconds 5
            $app.Refresh()
            if ($app.HasExited -or !$app.Responding -or !$app.MainWindowHandle.ToInt64()) { throw 'The window did not start.' }
            $app | Select-Object Id, WorkingSet64, PrivateMemorySize64, PeakWorkingSet64
            $counters = Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -ErrorAction SilentlyContinue
            $gpu = @($counters | Where-Object { $_ -and $_.Name -like "pid_$($app.Id)_*" })
            if ($gpu.Count) { $gpu | Select-Object Name, DedicatedUsage, SharedUsage, TotalCommitted }
            else { Write-Warning 'No GPU memory counters are available for this process.' }
        } finally {
            if (!$app.HasExited) { [void]$app.CloseMainWindow() }
            $app.Dispose()
        }
    }
} finally {
    $env:CARGO_TARGET_DIR = $previousCARGO_TARGET_DIR
    $env:TEMP = $previousTEMP
    $env:TMP = $previousTMP
    $env:ZGIT_TEST_EXE = $previousZGIT_TEST_EXE
    Pop-Location
}

# Builds the app into windows\build. Needs Rust (MSVC) and the .NET 8 SDK.
param([string]$Version = '0.2.1')
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
cargo build --release -p periscope-core
if ($LASTEXITCODE) { exit $LASTEXITCODE }
# Self-contained: no .NET install is needed to run it.
dotnet publish windows\Periscope -c Release -o windows\build --self-contained "-p:Version=$Version"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
# The same for the Visual C++ runtime, which Windows does not include.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
    $vs = & $vswhere -latest -products * -property installationPath
    $runtime = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -ErrorAction SilentlyContinue |
        Select-Object -Last 1
    if ($runtime) { Copy-Item "$($runtime.FullName)\*.dll" windows\build }
    else { Write-Warning 'Visual C++ runtime not found; the build needs it installed.' }
}
Write-Host "Built windows\build\Periscope.exe"

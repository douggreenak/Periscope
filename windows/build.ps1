# Builds the app into windows\build. Needs Rust (MSVC) and the .NET 8 SDK.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
cargo build --release -p periscope-core
if ($LASTEXITCODE) { exit $LASTEXITCODE }
dotnet publish windows\Periscope -c Release -o windows\build
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Write-Host "Built windows\build\Periscope.exe"

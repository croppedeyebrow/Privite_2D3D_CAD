# Build and open the CAD Studio window.
$ErrorActionPreference = "Stop"
$Root = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $Root

cargo run -p cad_app
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

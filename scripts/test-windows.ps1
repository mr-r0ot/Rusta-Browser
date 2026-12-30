param(
  [string]$Root = (Split-Path -Parent $PSScriptRoot),
  [string]$Target = "x86_64-pc-windows-gnu"
)
$ErrorActionPreference = "Stop"
Set-Location $Root

$sysroot = (& rustc --print sysroot).Trim()
$selfContained = Join-Path $sysroot "lib\rustlib\$Target\bin\self-contained"
$targetBin = Join-Path $sysroot "lib\rustlib\$Target\bin"
if (Test-Path -LiteralPath $selfContained) { $env:PATH = "$selfContained;$env:PATH" }
if (Test-Path -LiteralPath $targetBin) { $env:PATH = "$targetBin;$env:PATH" }
if (Test-Path -LiteralPath 'C:\msys64\mingw64\bin') { $env:PATH = "C:\msys64\mingw64\bin;$env:PATH" }
$toolsBin = Join-Path $Root 'tools\bin'
if (Test-Path -LiteralPath $toolsBin) { $env:PATH = "$toolsBin;$env:PATH" }

cargo test --locked --lib --target $Target
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

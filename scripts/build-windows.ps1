param(
  [string]$Root = (Split-Path -Parent $PSScriptRoot),
  [string]$Target = "",
  [string]$OutDir = ""
)
$ErrorActionPreference = "Stop"
Set-Location $Root

$hostTriple = (& rustc -vV | Select-String '^host:').ToString().Split(':')[1].Trim()
$buildTriple = if ($Target) { $Target } else { $hostTriple }

# Make a GNU toolchain (local or MSYS2-installed) discoverable. GitHub Actions installs
# mingw-w64 through MSYS2 and passes -Target x86_64-pc-windows-gnu.
$sysroot = (& rustc --print sysroot).Trim()
$gnuBin = Join-Path $sysroot "lib\rustlib\$buildTriple\bin"
$selfContained = Join-Path $gnuBin 'self-contained'
if (Test-Path -LiteralPath $selfContained) { $env:PATH = "$selfContained;$gnuBin;$env:PATH" }
$toolsBin = Join-Path $Root 'tools\bin'
if (Test-Path -LiteralPath $toolsBin) { $env:PATH = "$toolsBin;$env:PATH" }

$cargoArgs = @('build', '--release', '--locked')
if ($Target) { $cargoArgs += @('--target', $Target) }
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }

$outDir = if ($OutDir) { $OutDir } else { Join-Path $Root 'Builds\Windows' }
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$src = if ($Target) { Join-Path $Root "target\$Target\release\RustaBrowser.exe" } else { Join-Path $Root 'target\release\RustaBrowser.exe' }
if (-not (Test-Path -LiteralPath $src)) { throw "Built exe not found at $src" }
$dst = Join-Path $outDir 'RustaBrowser.exe'
Copy-Item -LiteralPath $src -Destination $dst -Force

$item = Get-Item -LiteralPath $dst
$hash = (Get-FileHash -LiteralPath $dst -Algorithm SHA256).Hash
Write-Output ("Built {0} ({1:N0} bytes) sha256={2}" -f $dst, $item.Length, $hash)

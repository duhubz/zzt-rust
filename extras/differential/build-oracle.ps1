param(
  [string]$ReferenceRoot = "",
  [string]$OutDir = ""
)

$ErrorActionPreference = "Stop"
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
if ([string]::IsNullOrWhiteSpace($ReferenceRoot)) {
  $ReferenceRoot = Join-Path $repo "reference\reconstruction-of-zzt\SRC"
}
if ([string]::IsNullOrWhiteSpace($OutDir)) {
  $OutDir = Join-Path $PSScriptRoot "build"
}

$python = Get-Command python -ErrorAction SilentlyContinue
if (-not $python) {
  $python = Get-Command python3 -ErrorAction SilentlyContinue
}
if (-not $python) {
  throw "Python 3 is required to instrument the copied reference sources."
}
$fpc = Get-Command fpc -ErrorAction SilentlyContinue
$fpcPath = if ($fpc) { $fpc.Source } else { $null }
if (-not $fpcPath) {
  $fallback = "C:\FPC\3.2.2\bin\i386-win32\fpc.exe"
  if (Test-Path $fallback) {
    $fpcPath = $fallback
  }
}
if (-not $fpcPath) {
  throw "Free Pascal (fpc) is required; install it, add it to PATH, or install FPC 3.2.2 at $fallback."
}

$src = Join-Path $OutDir "src"
if (Test-Path $src) {
  Remove-Item -Recurse -Force $src
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

& $python.Source (Join-Path $PSScriptRoot "instrument.py") $ReferenceRoot $src
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$output = Join-Path $OutDir "oracle.exe"
Push-Location $OutDir
try {
  & $fpcPath "-Mtp" "-Fu$src" "-o$output" (Join-Path $src "ORACLE.PAS")
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
  Pop-Location
}

Write-Host "oracle built: $output"
Write-Host "run one trace: powershell -File extras/differential/run-trace.ps1 -Trace tests/fixtures/traces/demo-title-move.json"

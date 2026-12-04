param(
  [Parameter(Mandatory = $true)][string]$Trace,
  [string]$World = "",
  [string]$OutDir = "",
  [string]$Oracle = ""
)

$ErrorActionPreference = "Stop"
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
if ([string]::IsNullOrWhiteSpace($OutDir)) {
  $OutDir = Join-Path $PSScriptRoot "dumps"
}
if ([string]::IsNullOrWhiteSpace($Oracle)) {
  $Oracle = Join-Path $PSScriptRoot "build\oracle.exe"
}
if (-not (Test-Path $Oracle)) {
  throw "oracle binary not found at $Oracle; run extras/differential/build-oracle.ps1 first"
}

$python = Get-Command python -ErrorAction SilentlyContinue
if (-not $python) {
  $python = Get-Command python3 -ErrorAction SilentlyContinue
}
if (-not $python) {
  throw "Python 3 is required to convert the trace JSON."
}

$tracePath = (Resolve-Path $Trace).Path
$name = [System.IO.Path]::GetFileNameWithoutExtension($tracePath)
$trc = Join-Path $OutDir "$name.trc"
$dump = Join-Path $OutDir $name
New-Item -ItemType Directory -Force -Path $dump | Out-Null

& $python.Source (Join-Path $PSScriptRoot "trace_to_trc.py") $tracePath $trc
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

if ([string]::IsNullOrWhiteSpace($World)) {
  $traceJson = Get-Content -Raw $tracePath | ConvertFrom-Json
  $fixture = Join-Path $repo "tests\fixtures\$($traceJson.world)"
  $licensed = Join-Path $repo "test-worlds\$($traceJson.world)"
  if (Test-Path $fixture) {
    $World = $fixture
  } elseif (Test-Path $licensed) {
    $World = $licensed
  } else {
    throw "world not found for trace: $($traceJson.world)"
  }
}

& $Oracle $trc $World $dump
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Host "dumps written to $dump"

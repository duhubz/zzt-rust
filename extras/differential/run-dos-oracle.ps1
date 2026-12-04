param(
    [switch]$Pilot,
    [switch]$Full,
    [switch]$Repeat,
    [string]$DosBox = $env:DOSBOX_X,
    [string]$ZztDir = $env:ZZT_DOS_DIR,
    [string]$Worlds = "",
    [string]$WorldsDir = "",
    [string]$Checkpoints = "",
    [int]$Timeout = 180,
    [int]$Limit = 0,
    [string]$OutDir = ""
)

$ErrorActionPreference = "Stop"
$driver = Join-Path $PSScriptRoot "dos_oracle.py"
if (-not (Test-Path $driver)) {
    Write-Error "DOS oracle driver not found: $driver"
}

$arguments = @($driver)
if ($Pilot) {
    $arguments += "--pilot"
} elseif ($Full) {
    # Full is the driver default; keep the switch for an explicit command.
}
if ($Repeat) {
    $arguments += "--repeat"
}
if ($DosBox) {
    $arguments += @("--dosbox", $DosBox)
}
if ($ZztDir) {
    $arguments += @("--zzt-dir", $ZztDir)
}
if ($Worlds) {
    $arguments += @("--worlds", $Worlds)
}
if ($WorldsDir) {
    $arguments += @("--worlds-dir", $WorldsDir)
}
if ($Checkpoints) {
    $arguments += @("--checkpoints", $Checkpoints)
}
if ($Timeout -gt 0) {
    $arguments += @("--timeout", "$Timeout")
}
if ($Limit -gt 0) {
    $arguments += @("--limit", "$Limit")
}
if ($OutDir) {
    $arguments += @("--out", $OutDir)
}

& python @arguments
exit $LASTEXITCODE

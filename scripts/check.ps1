$ErrorActionPreference = "Stop"

function Run($name, [scriptblock]$block) {
  Write-Host "==> $name"
  $global:LASTEXITCODE = 0
  & $block
  if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
  }
}

if (Get-Command git -ErrorAction SilentlyContinue) {
  $global:LASTEXITCODE = 0
  git rev-parse --is-inside-work-tree *> $null
  if ($LASTEXITCODE -eq 0) {
    Write-Host "==> secret & env check"

    $envDeny = '(^|/)\.env(\.[^/]+)?$'
    $envAllow = '(^|/)\.env\.(example|sample|template|dist)$'
    $tracked = @(git ls-files 2>$null)
    $forbiddenEnv = @($tracked | Where-Object { $_ -match $envDeny -and $_ -notmatch $envAllow })
    if ($forbiddenEnv.Count -gt 0) {
      [Console]::Error.WriteLine("Error: .env file detected (never commit secrets):")
      $forbiddenEnv | ForEach-Object { [Console]::Error.WriteLine($_) }
      exit 1
    }

    $secretPattern = 'BEGIN [A-Z0-9 ]*PRIVATE KEY|ghp_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{22,}|(^|[^A-Za-z0-9])sk-[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}'
    if ($env:CI -eq "true") {
      $global:LASTEXITCODE = 0
      git grep -IqE $secretPattern HEAD -- . ':(exclude)scripts/check.sh' ':(exclude)scripts/check.ps1' ':(exclude)reference' 2>$null
      $status = $LASTEXITCODE
      if ($status -eq 0) {
        [Console]::Error.WriteLine("Error: potential secret or credential detected in tracked files.")
        exit 1
      } elseif ($status -gt 1) {
        [Console]::Error.WriteLine("Error: secret scan failed (git grep exited $status).")
        exit 1
      }
    } else {
      $addedLines = @(git diff --cached -U0 -- . ':(exclude)scripts/check.sh' ':(exclude)scripts/check.ps1' ':(exclude)reference' 2>$null) | Where-Object { $_ -match '^\+' -and $_ -notmatch '^\+\+\+' }
      if ($addedLines | Where-Object { $_ -cmatch $secretPattern }) {
        [Console]::Error.WriteLine("Error: potential secret or credential detected in staged changes.")
        exit 1
      }
    }
  }
}

$isTemplateScaffold = (Test-Path AGENTS.md) -and ((Get-Content AGENTS.md -Raw) -match "<PROJECT_NAME>")
if ($isTemplateScaffold) {
  Write-Host "Notice: template placeholders detected in AGENTS.md (run /setup to initialize)."
}

if (Test-Path package.json) {
  if (($env:CI -eq "true") -or (-not (Test-Path node_modules))) {
    if (Test-Path package-lock.json) {
      Run "install" { npm ci }
    } else {
      Run "install" { npm install }
    }
  }
  Run "lint" { npm run lint --if-present }
  Run "format check" { npm run format:check --if-present }
  Run "typecheck" { npm run typecheck --if-present }
  Run "test" { npm test --if-present }
  Run "build" { npm run build --if-present }
} elseif ((Test-Path pyproject.toml) -or (Test-Path requirements.txt)) {
  if (Test-Path requirements.txt) {
    Run "install" { python -m pip install -r requirements.txt }
  } elseif ((Test-Path pyproject.toml) -and ((Get-Content pyproject.toml -Raw) -match '(?m)^\[(project|build-system)\]')) {
    Run "install" { python -m pip install -e . }
  }
  Run "test" { python -m pytest }
  Run "lint" { ruff check . }
  Run "format check" { ruff format --check . }
} elseif (Test-Path go.mod) {
  Run "vet" { go vet ./... }
  Run "test" { go test ./... }
  Run "build" { go build ./... }
} elseif (Test-Path Cargo.toml) {
  if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    [Console]::Error.WriteLine("Error: Cargo.toml found but cargo is not on PATH. Install Rust: https://rustup.rs")
    exit 1
  }
  Run "install" { cargo fetch }
  Run "format check" { cargo fmt --all -- --check }
  Run "lint" { cargo clippy --all-targets --all-features -- -D warnings }
  Run "typecheck" { cargo check --all-targets --all-features }
  Run "test" { cargo test --all-features --quiet }
  Run "reference coverage" { cargo run --quiet --example check_reference_coverage }
  Run "build" { cargo build --all-features }
} elseif ($isTemplateScaffold) {
  Write-Host "==> scaffold check"
  Write-Host "No project manifest yet (template scaffold mode). Skipping language gates."
} else {
  [Console]::Error.WriteLine("No recognized project type. Edit scripts/check.ps1.")
  exit 1
}

Write-Host "All checks passed."

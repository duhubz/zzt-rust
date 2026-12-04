#!/usr/bin/env sh
set -eu

run() {
  echo "==> $1"
  shift
  "$@"
}

if command -v git >/dev/null 2>&1 && git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  echo "==> secret & env check"

  ENV_DENY='(^|/)\.env(\.[^/]+)?$'
  ENV_ALLOW='(^|/)\.env\.(example|sample|template|dist)$'
  FORBIDDEN_ENV=$(git ls-files 2>/dev/null | grep -E "$ENV_DENY" | grep -vE "$ENV_ALLOW" || true)
  if [ -n "$FORBIDDEN_ENV" ]; then
    echo "Error: .env file detected (never commit secrets):" >&2
    echo "$FORBIDDEN_ENV" >&2
    exit 1
  fi

  SECRET_PATTERNS='BEGIN [A-Z0-9 ]*PRIVATE KEY|ghp_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{22,}|(^|[^A-Za-z0-9])sk-[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}'
  if [ "${CI:-}" = "true" ]; then
    GREP_STATUS=0
    git grep -IqE "$SECRET_PATTERNS" HEAD -- . ':(exclude)scripts/check.sh' ':(exclude)scripts/check.ps1' ':(exclude)reference' 2>/dev/null || GREP_STATUS=$?
    if [ "$GREP_STATUS" -eq 0 ]; then
      echo "Error: potential secret or credential detected in tracked files." >&2
      exit 1
    elif [ "$GREP_STATUS" -gt 1 ]; then
      echo "Error: secret scan failed (git grep exited $GREP_STATUS)." >&2
      exit 1
    fi
  elif git diff --cached -U0 -- . ':(exclude)scripts/check.sh' ':(exclude)scripts/check.ps1' ':(exclude)reference' 2>/dev/null | grep -E '^\+' | grep -vE '^\+\+\+' | grep -Eq "$SECRET_PATTERNS"; then
    echo "Error: potential secret or credential detected in staged changes." >&2
    exit 1
  fi
fi

if [ -f AGENTS.md ] && grep -q "<PROJECT_NAME>" AGENTS.md; then
  echo "Notice: template placeholders detected in AGENTS.md (run /setup to initialize)."
fi

if [ -f package.json ]; then
  if [ "${CI:-}" = "true" ] || [ ! -d node_modules ]; then
    if [ -f package-lock.json ]; then
      run "install" npm ci
    else
      run "install" npm install
    fi
  fi
  run "lint" npm run lint --if-present
  run "format check" npm run format:check --if-present
  run "typecheck" npm run typecheck --if-present
  run "test" npm test --if-present
  run "build" npm run build --if-present
elif [ -f pyproject.toml ] || [ -f requirements.txt ]; then
  PY=python3
  command -v python3 >/dev/null 2>&1 || PY=python
  if [ -f requirements.txt ]; then
    run "install" "$PY" -m pip install -r requirements.txt
  elif [ -f pyproject.toml ] && grep -qE '^\[(project|build-system)\]' pyproject.toml; then
    run "install" "$PY" -m pip install -e .
  fi
  run "test" "$PY" -m pytest
  run "lint" ruff check .
  run "format check" ruff format --check .
elif [ -f go.mod ]; then
  run "vet" go vet ./...
  run "test" go test ./...
  run "build" go build ./...
elif [ -f Cargo.toml ]; then
  command -v cargo >/dev/null 2>&1 || {
    echo "Error: Cargo.toml found but cargo is not on PATH. Install Rust: https://rustup.rs" >&2
    exit 1
  }
  run "install" cargo fetch
  run "format check" cargo fmt --all -- --check
  run "lint" cargo clippy --all-targets --all-features -- -D warnings
  run "typecheck" cargo check --all-targets --all-features
  run "test" cargo test --all-features --quiet
  run "reference coverage" cargo run --quiet --example check_reference_coverage
  run "build" cargo build --all-features
elif [ -f AGENTS.md ] && grep -q "<PROJECT_NAME>" AGENTS.md; then
  echo "==> scaffold check"
  echo "No project manifest yet (template scaffold mode). Skipping language gates."
else
  echo "No recognized project type. Edit scripts/check.sh." >&2
  exit 1
fi

echo "All checks passed."

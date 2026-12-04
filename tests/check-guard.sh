#!/usr/bin/env sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

pass=0
fail=0

ok() {
  pass=$((pass + 1))
  echo "ok - $1"
}

bad() {
  fail=$((fail + 1))
  echo "FAIL - $1" >&2
}

new_repo() {
  dir="$WORK/$1"
  mkdir -p "$dir/scripts"
  printf '# Project: <PROJECT_NAME>\n' > "$dir/AGENTS.md"
  cp "$ROOT/scripts/check.sh" "$dir/scripts/check.sh"
  (
    cd "$dir"
    git init -q
    git config user.email test@example.com
    git config user.name test
  )
  echo "$dir"
}

expect() {
  want="$1"
  dir="$2"
  label="$3"
  set +e
  ( cd "$dir" && unset CI && sh scripts/check.sh >/dev/null 2>&1 )
  got=$?
  set -e
  if [ "$got" -eq "$want" ]; then
    ok "$label"
  else
    bad "$label (expected exit $want, got $got)"
  fi
}

add() {
  dir="$1"
  name="$2"
  content="$3"
  printf '%s\n' "$content" > "$dir/$name"
  ( cd "$dir" && git add -f -- "$name" )
}

d=$(new_repo clean)
expect 0 "$d" "clean scaffold passes"

d=$(new_repo github-token)
add "$d" secret.txt "token = ghp_""ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
expect 1 "$d" "staged GitHub token is rejected"

d=$(new_repo ssh2-key)
add "$d" id_test "---- BEGIN SSH2 ENCRYPTED ""PRIVATE KEY ----"
expect 1 "$d" "staged SSH2 private key is rejected"

d=$(new_repo env-deny)
add "$d" ".env.local" "FOO=bar"
expect 1 "$d" "staged .env.local is rejected"

d=$(new_repo env-allow)
add "$d" ".env.sample" "FOO="
expect 0 "$d" "staged .env.sample is allowed"

d=$(new_repo sk-false-positive)
add "$d" note.txt "this is a disk-abcdefghijklmnopqrstuvwxyz value"
expect 0 "$d" "sk- inside a word is not a false positive"

d=$(new_repo self-match)
( cd "$d" && git add -f scripts/check.sh )
expect 0 "$d" "the check script can stage itself"

d=$(new_repo env-deletion)
add "$d" ".env" "FOO=secret"
( cd "$d" && git commit -qm "add env" && git rm -q .env )
expect 0 "$d" "staging removal of a tracked .env is allowed"

echo "passed: $pass, failed: $fail"
[ "$fail" -eq 0 ]

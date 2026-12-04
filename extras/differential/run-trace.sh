#!/usr/bin/env sh
set -eu

repo=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
trace=${1:?usage: run-trace.sh <trace.json> [world.zzt] [out-dir]}
world=${2:-}
out_dir=${3:-"$repo/extras/differential/dumps"}
oracle=${ZZT_ORACLE_BIN:-"$repo/extras/differential/build/oracle"}

if [ ! -x "$oracle" ]; then
  echo "oracle binary not found at $oracle; run extras/differential/build-oracle.sh first" >&2
  exit 1
fi
if command -v python3 >/dev/null 2>&1; then
  python=python3
elif command -v python >/dev/null 2>&1; then
  python=python
else
  echo "Python 3 is required to convert the trace JSON." >&2
  exit 1
fi

trace=$(CDPATH= cd -- "$(dirname -- "$trace")" && pwd)/$(basename -- "$trace")
name=$(basename -- "$trace" .json)
mkdir -p "$out_dir/$name"
trc="$out_dir/$name.trc"
dump="$out_dir/$name"

"$python" "$(dirname -- "$0")/trace_to_trc.py" "$trace" "$trc"

if [ -z "$world" ]; then
  world_name=$("$python" -c 'import json,sys; print(json.load(open(sys.argv[1]))["world"])' "$trace")
  if [ -f "$repo/tests/fixtures/$world_name" ]; then
    world="$repo/tests/fixtures/$world_name"
  elif [ -f "$repo/test-worlds/$world_name" ]; then
    world="$repo/test-worlds/$world_name"
  else
    echo "world not found for trace: $world_name" >&2
    exit 1
  fi
fi

"$oracle" "$trc" "$world" "$dump"
echo "dumps written to $dump"

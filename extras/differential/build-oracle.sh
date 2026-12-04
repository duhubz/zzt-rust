#!/usr/bin/env sh
set -eu

repo=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
reference_root=${1:-"$repo/reference/reconstruction-of-zzt/SRC"}
out_dir=${2:-"$repo/extras/differential/build"}

if command -v python3 >/dev/null 2>&1; then
  python=python3
elif command -v python >/dev/null 2>&1; then
  python=python
else
  echo "Python 3 is required to instrument the copied reference sources." >&2
  exit 1
fi
if ! command -v fpc >/dev/null 2>&1; then
  echo "Free Pascal (fpc) is required; install it and add it to PATH." >&2
  exit 1
fi

src="$out_dir/src"
rm -rf "$src"
mkdir -p "$out_dir"

"$python" "$(dirname -- "$0")/instrument.py" "$reference_root" "$src"
(
  cd "$out_dir"
  fpc -Mtp "-Fu$src" -o"$out_dir/oracle" "$src/ORACLE.PAS"
)

echo "oracle built: $out_dir/oracle"
echo "run one trace: sh extras/differential/run-trace.sh tests/fixtures/traces/demo-title-move.json"

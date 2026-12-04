#!/usr/bin/env bash
# Downloads freeware ZZT 3.2 into work/zzt and checks the tools run-dos.sh needs.
# Nothing downloaded here is committed (work/ is gitignored).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$here/work"
url="https://museumofzzt.com/zgames/z/zzt.zip"
exe_sha256="6a7f8d7f60f33f43ca4b008c02ae436cb4025da259b5c73947580f6ddf06fadb"

missing=()
for tool in dosbox Xvfb xdotool import convert unzip curl sha256sum; do
    command -v "$tool" >/dev/null || missing+=("$tool")
done
if ((${#missing[@]})); then
    echo "missing tools: ${missing[*]}" >&2
    echo "Debian/Ubuntu: sudo apt-get install dosbox xvfb xdotool imagemagick unzip curl" >&2
    exit 1
fi

mkdir -p "$work/zzt"
if [[ ! -f "$work/zzt/ZZT.EXE" ]]; then
    curl -fsSL "$url" -o "$work/zzt.zip"
    unzip -oq "$work/zzt.zip" -d "$work/zzt"
fi
actual="$(sha256sum "$work/zzt/ZZT.EXE" | cut -d' ' -f1)"
if [[ "$actual" != "$exe_sha256" ]]; then
    echo "ZZT.EXE sha256 $actual does not match the expected 3.2 build $exe_sha256" >&2
    exit 1
fi
echo "ZZT 3.2 ready in $work/zzt"

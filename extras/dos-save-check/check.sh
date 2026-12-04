#!/usr/bin/env bash
# Runs one script on both sides and diffs the saves.
#
#   check.sh WORLD.ZZT SCRIPT.keys NAME
#
# Writes work/zzt/NAME.SAV (DOS) and work/NAME-port.SAV (port), then runs
# `dos_save_check diff`. Exit status 1 means the saves differ.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
world="$1"; script="$2"; name="${3^^}"
"$here/run-dos.sh" "$world" "$script" "$name"
cd "$repo"
cargo run -q --example dos_save_check -- port "$world" "$script" "$here/work/$name-port.SAV"
cargo run -q --example dos_save_check -- diff "$here/work/zzt/$name.SAV" "$here/work/$name-port.SAV"

#!/usr/bin/env bash
# Runs a world in real ZZT.EXE 3.2 under DOSBox on a virtual display, plays a
# key script, and saves the game.
#
#   run-dos.sh WORLD.ZZT SCRIPT.keys SAVNAME
#
# WORLD.ZZT is copied into work/zzt with an upper-case 8.3 name. SAVNAME is at
# most 8 characters; the save lands in work/zzt/SAVNAME.SAV and screenshots in
# work/shots/. Set DISPLAY_NUM to use a display other than :99.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$here/work"
world="$1"; script="$2"; save="${3^^}"
[[ -f "$work/zzt/ZZT.EXE" ]] || { echo "run setup.sh first" >&2; exit 1; }
(( ${#save} <= 8 )) || { echo "SAVNAME must be at most 8 characters" >&2; exit 1; }

stem="$(basename "$world")"; stem="${stem%.*}"; stem="${stem^^}"
(( ${#stem} <= 8 )) || { echo "world name must be 8.3" >&2; exit 1; }
[[ "$(realpath "$world")" == "$(realpath -m "$work/zzt/$stem.ZZT")" ]] || cp "$world" "$work/zzt/$stem.ZZT"
rm -f "$work/zzt/$save.SAV"
mkdir -p "$work/shots"

cat > "$work/dosbox.conf" <<CONF
[sdl]
output=surface
[render]
frameskip=0
[cpu]
core=normal
cycles=fixed 3000
[mixer]
nosound=true
[speaker]
pcspeaker=false
[autoexec]
mount c "$work/zzt"
c:
ZZT $stem
CONF

export DISPLAY=":${DISPLAY_NUM:-99}"
started_xvfb=""
if ! xdotool getdisplaygeometry >/dev/null 2>&1; then
    Xvfb "$DISPLAY" -screen 0 1024x768x24 >"$work/xvfb.log" 2>&1 &
    started_xvfb=$!
    sleep 1
fi
SDL_AUDIODRIVER=dummy dosbox -conf "$work/dosbox.conf" >"$work/dosbox.log" 2>&1 &
dosbox_pid=$!
cleanup() {
    kill "$dosbox_pid" 2>/dev/null || true
    [[ -n "$started_xvfb" ]] && kill "$started_xvfb" 2>/dev/null || true
}
trap cleanup EXIT
sleep 4
window="$(xdotool search --name DOSBox | head -1)"
press() { xdotool key --window "$window" "$1"; sleep 0.8; }
shot_index=0
shot() {
    local file
    file="$work/shots/$save-$(printf %02d "$shot_index")-$1.png"
    import -window root "$file"
    shot_index=$((shot_index + 1))
}

# Game Configuration (keyboard, color), close About, start play paused.
press k; press c; sleep 2; press Escape; press p; sleep 1
shot paused

while read -r command arg1 _; do
    case "$command" in
        ''|'#'*) ;;
        key) press "$arg1" ;;
        wait) sleep "$arg1"; shot "wait$arg1" ;;
        *) echo "bad script line: $command" >&2; exit 1 ;;
    esac
done < <(sed 's/#.*//' "$script")
shot final

# Save: S, clear the default name, type SAVNAME, Enter.
press s
for _ in 1 2 3 4 5 6 7 8; do xdotool key --window "$window" BackSpace; done
xdotool type --window "$window" --delay 150 "$save"
press Return; sleep 2
[[ -f "$work/zzt/$save.SAV" ]] || { echo "DOS did not write $save.SAV" >&2; exit 1; }
echo "wrote $work/zzt/$save.SAV"

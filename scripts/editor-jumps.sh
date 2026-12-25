#!/usr/bin/env bash
# E21. How long the editor needs for the right picture after a jump: 98 single
# clicks in the timeline, then pulling the white line there and back. It works
# on a copy of the project, with a home folder of its own, on an invisible
# desktop with the real graphics card. Let the laptop rest first.
#
# Usage: scripts/gnome-box.sh scripts/editor-jumps.sh PROJECT [clicks]
#   Fewer clicks are quicker while looking for a cause. The result that counts
#   needs all of them.
# A test recording for it: scripts/bench-clips.sh FOLDER, and then
#   cargo run --release -p swoomo-export --example fast-editing -- \
#     new FOLDER/typing.swoomo 1080 10 FOLDER/typing
set -euo pipefail
p=$1 clicks=${2:-100} d=$(mktemp -d) app=; trap 'kill $app 2>/dev/null; rm -rf "$d"' EXIT
export HOME=$d SWOOMO_PLACES=$d/places; SWOOMO_WINDOW=usual; unset XDG_CONFIG_HOME XDG_CACHE_HOME
mkdir -p "$d/.config/swoomo"; echo '{"theme":"dark"}' >"$d/.config/swoomo/settings.json"
cp -r "$p" "$d/a.swoomo"
SWOOMO_STATS=1 target/release/swoomo-app --edit "$d/a.swoomo" >"$d/log" 2>&1 & app=$!
x() { docker exec "$BOX" xdotool "$@"; }
sleep 2; w=$(x search --onlyvisible --name Swoomo | tail -1); x windowsize "$w" 1440 900
for _ in $(seq 400); do ! grep -aq "^small copy" "$d/log" || break; sleep .5; done
grep -a "^small copy" "$d/log"; sleep 4
read -r X Y W H < <(python3 scripts/places.py "$d/places" area "Segment 1 of")
count() { grep -ac "^jump" "$d/log" || true; }
tell() {
  grep -a "^jump" "$d/log" | tail -n +$((before + 1)) | python3 -c "
import re, sys
v = [(float(re.search(r'after ([\d.]+)', l)[1]), 'copy' in l) for l in sys.stdin]
t = sorted(a for a, _ in v)
print('$1:', len(t), 'jumps,', sum(a <= 20 for a in t), 'within 20 ms,', t[len(t) // 2], 'ms usually,', t[-1], 'ms at worst,', sum(c for _, c in v), 'from the copy') if t else print('$1: no jumps')"
}
steps=() before=$(count)
for v in $(python3 -c "
import random; random.seed(4)
print(*[$X + 10 + int(random.random() * ($W - 20)) for _ in range($clicks)])"); do
  steps+=(mousemove --window "$w" "$v" $((Y + H / 2)) sleep .05 click 1 sleep .5)
done
x "${steps[@]}"; tell clicks
# Along the ruler. Only steps of more than 0.2 s count, so a short video has none.
sleep 2; before=$(count); steps=(mousemove --window "$w" $((X + 20)) $((Y - 14)) sleep .2 mousedown 1 sleep .3)
for i in $(seq 100); do steps+=(mousemove --window "$w" $((X + 20 + (W - 40) * (i > 50 ? 100 - i : i) / 50)) $((Y - 14)) sleep .035); done
x "${steps[@]}" mouseup 1; sleep .3; tell pulling
[ -z "${LOG:-}" ] || cp "$d/log" "$LOG"

#!/usr/bin/env bash
# Plays a recording of flashes and beeps in the editor on the invisible screen,
# records that, and measures how far sound and picture are apart. The recording
# has cuts, and segments at 2x and 0.75x. The simple desktop has no graphics
# card, so the picture comes later there.
#
# Usage: scripts/editor-sync.sh [x11|gnome]     gnome: with the real card
# With PLAIN=1 nothing is cut. With CARDS=1 there are two title cards between
# the segments, while everything waits. With FILM=1, the recording first becomes
# an MP4, and that is opened like a video of another program. It then waits for
# the small copy, which is there a few seconds after opening.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${IN_BOX:-}" ]; then
  cargo build --release -q -p swoomo-cli -p swoomo-desktop -p sync-check
  IN_BOX=1 exec scripts/${1:-x11}-box.sh "$0"
fi
dir=$(mktemp -d target/sync.XXXX)
trap 'rm -rf "$dir"' EXIT
target/release/sync-check play 24 & player=$!
# The editor keeps small copies and settings there. Yours are left alone.
# The player before it needs your cookie of the sound server.
export HOME=$PWD/$dir/home; mkdir "$HOME"; unset XDG_CONFIG_HOME XDG_CACHE_HOME
sleep 4
target/release/swoomo record --system --seconds 16 --delay 1 --folder "$dir" --name first
wait $player
p=$dir/first.swoomo
if [ -n "${FILM:-}" ]; then
  target/release/swoomo export "$p" "$dir/film.mp4" --plain >/dev/null
  p=$(target/release/swoomo import "$dir/film.mp4" --folder "$dir")
fi
# Recording time: 1.2 to 5.2, 6.3 to 9.2 at double speed, 10.2 to 15.6 slower.
card() { [ -z "${CARDS:-}" ] || echo "{\"start\": $1, \"end\": $1, \"title\": {\"length\": $2, \"background\": [[33, 27, 71], [60, 40, 110]], \"text\": {\"words\": \"Next\", \"comes\": \"fade\", \"width\": 0.8, \"end\": 1}}},"; }
echo '{"schema_version": 2, "auto_zoom": false, "frame": null, "clips": [{"start": 1200000000, "end": 5200000000, "speed": 1},
  '"$(card 5200000000 1130000000)"' {"start": 6300000000, "end": 9200000000, "speed": 2},
  '"$(card 9200000000 770000000)"' {"start": 10200000000, "end": 15600000000, "speed": 0.75}]}' >"$p/project.json"
[ -z "${PLAIN:-}" ] || echo '{"schema_version": 2, "auto_zoom": false, "frame": null}' >"$p/project.json"
SWOOMO_STATS=1 target/release/swoomo-app --edit "$p" > >(tee "$dir/app.log") & editor=$!
sleep 3
[ -z "${FILM:-}" ] || timeout 60 sh -c 'until grep -q "small copy: 100" "$0"; do sleep .3; done' "$dir/app.log"
target/release/swoomo record --system --seconds $((${CARDS:-0} * 2 + 14)) --delay 1 --folder "$dir" --name second & recorder=$!
sleep 2
docker exec "$BOX" xdotool key space
wait $recorder
kill $editor
# The first file already has the delay of its own way to the screen. Only what
# comes on top of that is the editor's.
for n in first second; do
  target/release/swoomo export "$dir/$n.swoomo" "$dir/$n.mp4" --plain >/dev/null
  echo "$n:"; { target/release/sync-check compare "$dir/$n.mp4" || true; } | tee "$dir/$n.txt"
done
python3 - "$dir" <<'P'
import re, sys
def pairs(n):
    m = re.search(r"all pairs: (-?[\d.]+) to (-?[\d.]+)", open(f"{sys.argv[1]}/{n}.txt").read())
    return float(m[1]), float(m[2])
first, second = pairs("first"), pairs("second")
base = sum(first) / 2
low, high = second[0] - base, second[1] - base
ok = max(abs(low), abs(high)) <= 40
print(f"{'PASS' if ok else 'FAIL'}  the editor adds {low:.1f} to {high:.1f} ms (limit 40)")
sys.exit(not ok)
P

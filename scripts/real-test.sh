#!/usr/bin/env bash
# The owner's real screen, speakers and camera. ASK FIRST: for about 75 seconds
# the screen is black and flashes, the speakers beep, and the camera is on.
# Prints times and brightness only, shows no pictures, and deletes them.
#
# 1. A recording of flashes and beeps: screen against sound, camera against
#    screen. 2. The editor plays it with cuts, and is recorded: what it adds.
#
# Usage: OWNER_SAID_YES=1 [CAMERA=0] scripts/real-test.sh [seconds]     (default 40)
# With CAMERA=0 the camera stays off.
set -euo pipefail
if [ -z "${BOX:-}" ] && [ "${OWNER_SAID_YES:-}" != 1 ]; then
  echo "This takes over the screen and films with the real camera. Ask the owner each time, then set OWNER_SAID_YES=1."; exit 1
fi
cd "$(dirname "$0")/.."
seconds=${1:-40}
if [ -z "${BOX:-}" ] && gdbus call --session --dest org.gnome.ScreenSaver --object-path /org/gnome/ScreenSaver --method org.gnome.ScreenSaver.GetActive 2>/dev/null | grep -q true; then
  echo "The screen is locked, so nothing could be measured."; exit 1
fi
if [ -z "${BOX:-}" ] && pactl get-sink-mute @DEFAULT_SINK@ 2>/dev/null | grep -q yes; then
  echo "The speakers are muted, so the beeps would not be recorded."; exit 1
fi
dir=$(mktemp -d target/sync.XXXX)
player=; editor=; camera=(--camera); [ "${CAMERA:-1}" != 0 ] || camera=()
trap 'kill $player $editor 2>/dev/null || true; rm -rf "$dir"' EXIT
[ -z "${SWOOMO_FAKE_CAMERA:-}" ] || export SYNC_FLASH=$PWD/$dir/flash SWOOMO_FAKE_CAMERA="flash:$PWD/$dir/flash"
SYNC_FULL=1 target/release/sync-check play $((seconds + 6)) & player=$!
sleep 4
target/release/swoomo record --system "${camera[@]}" --seconds "$seconds" --folder "$dir" --name first >"$dir/log" 2>&1 || { cat "$dir/log"; exit 1; }
wait $player; player=
cat >"$dir/first.swoomo/project.json" <<'P'
{"schema_version": 3, "auto_zoom": false, "frame": null, "camera": {"views": [{"start": 0, "view": "screen"}]}, "clips": [
 {"start": 1200000000, "end": 5200000000, "speed": 1}, {"start": 6300000000, "end": 9200000000, "speed": 2}, {"start": 10200000000, "end": 15600000000, "speed": 0.75}]}
P
XDG_CACHE_HOME=$PWD/$dir/cache SWOOMO_STATS=play target/release/swoomo-app --edit "$dir/first.swoomo" >"$dir/editor" 2>&1 & editor=$!
sleep 1.5
target/release/swoomo record --system --seconds 14 --folder "$dir" --name second >"$dir/log" 2>&1 || cat "$dir/log"
kill $editor; editor=
echo "Your screen is free again."
target/release/recording-check "$dir/first.swoomo" | grep -E "System|Camera|missed|Missed" || true
echo '{"schema_version": 3, "auto_zoom": false, "frame": null, "camera": {"views": [{"start": 0, "view": "full"}]}}' >"$dir/camera.json"
echo '{"schema_version": 3, "auto_zoom": false, "frame": null, "camera": {"views": [{"start": 0, "view": "screen"}]}}' >"$dir/first.swoomo/project.json"
target/release/swoomo export "$dir/second.swoomo" "$dir/second.mp4" --plain >/dev/null
target/release/swoomo export "$dir/first.swoomo" "$dir/first.mp4" >/dev/null
if [ ${#camera[@]} != 0 ]; then
  cp "$dir/camera.json" "$dir/first.swoomo/project.json"
  target/release/swoomo export "$dir/first.swoomo" "$dir/camera.mp4" >/dev/null
fi
for n in first second; do echo "$n:"; { target/release/sync-check compare "$dir/$n.mp4" || true; } | tee "$dir/$n.txt"; done
failed=0
python3 - "$dir" <<'P' || failed=1
import re, sys
d = sys.argv[1]
def pairs(n):
    m = re.search(r"all pairs: (-?[\d.]+) to (-?[\d.]+)", open(f"{d}/{n}.txt").read())
    return float(m[1]), float(m[2])
a, b = pairs("first"), pairs("second")
base = sum(a) / 2
low, high = b[0] - base, b[1] - base
bad = max(abs(low), abs(high)) > 40
print(f"{'FAIL' if bad else 'PASS'}  the editor adds {low:.1f} to {high:.1f} ms (limit 40)")
sys.exit(bad)
P
[ ${#camera[@]} = 0 ] || python3 scripts/camera-delay.py "$dir/first.mp4" "$dir/camera.mp4" || failed=1
exit $failed

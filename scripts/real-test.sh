#!/usr/bin/env bash
# The owner's real screen, speakers and camera. ASK FIRST: for about 75 seconds
# the screen is black and flashes, the speakers beep, and the camera is on.
# Prints times and brightness only, shows no pictures, and deletes them.
#
# 1. A recording of flashes and beeps: screen against sound, camera against
#    screen. 2. The editor plays it with cuts, and is recorded: what it adds.
#
# Usage: [CAMERA=0] scripts/real-test.sh [seconds]     (default 40)
# With CAMERA=0 the camera stays off.
set -euo pipefail
cd "$(dirname "$0")/.."
seconds=${1:-40}
if [ -z "${BOX:-}" ] && gdbus call --session --dest org.gnome.ScreenSaver --object-path /org/gnome/ScreenSaver --method org.gnome.ScreenSaver.GetActive 2>/dev/null | grep -q true; then
  echo "The screen is locked, so nothing could be measured."; exit 1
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
SWOOMO_STATS=play target/release/swoomo-app --edit "$dir/first.swoomo" >"$dir/editor" 2>&1 & editor=$!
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
python3 - "$dir" <<'P'
import os, re, subprocess, sys
d = sys.argv[1]
def pairs(n):
    m = re.search(r"all pairs: (-?[\d.]+) to (-?[\d.]+)", open(f"{d}/{n}.txt").read())
    return float(m[1]), float(m[2])
def light(n):
    raw = subprocess.run([".deps/sw/bin/ffmpeg", "-nostdin", "-loglevel", "error", "-i", f"{d}/{n}.mp4", "-map", "0:v", "-vf",
                          "scale=64:36:flags=area,format=gray", "-f", "rawvideo", "pipe:1"], stdout=subprocess.PIPE, check=True).stdout
    size = 64 * 36
    return [sum(raw[i:i + size]) / size for i in range(0, len(raw) - size + 1, size)]
a, b = pairs("first"), pairs("second")
base = sum(a) / 2
low, high = b[0] - base, b[1] - base
bad = max(abs(low), abs(high)) > 40
print(f"{'FAIL' if bad else 'PASS'}  the editor adds {low:.1f} to {high:.1f} ms (limit 40)")
if not os.path.exists(f"{d}/camera.mp4"):
    sys.exit(bad)

# Where the light rises half of its way, for one flash or the middle of many.
def rise(v):
    calm = sum(v[:20]) / 20
    top = max(v[20:50])
    half = calm + (top - calm) / 2
    i = next(i for i in range(20, 50) if v[i] >= half)
    return (i - (v[i] - half) / max(v[i] - v[i - 1], 1e-9)) * 1000 / 60, top - calm, max(abs(x - calm) for x in v[:20])
screen, camera = light("first"), light("camera")
step = [y - x for x, y in zip(screen, screen[1:])]
flashes = [i + 1 for i, s in enumerate(step) if s > max(step) * 0.6 and i >= 30 and i + 45 < min(len(screen), len(camera))]
cut = lambda v: [v[i - 30:i + 40] for i in flashes]
middle = lambda all: [sorted(x)[len(x) // 2] for x in zip(*all)]
s, c = rise(middle(cut(screen))), rise(middle(cut(camera)))
print(f"{len(flashes)} flashes. The room gets {c[1]:.1f} of 255 brighter in the camera, and changes by {c[2]:.1f} otherwise")
if c[1] < 3 * c[2]:
    sys.exit("The camera does not see the flashes. Is it covered, or the room too bright?" if c[2] > 0.05 else "The camera's picture is frozen. It is covered or switched off")
each = sorted(rise(x)[0] - s[0] for x in cut(camera))
late = c[0] - s[0]
bad |= abs(late) > 40
print(f"{'FAIL' if abs(late) > 40 else 'PASS'}  the camera is {late:.1f} ms after the screen (limit 40), single flashes {each[len(each) // 10]:.1f} to {each[-1 - len(each) // 10]:.1f} ms")
sys.exit(bad)
P

#!/usr/bin/env bash
# A8. Measures whether a voice that was spoken in the editor fits the picture, on the
# invisible screen. The editor plays a recording of flashes and beeps, and records the
# beeps from the speakers, as if somebody said them. Then the recorded beeps are
# switched off, and the new ones must still fit the flashes. Takes about a minute.
#
# Usage: scripts/voice-sync.sh [x11|gnome]     gnome: with the real card
# KEEP=1 in front keeps the videos in target/.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${IN_BOX:-}" ]; then
  cargo build --release -q -p swoomo-cli -p swoomo-desktop -p sync-check
  IN_BOX=1 exec scripts/${1:-x11}-box.sh "$0"
fi
dir=$(mktemp -d target/sync.XXXX)
editor=; trap 'kill $editor 2>/dev/null || true; [ -n "${KEEP:-}" ] || rm -rf "$dir"' EXIT
# In a box, this is the silent sound server and never a real microphone.
[ -S "${PULSE_SERVER#unix:}" ] || exit 1
target/release/sync-check play 24 & player=$!
export HOME=$PWD/$dir/home SWOOMO_PLACES=$PWD/$dir/places; mkdir "$HOME"; unset XDG_CONFIG_HOME XDG_CACHE_HOME
sleep 4
target/release/swoomo record --system --seconds 16 --delay 1 --folder "$dir" --name first
wait $player
p=$dir/first.swoomo
# What comes out of the speakers is the microphone.
mkdir -p "$HOME/.config/swoomo"
echo '{"microphone_id": "silent.monitor"}' >"$HOME/.config/swoomo/settings.json"
# There are cuts, a faster part and a slower one: the new voice goes on evenly over all of them.
echo '{"schema_version": 2, "auto_zoom": false, "frame": null, "clips": [{"start": 1200000000, "end": 5200000000, "speed": 1},
  {"start": 6300000000, "end": 9200000000, "speed": 1.5}, {"start": 10200000000, "end": 15600000000, "speed": 0.75}]}' >"$p/project.json"
env -u SWOOMO_FAKE_VOICE target/release/swoomo-app --edit "$p" & editor=$!
sleep 3
x() { docker exec "$BOX" xdotool "$@"; }
w=$(x search --onlyvisible --name Swoomo | tail -1)
press() {
  local X Y turns _
  for _ in $(seq 40); do
    read -r X Y turns < <(python3 scripts/places.py "$SWOOMO_PLACES" spot "$1")
    [ "$X $Y" = "0 0" ] || [ "$turns" != 0 ] || break
    sleep .1
  done
  x mousemove --window "$w" "$X" "$Y" sleep .1 click 1 sleep .4
}
press "Sound: settings"; press "Speak afterwards"; press "Play the other sounds for me"; sleep 1; press Record
for _ in $(seq 300); do [ "$(python3 scripts/places.py "$SWOOMO_PLACES" count 'Speak it again')" = 0 ] || break; sleep .1; done
sleep 1; kill $editor; wait $editor 2>/dev/null || true; editor=
# Three videos: with only the old beeps, with only the new ones, and with none. Not
# with --plain, or all of them would have the old beeps.
for n in old new none; do
  python3 - "$p/project.json" $n <<'P'
import json, os, sys
file, what = sys.argv[1:]
if not os.path.exists(file + ".all"):
    os.rename(file, file + ".all")
e = json.load(open(file + ".all"))
assert len(e["takes"]) == 1, "nothing was spoken"
if what != "new":
    e["takes"] = []
if what != "old":
    e.setdefault("rows", {})["system"] = {"hidden": True}
json.dump(e, open(file, "w"))
P
  target/release/swoomo export "$p" "$dir/$n.mp4" >/dev/null
done
# A video without any sound has no track for it.
sound=$(ffprobe -v error -select_streams a -show_entries stream=codec_type -of csv=p=0 "$dir/none.mp4")
[ -z "$sound" ] || { echo "FAIL  something else is heard too"; exit 1; }
for n in old new; do echo "$n:"; { target/release/sync-check compare "$dir/$n.mp4" || true; } | tee "$dir/$n.txt"; done
python3 - "$dir" <<'P'
import re, sys
def beeps(n):
    m = re.search(r"each: (.*)", open(f"{sys.argv[1]}/{n}.txt").read())
    return [int(v) for v in re.findall(r"s ([+-]\d+)", m[1])]
# Each beep beside the same one of the recording. The flash is the same in both.
old, new = beeps("old"), beeps("new")
apart = [o - n for o, n in zip(old, new)]
ok = len(old) == len(new) >= 5 and max(map(abs, apart)) <= 40
print(f"{'PASS' if ok else 'FAIL'}  {len(new)} beeps: the new voice comes {min(apart)} to {max(apart)} ms after the old one (limit 40)")
sys.exit(not ok)
P

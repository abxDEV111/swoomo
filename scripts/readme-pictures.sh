#!/usr/bin/env bash
# Makes the pictures and the demo video of the README with the real app, on an invisible
# desktop. What is recorded is docs/pictures/page.html, a made-up page in a browser without
# any profile. Nothing of this computer gets into them: no names, no windows, no camera.
# Needs `cargo build --release --workspace` first, and Chrome.
#
#   scripts/readme-pictures.sh            all of it, in about five minutes
#   scripts/readme-pictures.sh pictures   only the pictures
#   scripts/readme-pictures.sh video      only the video and the GIF: somebody works in the
#                                         editor, and Swoomo records it
#   scripts/readme-pictures.sh save       saves both again from the last recording
#
# Look at every picture before it goes online.
set -euo pipefail
cd "$(dirname "$0")/.."
out=$PWD/docs/pictures made=$PWD/target/demo
what=${1:-all}
if [ "$what" = save ]; then
  # The recording as it is: no zooms, no frame, no cuts. Only a larger pointer.
  p=$made/editor.swoomo; export HOME=$made; unset XDG_CONFIG_HOME XDG_CACHE_HOME XDG_DATA_HOME
  plain() { python3 - "$p/project.json" "$1" <<'P'
import json, sys
e = {"schema_version": 1, "auto_zoom": False, "zooms": [], "frame": None, "cursor_size": 1.5, "sound": {"microphone": 0.0, "system": 0.0}}
e["click"] = {"kind": "ripple", "color": [255, 122, 69], "size": 1.0, "sound": "none", "volume": 0.0}
s = lambda t: round(t * 1e9)
e["clips"] = [{"start": s(a), "end": s(b), "speed": v} for a, b, v in json.loads(sys.argv[2])]
json.dump(e, open(sys.argv[1], "w"))
P
  }
  read -r end < "$made/end"
  plain "[[0.8, $end, 1]]"
  target/release/swoomo export "$p" "$made/editor.mp4" --size original --fps 60 --quality high --force >/dev/null
  long=$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$made/editor.mp4")
  python3 scripts/demo-music.py "$made/music.wav" "$long"
  ffmpeg -nostdin -v error -y -i "$made/editor.mp4" -i "$made/music.wav" -map 0:v -map 1:a -c:v libx264 -preset slow -crf 23 -pix_fmt yuv420p \
    -c:a aac -b:a 128k -t "$long" -movflags +faststart "$out/demo.mp4"
  # A GIF gets large, so it goes faster.
  plain "[[0.8, $end, 2]]"
  target/release/swoomo export "$p" "$out/demo.gif" --size 720 --fps 10 --quality balanced --force >/dev/null
  ls -la "$out"
  exit
fi
if [ -z "${BOX:-}" ]; then
  mkdir -p "$made"; scripts/gnome-box.sh "$0" "$what"
  [ "$what" = pictures ] || exec "$0" save
  exit
fi
home=$(mktemp -d); browser=; app=
trap 'kill $browser $app 2>/dev/null || true; pkill -f -- "$home" || true; sleep .5; rm -rf "$home"' EXIT
export HOME=$home SWOOMO_PLACES=$home/places; unset XDG_CONFIG_HOME XDG_CACHE_HOME XDG_DATA_HOME
videos=$home/Videos/Swoomo; mkdir -p "$videos" "$home/.config/swoomo"
echo '{"setup_seen":true,"countdown":0,"theme":"dark","look_for_versions":false}' >"$home/.config/swoomo/settings.json"
x() { docker exec "$BOX" xdotool "$@"; }
page() {
  [ -z "$browser" ] || { kill "$browser"; wait "$browser" 2>/dev/null || true; }
  google-chrome --user-data-dir="$home/browser" --no-first-run --disable-sync --disable-background-networking --kiosk "file://$out/page.html#$1" >/dev/null 2>&1 & browser=$!
  sleep "${2:-3.5}"
}
# The pointer goes there like a hand does, slower at both ends, and maybe clicks.
at=(960 1000)
go() {
  python3 - "${at[@]}" "$1" "$2" <<'P' >"$home/way"
import sys
a, b, c, d = map(int, sys.argv[1:])
for i in range(1, 25):
    t = i / 24
    t = t * t * (3 - 2 * t)
    print("mousemove", round(a + (c - a) * t), round(b + (d - b) * t), "sleep 0.022")
P
  # shellcheck disable=SC2046
  x $(cat "$home/way") ${3:+sleep .12 click 1}; at=("$1" "$2")
}
record() { target/release/swoomo record --name "$1" --seconds "${@:2}" >/dev/null & recorder=$!; sleep 1; }
# What a window shows, without the frame that names this computer.
shot() { ffmpeg -nostdin -v error -y -f x11grab -draw_mouse 0 ${3:+-window_id "$3"} -video_size "$2" -i "$DISPLAY${4:-}" -frames:v 1 "$out/$1.png"; }

window() { x search --onlyvisible --name "$1" | tail -1; }
whole() { for _ in $(seq 80); do ! python3 scripts/places.py "$home/places" count "Segment 1 of" 2>/dev/null | grep -qv '^0' || break; sleep .1; done; sleep "$1"; }

if [ "$what" != video ]; then
# Other recordings, for the window with all projects.
n=0
for p in "orders:Find a late order" "stock:What is running low" "overview-light:The light look" "orders-light:Print your labels" "stock-light:Three warehouses"; do
  page "${p%%:*}" $((n == 0 ? 7 : 5)); record "${p#*:}" 3; go $((700 + 90 * n)) $((420 + 40 * n)) click; wait $recorder; n=$((n + 1))
done
page overview 8
x mousemove "${at[@]}"; record "Tour of the dashboard" 19 --mic --keys
{ sleep 1; paplay crates/audio/tests/voice.wav; paplay crates/audio/tests/voice.wav; } & # a voice without anybody's rights
sleep .4; go 1397 22 click; sleep 2.2           # another range
go 520 652; sleep .2; go 440 728 click; sleep 1.6 # an order, which opens at the side
go 1640 344 click; sleep 1; x key ctrl+p; sleep 1.2
go 60 61 click; sleep .8; go 1440 390; sleep 1.6  # back
go 1858 22 click; sleep 1; x key ctrl+shift+e; sleep .6; go 1100 560; wait $recorder

# What a person would add in the editor: everything it has.
project="$videos/Tour of the dashboard.swoomo"
mkdir -p "$project/music"
python3 scripts/demo-music.py "$project/music/1.wav" 24
target/release/swoomo zooms "$project"
python3 - "$project/project.json" <<'P'
import json, sys
file = sys.argv[1]
try:
    e = json.load(open(file))
except FileNotFoundError:
    e = {"schema_version": 1}
s = lambda t: round(t * 1e9)
at = lambda a, b, **more: {"start": s(a), "end": s(b), **more}
box = lambda x, y, w, h: {"x": x / 1920, "y": y / 1080, "width": w / 1920, "height": h / 1080}
middle = lambda x, y, w, h: {"x": (x + w / 2) / 1920, "y": (y + h / 2) / 1080, "width": w / 1920, "height": h / 1080}
orange, blue, green = [255, 122, 69], [79, 140, 255], [53, 196, 141]
card = {"start": 0, "end": 0, "title": {"length": s(2), "background": [[28, 25, 62], [120, 58, 130]], "text": {"words": "Fernwood in 20 seconds", "style": "title", "width": 0.84, "moves": False, "size": 84, "comes": "fade"}}}
e["clips"] = [card, {"start": 0, "end": s(8.9)}, {"start": s(8.9), "end": s(11.6), "speed": 2.0}, {"start": s(11.6), "end": s(19)}]
e["markers"] = [{"t": s(t), "name": n} for t, n in [(1.6, "Range"), (5.7, "An order"), (8.9, "Print"), (12.8, "Channels"), (15.8, "Export")]]
zoom = lambda a, b, level, x, y, **more: at(a, b, level=level, x=x / 1920, y=y / 1080, **more)
e["zooms"] = [zoom(1.5, 4.2, 2.0, 1400, 200, auto=True), zoom(5.4, 8.7, 1.9, 480, 780), zoom(9.0, 11.4, 1.8, 1640, 330, auto=True), zoom(12.8, 15.3, 1.7, 1300, 360), zoom(15.6, 17.8, 1.5, 1800, 100, auto=True)]
e["items"] = [
    at(0, 19, kind="blur", blocks=16, **box(738, 614, 84, 432)),
    at(13.0, 15.2, kind="highlight", dim=0.62, corners=10, **box(1060, 143, 419, 400)),
    at(2.5, 4.4, kind="magnify", x=1130 / 1920, y=95 / 1080, size=0.32, level=2.0),
]
e["notes"] = [
    at(6.4, 8.7, kind="text", words="Totals stay private", style="label", size=25, color=[255] * 3, x=500 / 1920, y=872 / 1080),
    at(6.5, 8.7, kind="arrow", color=orange, line=5, bend=-0.22, **middle(640, 866, 96, -44)),
    at(6.6, 8.7, kind="box", color=orange, line=4, corners=8, **middle(200, 717, 520, 24)),
    at(6.7, 8.7, kind="number", number=1, color=orange, size=24, x=202 / 1920, y=706 / 1080),
    at(13.4, 15.2, kind="circle", color=green, line=5, **middle(1254, 295, 222, 26)),
    at(13.6, 15.2, kind="text", words="41% come from the web shop", style="accent", size=34, color=orange, x=1270 / 1920, y=500 / 1080),
    at(16.4, 18.7, kind="text", words="One click, and it is done", style="label", size=44, color=[255] * 3, moves=False, x=0.5, y=0.13),
]
e["click"] = {"kind": "ripple", "color": orange, "size": 1.0, "sound": "soft", "volume": 0.5}
e["cursor_size"] = 1.6
e["music"] = {"file": "1.wav", "name": "Soft morning", "volume": 0.4, "quieter": True, "fades": True}
json.dump(e, open(file, "w"))
P

# The bar over the page.
rm -f "$home"/places*; target/release/swoomo-app & app=$!; sleep 3
shot bar 1120x720 "" +400,360
kill $app; wait $app 2>/dev/null || true

target/release/swoomo-app --projects & app=$!; sleep 3.5
w=$(window "Projects - Swoomo"); shot projects "$(x getwindowgeometry "$w" | sed -n 's/.*Geometry: //p')" "$w"
kill $app; wait $app 2>/dev/null || true

target/release/swoomo-app --edit "$videos/Tour of the dashboard.swoomo" & app=$!
whole 5
w=$(window "Tour of the dashboard - Swoomo")
size=$(x getwindowgeometry "$w" | sed -n 's/.*Geometry: //p')
X=$(python3 scripts/places.py "$home/places" second 9.8 19.65); Y=$(python3 scripts/places.py "$home/places" area "Marker An order" | cut -d" " -f2); x mousemove --window "$w" "$X" $((Y + 9)) sleep .2 click 1; sleep 1.5
x mousemove --window "$w" 1000 5; sleep 1
shot editor "$size" "$w"
cp "$home/places" target/pictures.places

kill $app; wait $app 2>/dev/null || true
[ "$what" = all ] || exit 0
fi

# The video. First a calm recording, in which something happens for each effect.
rm -f "$home"/places*
page overview 8
at=(1000 560); x mousemove "${at[@]}"; record "How we send an order" 19
sleep 1; go 1397 22 click; sleep 1.9                       # for the zoom
for p in "380 330" "700 250" "1290 330" "1330 400"; do go $p; sleep .3; done # for the glass
go 440 728 click; sleep 3.6                                # for the blur, the shapes and the text
go 60 61 click; sleep .6; go 1858 22 click; wait $recorder
kill $browser; wait $browser 2>/dev/null || true; browser=
project="$videos/How we send an order.swoomo"
echo '{"schema_version":1,"auto_zoom":false,"zooms":[],"cursor_size":1.6}' >"$project/project.json"

# Then somebody adds the effects, while Swoomo records the editor. Only the part below
# the frame of the window, which has the name of this computer.
target/release/swoomo-app --edit "$project" & app=$!
whole 6
w=$(window "How we send an order - Swoomo"); size=$(x getwindowgeometry "$w" | sed -n 's/.*Geometry: //p')
top=$((1080 - ${size#*x}))
P() { python3 scripts/places.py "$home/places" "$@"; }
spot() { P spot "$@" | { read -r a b _; [ "$a$b" != 00 ] || echo "WRONG there is no $1" >&2; echo "$a $((top + b))"; }; }
tap() { go $(spot "$@") click; }
drag() { # from x, from y, to x, to y
  go "$1" "$2"; local s=() i
  for i in $(seq 20); do s+=(mousemove $(($1 + ($3 - $1) * i / 20)) $(($2 + ($4 - $2) * i / 20)) sleep .025); done
  x sleep .1 mousedown 1 sleep .1 "${s[@]}" sleep .15 mouseup 1; at=("$3" "$4"); sleep .35
}
# Waits until the video in the editor is there.
until_() { python3 - "$home/places" "$1" <<'P'
import re, sys, time
for _ in range(400):
    m = re.search(r"\t(\d+):(\d+\.\d) of ", open(sys.argv[1]).read())
    if m and int(m[1]) * 60 + float(m[2]) >= float(sys.argv[2]):
        sys.exit()
    time.sleep(0.04)
print("WRONG the video never came to", sys.argv[2], file=sys.stderr)
P
}
# Where a pixel of the recording is in the editor. It moves whenever there is a new row.
# The mask tells how much of the picture is the recording, once it is saved.
measure() { frame=$(python3 - "$project/project.json" $(P area "The chosen part of the picture") $(P picture 0 0) $(P picture 1 1) <<'P'
import json, sys
file, *n = sys.argv[1:]
_, _, w, h, x0, y0, x1, y1 = map(int, n)
i = json.load(open(file))["items"][-1]
print(w / i["width"] / (x1 - x0), h / i["height"] / (y1 - y0))
P
); }
there() { local a; a=($(P picture $(python3 -c "import sys; x, y, a, b = map(float, sys.argv[1:]); print(.5 + (x / 1920 - .5) * a, .5 + (y / 1080 - .5) * b)" "$1" "$2" $frame))); echo "${a[0]} $((top + a[1]))"; }
second() { P second "$1" 19; }

at=(900 $((top + 700))); x mousemove "${at[@]}"
record "The editor" 100 --area "0,$top,${size%x*},$((${size#*x} / 2 * 2))"; begun=$(date +%s.%N)
sleep .8; tap Play
until_ 1.2; tap Zoom
until_ 4.7; tap Magnify; sleep .7
drag $(spot "Edge of the magnifying glass" last) $(spot "Edge of the magnifying glass" last | awk '{print $1 + 30, $2 + 30}'); sleep .4
tap Play; until_ 10.6
tap Blur; sleep .9
measure
drag $(spot "Edge of the chosen part") $(there 738 614); drag $(spot "Edge of the chosen part" last) $(there 822 1046)
h=$(spot "End of highlight, mask or glass 2" | cut -d' ' -f2)
drag $(spot "Start of highlight, mask or glass 2") "$(second 0)" "$h"; drag $(spot "End of highlight, mask or glass 2") "$(second 19)" "$h"
tap Shapes; sleep .3; tap Box; sleep .5
drag $(spot "The chosen text or shape") $(there 460 729)
drag $(spot "Corner of the text or shape") $(there 200 710); drag $(spot "Corner of the text or shape" last) $(there 722 748)
tap Shapes; sleep .3; tap Arrow; sleep .5
drag $(spot "Start of the line") $(there 560 900); drag $(spot "End of the line") $(there 730 820)
tap Text; sleep .5; x type --delay 60 "Totals stay private"; sleep .4; x key Escape; sleep .2
drag $(spot "The chosen text or shape") $(there 440 938)
# All of it, from the start.
go 900 $((top + 620)); x key Escape Home; sleep .9; tap Play; go 1100 $((top + 620)); until_ 14.4; tap Pause; sleep 1.2
python3 -c "import time; print(round(time.time() - $begun, 1))" >"$made/end"
cp "$home/places" target/demo.places; cp "$project/project.json" "$made/edited.json"
target/release/swoomo stop; wait $recorder || true
kill $app; wait $app 2>/dev/null || true
rm -rf "$made/editor.swoomo"; cp -r "$videos/The editor.swoomo" "$made/editor.swoomo"

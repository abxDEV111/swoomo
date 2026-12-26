#!/usr/bin/env bash
# Uses the editor like a person does, with a made-up pointer and keyboard on
# invisible desktops: a simple one, and GNOME's window manager with the
# graphics card. What counts is what the editor saves in project.json.
# The simple one has a usual window and dark colours, GNOME the smallest window
# and light ones. SWAP=1 is the other way round.
# Needs `cargo build --release --workspace` first, and xclip. Takes about five minutes.
# scripts/test-editor.sh x11-zooms gnome-zooms runs only these parts.
# With `taskset -c 0,1` in front, it is a slow computer: other mistakes show up.
# AT_ONCE=2 in front runs fewer parts at once, which keeps a laptop cooler.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${BOX:-}" ]; then
  logs=target/editor; mkdir -p $logs
  jobs=("$@"); failed=0
  if [ $# = 0 ]; then
    for part in tools camera zooms items glass keys notes shapes titles several design settings looks sound music speak voices fast film keyboard; do jobs+=(x11-$part gnome-$part); done
    jobs+=(x11-screen x11-small x11-notebook x11-middle x11-tall x11-large)
  fi
  for j in "${jobs[@]}"; do
    # With more at once, this laptop gets too slow for the parts that measure time.
    while [ "$(jobs -rp | wc -l)" -ge "${AT_ONCE:-6}" ]; do wait -n || true; done
    case $j in *-middle|*-tall) screen=2000x2050 scale=1 ;; *-large) screen=3860x2220 scale=2 ;; *-screen) screen=1024x600 scale=1 ;; *) screen=1920x1080 scale=1 ;; esac
    SCREEN=$screen WINIT_X11_SCALE_FACTOR=$scale scripts/"${j%-*}"-box.sh "$0" "${j%-*}" "${j#*-}" >"$logs/$j.log" 2>&1 &
  done
  wait
  for j in "${jobs[@]}"; do
    echo "$j: $(grep -c '^ok' "$logs/$j.log") passed"
    ! grep '^WRONG' "$logs/$j.log" || failed=1
    tail -1 "$logs/$j.log" | grep -q '^finished$' || { echo "$j has failed, see $logs/$j.log"; failed=1; }
  done
  exit $failed
fi

look=$1 part=$2
small=0; [ "$look" != gnome ] || small=1; [ -z "${SWAP:-}" ] || small=$((1 - small))
if [ $small = 1 ]; then W=720 H=480 theme=light; else W=1280 H=860 theme=dark; fi
app= bar=; home=$(mktemp -d); trap 'kill $app $bar 2>/dev/null; rm -rf "$home"' EXIT
export HOME=$home SWOOMO_PLACES=$home/places; unset XDG_CONFIG_HOME XDG_CACHE_HOME XDG_DATA_HOME
# U1. The editor opens as large as the screen allows, but here the size counts.
[ $part = screen ] || export SWOOMO_WINDOW=usual
settings=$home/.config/swoomo/settings.json
mkdir -p "${settings%/*}"; echo "{\"theme\":\"$theme\"}" >"$settings"

wrong=0
is() { if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "WRONG $1: $2 instead of $3"; wrong=1; fi; }
# Waits until project.json says so: what, an expression for `get`, its value.
saved() {
  local v
  for _ in $(seq 12); do v=$(get "$2"); [ "$v" != "$3" ] || break; done
  is "$1" "$v" "$3"
}
x() { docker exec "$BOX" xdotool "$@"; }
# The simple desktop also gives pictures, to look at afterwards.
shot() { if [ "$look" = x11 ]; then ffmpeg -v error -y -f x11grab -video_size "${SCREEN:-1920x1080}" -i "$DISPLAY" -frames:v 1 "target/editor/$1.png" 2>/dev/null || true; fi; }

# The names and places of all controls. The numbers count from the window's corner.
places() { python3 scripts/places.py "$home/places" "$@"; }
area() { places area "$@"; }
count() { places count "$1"; }
# Where a second of a video of this length stands.
s() { places second "$1" "$2"; }
# Where the middle of a control is. The wheel turns until it can be seen. One
# that has just been asked for may need a moment to appear.
spot() {
  local X Y turns
  for _ in $(seq 12); do
    read -r X Y turns < <(places spot "$@")
    [ "$X $Y" != "0 0" ] || { sleep .1; continue; }
    [ "$turns" != 0 ] || break
    x mousemove --window "$w" "$X" "$Y" sleep .05 click --repeat "${turns#-}" --delay 20 "$([ "$turns" -gt 0 ] && echo 5 || echo 4)" sleep .3
  done
  [ "$X $Y" != "0 0" ] || echo "WRONG there is no \"$1\" now" >&2
  echo "$X" "$Y"
}
high() { spot "$1" | cut -d' ' -f2; }

# One command for a whole movement: starting many is slow and uneven.
at() { x mousemove --window "$w" "$1" "$2" sleep .1; }
click() { x mousemove --window "$w" "$1" "$2" sleep .1 click 1 sleep "${3:-.2}"; }
press() { click $(spot "$@"); }
pull() { # from x, from y, to x, to y
  local steps=() i
  for i in 1 2 3 4 5 6 7 8; do steps+=(mousemove --window "$w" $(($1 + ($3 - $1) * i / 8)) $(($2 + ($4 - $2) * i / 8)) sleep .04); done
  x mousemove --window "$w" "$1" "$2" sleep .1 mousedown 1 sleep .2 "${steps[@]}" sleep .1 mouseup 1 sleep .3
}
# Pulls a control by some pixels, or to a place.
by() { local a; a=($(spot "$1" "${4:-first}")); pull "${a[@]}" $((a[0] + $2)) $((a[1] + $3)); }
to() { local a; a=($(spot "$1" "${4:-first}")); pull "${a[@]}" "$2" "$3"; }
key() { x key --delay 100 "$@"; sleep .18; }
# Presses a key many times.
often() { x key --delay 25 $(printf "$2 %.0s" $(seq "$1")); sleep .4; }
# A click while Ctrl or Shift is held.
with() { x keydown "$1" mousemove --window "$w" $(spot "$2") sleep .1 click 1 sleep .1 keyup "$1" sleep .2; }
# The eye and the lock of a row. A small window has them in a menu.
change() { # what, row
  if [ $small = 1 ]; then press "$2: row"; press "$1"; key Escape; else press "$1: $2"; fi
}
# In the smallest window some tools are in a menu.
tool() { [ "$(count "$1\$")" != 0 ] || { press "More tools"; sleep .2; }; press "$1"; }
crop() { tool Crop; }
# There, their menu is a part of that menu.
shapes() { if [ "$(count 'Shapes$')" != 0 ]; then press Shapes; else press "More tools"; fi; }
# Prints something from project.json, once it is saved. Times are in seconds.
get() { sleep .35; python3 - "$p" "$1" <<'P'
import json, sys, os
f = sys.argv[1] + "/project.json"
e = json.load(open(f)) if os.path.exists(f) else {"clips": [], "markers": [], "crop": None}
c = [(round(c["start"] / 1e9, 1), round(c["end"] / 1e9, 1), c["speed"]) for c in e["clips"]]
m = [(round(m["t"] / 1e9, 1), m["name"]) for m in e["markers"]]
cam = e.get("camera", {})
v = [(round(i["start"] / 1e9, 1), i["view"]) for i in cam.get("parts", [])]
z = None if e.get("zooms") is None else [(round(i["start"] / 1e9, 1), round(i["end"] / 1e9, 1)) for i in e["zooms"]]
Z = e.get("zooms") or []
at = lambda n: tuple(round(cam["parts"][n][k], 2) for k in ("x", "y", "size"))
I = e.get("items", [])
box = lambda n: tuple(round(I[n][k], 2) for k in ("x", "y", "width", "height"))
time = lambda n: (round(I[n]["start"] / 1e9, 1), round(I[n]["end"] / 1e9, 1))
row = lambda n: e.get("rows", {}).get(n, {})
N = e.get("notes", [])
put = lambda n: tuple(round(N[n][k], 3) for k in ("x", "y", "width", "height"))
when = lambda n: (round(N[n]["start"] / 1e9, 1), round(N[n]["end"] / 1e9, 1))
T = [i["title"] for i in e["clips"] if i.get("title")]
F = e.get("frame") or {}
S = e.get("sound", {})
M, C = e.get("music") or {}, e.get("click", {})
ends = [None if M.get(k) is None else round(M[k] / 1e9, 1) for k in ("start", "end")]
K, P = e.get("keys", {}), e.get("pressed", {})
long = [round(i["length"] / 1e9, 1) for i in T]
V = e.get("takes", [])
used = [round((v["to"] - v["from"]) / 1e9, 1) for v in V]
first = [round(v["pieces"][0]["start"] / 1e9 + v["from"] / 1e9, 1) for v in V]
try:
    print(eval(sys.argv[2]))
except (IndexError, KeyError):
    print("not there")
P
}
# The same from the settings of the app.
setting() { sleep .35; python3 -c "import json; print(json.load(open('$settings')).get('$1'))"; }
# How loud the made-up speakers are for two thirds of a second, after one.
loud() {
  timeout 4 parec -d silent.monitor --rate=48000 --channels=1 --format=s16le --latency-msec=50 2>/dev/null | python3 -c '
import array, math, sys
a = array.array("h", sys.stdin.buffer.read(90000))[-30000:]
print(round(math.sqrt(sum(v * v for v in a) / max(1, len(a)))))' || true
}
# Where the white line is, in seconds.
now() { places area '0:' >/dev/null; python3 - "$home/places" <<'P'
import re, sys
for l in open(sys.argv[1]):
    t = re.match(r"(\d+):(\d\d\.\d) of ", l.split("\t")[6])
    if t:
        print(int(t[1]) * 60 + float(t[2]))
        break
P
}

if [[ $part = camera || $part = small || $part = notebook || $part = middle || $part = tall || $part = large ]]; then what=(--camera --mic --keys --seconds 8); elif [ $part = sound ] || [ $part = music ] || [ $part = speak ] || [ $part = voices ]; then what=(--mic --seconds 12); elif [ $part = keys ]; then what=(--keys --seconds 12); else what=(--seconds 12); fi
p=$home/demo.swoomo film=$home/films/demo.mp4
if [ $part = film ]; then
  # R17. From another program: white, and black after 6 s. Only its first picture
  # is a whole one.
  mkdir "${film%/*}"
  ffmpeg -nostdin -v error -y -f lavfi -i "color=white:s=640x360:r=30:d=6[a];color=black:s=640x360:r=30:d=6[b];[a][b]concat" -f lavfi -i "sine=440:d=12" \
    -c:v libx264 -preset veryfast -x264-params keyint=1000:scenecut=0:bframes=3 -c:a aac "$film"
  target/release/swoomo import "$film" --folder "$home" >"$home/log" 2>&1
else
  target/release/swoomo record --fake --system "${what[@]}" --name demo --folder "$home" >"$home/log" 2>&1
fi
open() {
  rm -f "$home/places"
  target/release/swoomo-app --edit "$p" >>"$home/log" 2>&1 & app=$!
  for _ in $(seq 60); do
    w=$(x search --onlyvisible --name Swoomo 2>/dev/null | tail -1) || true
    [ -z "$w" ] || [ ! -s "$home/places" ] || [ "$(count 'Segment 1 of')" = 0 ] || break
    sleep .1
  done
  if [ $part = screen ]; then sleep .8; else size $W $H; fi
  x windowfocus --sync "$w" 2>/dev/null || true
}
# U2. Whether a place of the window is light or dark.
tint() {
  local X Y
  eval "$(x mousemove --window "$w" 0 0 sleep .1 getmouselocation --shell | grep -E '^(X|Y)=')"
  ffmpeg -nostdin -v error -f x11grab -video_size 2x2 -i "$DISPLAY+$((X + $1)),$((Y + $2))" -frames:v 1 -f rawvideo -pix_fmt gray - 2>/dev/null |
    od -An -tu1 -N1 | awk '{ print ($1 < 60 ? "dark" : $1 > 190 ? "light" : $1) }'
}
other=$([ $theme = dark ] && echo light || echo dark)
if [ $part = settings ] || [ $part = looks ] || [ $part = music ]; then
  # The program of the desktop that knows its theme and chooses folders.
  portal() { target/release/test-portal "$@"; }
  mkdir -p "$home/My videos" "$home/Videos/Swoomo"
  echo '{"theme":"system","setup_seen":true,"countdown":0}' >"$settings"
  portal $theme >"$home/portal" 2>&1 & sleep .4
fi
size() { x windowsize "$w" "$1" "$2"; sleep .8; }
open

video="Segment 1 of" zoom="Zooms. Click" camera="Camera part 1 from"
if [ $part = tools ]; then
row=$(high "$video")
click "$(s 4 12.02)" $row; key c
click "$(s 8 12.02)" $row; key c
saved "two cuts give three segments" 'len(c), [round(i[1]) for i in c]' "(3, [4, 8, 12])"
click "$(s 6 12.02)" $row; key Delete
saved "Delete takes out the middle one" '[(round(i[0]), round(i[1])) for i in c]' "[(0, 4), (8, 12)]"
shot 1-deleted
key ctrl+z; saved "undo" 'len(c)' 3
key ctrl+shift+z; saved "redo" 'len(c)' 2
press "4.0 s was cut out here"; saved "a click on what was cut brings it back" 'len(c)' 3
key ctrl+z; saved "and undo takes it out again" 'len(c)' 2

# One tool cuts, and only at the white line.
a=$(s 2 8.02); key s; click "$a" $row; saved "a click never cuts, also not after S" 'len(c)' 2
press Cut; saved "the button cuts where the white line is" 'len(c), round(c[0][1])' "(3, 2)"
key Escape ctrl+z

# The end of the first segment, one second to the left. The rest moves up.
second=$(($(s 1 8.02) - $(s 0 8.02)))
by "End of segment 1" -$second 0
saved "an end can be pulled" 'round(c[0][1]), round(c[1][0])' "(3, 8)"
key ctrl+z; saved "one pull is one step" 'round(c[0][1])' 4
by "Start of segment 2" $((-2 * second)) 0
saved "a start can be pulled back out" 'round(c[0][1]), round(c[1][0])' "(4, 6)"
key ctrl+z

click "$(s 6 8.02)" $row; key bracketright bracketright bracketright
saved "keys change the speed of the chosen segment" '[i[2] for i in c]' "[1.0, 2.0]"
shot 3-speed
key ctrl+z ctrl+z ctrl+z

key Home; key Right Right; key m
saved "a marker at the white line" 'm' "[(2.0, '')]"
by "Marker at 0:02.0" $second 0
saved "a marker can be moved" '[round(i[0]) for i in m]' "[3]"
press "Name, if you like"; x type --delay 40 intro; sleep .2; shot 4-marker
saved "a marker can be named" 'm[0][1]' "intro"
# A click on the ruler, beside the marker.
click "$(s 7 8.02)" "$(high "Marker intro at")"; key Down
key Home Down Down c; saved "the arrow keys go past a zoom to the marker, and C cuts there" 'c[0][1] == m[0][0]' True
key ctrl+z
press "Marker intro at"; key x; saved "a marker can be deleted" 'm' "[]"
x key --delay 1 End Home Right Right Right Left; sleep .4; is "very fast keys count one by one" "$(now)" 2.0

crop; sleep .4; shot 5-crop
middle=($(places picture .5 .5))
to "Edge of the crop" "${middle[@]}" last; shot 6-crop; key Return
saved "a corner crops the picture" '[round(e["crop"][k], 1) for k in ("x", "y", "width", "height")]' "[0.0, 0.0, 0.5, 0.5]"
shot 7-cropped
key ctrl+z; saved "undo the crop" 'e["crop"]' None
crop; sleep .4; to "Edge of the crop" "${middle[@]}" last; key Escape; saved "Esc leaves the crop as it was" 'e["crop"]' None

# A long pull on a slider is one step.
before=$(get 'e["frame"]["padding"]'); key Escape; press "Background: settings"; by Margin 40 0
is "a slider changes" "$([ "$(get 'e["frame"]["padding"]')" != "$before" ] && echo yes)" yes
key ctrl+z; saved "one pull on a slider is one step" 'e["frame"]["padding"]' "$before"

key plus plus plus plus; key End; shot 8-close
a=($(spot "$zoom")); click "${a[0]}" $row; key c; saved "cutting works when the timeline is close" 'len(c)' 3
key ctrl+z; key f

# Undo everything that is left: back to the untouched recording.
often 40 ctrl+z
saved "all of it can be undone" 'c, m, e["crop"]' "([], [], None)"
often 60 ctrl+shift+z
saved "and done again, with the last cut" 'len(c)' 3
key Home space; sleep 1; key space

# The wheel moves along the timeline, and with Ctrl it comes closer there.
key Home; at "${a[0]}" $row
x keydown ctrl; for _ in 1 2 3 4 5; do x click 4; sleep .05; done; x keyup ctrl; sleep .4; shot 9-wheel
is "Ctrl and the wheel show it closer" "$(count 'Move along the timeline')" 1
x click 5; x click 5; sleep .4; key f
is "F shows all of it again" "$(count 'Move along the timeline')" 0

press "Clicks: settings"; sleep .3; shot 10-clicks
# Another size in the middle of it changes nothing.
size 900 600; shot 11-other-size
key Home Right; key m; saved "another size of the window works too" '1.0 in [i[0] for i in m]' True
kill -0 $app && is "it still runs" yes yes
target/release/swoomo export --size 720 --fps 30 "$p" "$home/out.mp4" >"$home/export" 2>&1 || tail -2 "$home/export"
is "the video is as long as the segments" "$(ffmpeg -i "$home/out.mp4" 2>&1 | grep -o 'Duration: [0-9:.]*' | python3 -c "
t = input().split()[1].split(':'); print(round(float(t[1]) * 60 + float(t[2])))")" "$(get 'round(sum((i[1] - i[0]) / i[2] for i in c))')"

elif [ $part = zooms ]; then
# Z2, Z3, Z4. The automatic zooms go from 0 to 2.9, 5.9, 10 and 12 s.
row=$(high "$video") zooms=$(high "$zoom") second=$(($(s 1 12.02) - $(s 0 12.02)))
z() { s "$1" 12.02; }
click "$(z 7)" $row; key Home; shot 20-zooms
press "Zoom 2 from"; shot 21-zoom; key Escape
saved "looking at a zoom changes nothing" 'z' None
press "Zoom 2 from"; key x
saved "X deletes a zoom, and the others stay" '[round(i[0], 0) for i in z], [round(i[1], 0) for i in z]' "([0.0, 6.0, 10.0], [3.0, 10.0, 12.0])"
click "$(z 4)" $zooms; shot 22-new
saved "a click on a free place adds one" '[(i[0] > 3, i[1] < 6, Z[1]["level"], Z[1]["stay"]) for i in z][1], len(z)' "((True, True, 2.0, False), 4)"
key Escape
# Where it ends depends on the clicks, so it goes to 5.0 s from there.
to "End of zoom 2" $(($(z 5) - 4)) $zooms
saved "an end can be pulled" '4.9 <= z[1][1] <= 5.1' True
before=$(get 'round(z[1][1] - z[1][0], 1)'); pull "$(z 4.3)" $zooms "$(z 3.9)" $zooms
saved "a zoom can be moved" "abs(z[1][1] - z[1][0] - $before) < 0.11, 4.4 < z[1][1] < 4.8" "(True, True)"
press "Zoom 2 from"; press "Stay at a spot"; sleep .3; shot 23-stay
saved "it can stay at a spot" 'Z[1]["stay"], len(z)' "(True, 4)"
before=$(get '(Z[1]["x"], Z[1]["y"])')
# Outside of the frame, which is in the lower half.
spot=($(places picture .305 .25)); click "${spot[@]}"; shot 24-spot
is "the spot is chosen in the picture" "$([ "$(get '(Z[1]["x"], Z[1]["y"])')" != "$before" ] && echo yes)" yes
to "Corner of what this zoom shows" "${spot[@]}" last
saved "a corner of the frame changes the size" '3.5 < Z[1]["level"] < 4.5' True
key ctrl+z
press "Jump in at once"
saved "it can jump in at once" 'Z[1]["at_once"], Z[1]["level"]' "(True, 2.0)"
key Escape; shot 25-zoomed
key ctrl+z ctrl+z ctrl+z; saved "undo" 'Z[1]["stay"]' False
key Escape End; key z; saved "Z does not add one where one is" 'len(z)' 4
press "Zoom 3 from"; key x; key Home Right Right Right Right Right Right Right; key z; shot 26-key
saved "Z zooms in at the white line" 'len(z), z[2][0] < 7 < z[2][1]' "(4, True)"
key Escape
# Cuts before it leave it at its moment.
before=$(get 'z')
click "$(z 1)" $row; key c; click "$(z 2)" $row; key c; click "$(z 1.5)" $row; key x
saved "cuts leave the zooms at their moments" 'z, len(c)' "($before, 2)"
shot 27-cut
often 25 ctrl+z
saved "all of it can be undone too" 'z, c' "(None, [])"
often 25 ctrl+shift+z
saved "and done again" 'z, len(c)' "($before, 2)"
press "Zoom: settings"; sleep .3; shot 28-panel
is "the settings know that zooms were changed" "$(count 'You changed the zooms')" 1
key Home space; sleep 2; key space; kill -0 $app && is "it still runs with zooms" yes yes

elif [ $part = items ]; then
# E9, E10. At 4 s nothing is zoomed.
row=$(high "$video") second=$(($(s 1 12.02) - $(s 0 12.02))) part="The chosen part of the picture" edge="Edge of the chosen part"
z() { s "$1" 12.02; }
there() { [ "$(count '.*Highlight & blur')" != 0 ] && echo yes || echo no; }
is "without one there is no row for them" "$(there)" no
click "$(z 4)" $row; key Escape; tool Highlight; sleep .3; shot 90-highlight
saved "a highlight is all there at the white line" 'len(I), I[0]["kind"], 3.6 < time(0)[0] < 3.9, round(time(0)[1] - time(0)[0], 1)' "(1, 'highlight', True, 3.0)"
is "it has a row now, and its settings show" "$(there), $(count 'Dim the rest')" "yes, 1"
before=$(get 'box(0)'); by "$part" 40 -30
saved "it can be moved in the picture" "box(0)[0] > $before[0], box(0)[1] < $before[1], box(0)[2:] == $before[2:]" "(True, True, True)"
before=$(get 'box(0)'); by "$edge" 30 20 last
saved "a corner changes its size" "box(0)[:2] == $before[:2], box(0)[2] > $before[2], box(0)[3] > $before[3]" "(True, True, True)"
key ctrl+z; saved "one pull is one step" "box(0) == $before" True
press Circle; saved "a circle is round" 'I[0]["form"], abs(I[0]["width"] * 16 - I[0]["height"] * 9) < .01' "('circle', True)"
by "$edge" -25 -5 last; saved "and stays round" 'abs(I[0]["width"] * 16 - I[0]["height"] * 9) < .01' True; shot 91-circle
press "Follows the mouse"; before=$(get 'box(0)'); by "$edge" 30 30 last; shot 92-follows
saved "with the mouse it can still be made larger" "I[0]['follow'], box(0)[2] > $before[2]" "(True, True)"
by "Dim the rest" -70 0; saved "the rest can stay lighter" 'I[0]["dim"] < .2' True
press "At once"; saved "it can come at once" 'I[0]["comes"]' at_once

# Its time.
by "End of highlight, mask or glass 1" $second 0
saved "an end can be pulled" 'round(time(0)[1] - time(0)[0])' 4
before=$(get 'time(0)[0]'); by "Highlight 1 from" -$second 0
saved "it can be moved in time" "round($before - time(0)[0]), round(time(0)[1] - time(0)[0])" "(1, 4)"

# A mask at the same time stands below it.
click "$(z 4)" $row; key Escape b; sleep .3; shot 93-blur
saved "B hides a part from the white line on" 'len(I), I[1]["kind"], 3.9 <= time(1)[0] <= 4.1' "(2, 'blur', True)"
is "for passwords it advises Cover" "$(count 'For passwords use Cover')" 1
is "two at the same time stand in two lines" "$(($(area "Blur 2 from" | cut -d' ' -f2) - $(area "Highlight 1 from" | cut -d' ' -f2)))" 30
press Pixels; saved "Pixels" 'I[1]["kind"]' pixels; sleep .3; shot 94-pixels
press Cover; press "Colour of the cover 6"; saved "Cover in another colour" 'I[1]["kind"], I[1]["color"]' "('cover', [255, 255, 255])"
sleep .4; is "the cover shows in the picture" "$(tint $(spot "$part"))" light
press "Colour of the cover 7"; sleep .5; is "in the colour that was chosen" "$(tint $(spot "$part"))" dark; shot 95-cover

# A cut leaves them at their moments, and a hidden row says what it means.
before=$(get 'I'); key Escape; click "$(z 1)" $row; key c; click "$(z 2)" $row; key c; click "$(z 1.5)" $row; key x
saved "cuts leave them at their moments" "I == $before, len(c)" "(True, 2)"
key ctrl+z ctrl+z ctrl+z Escape
if [ $small = 1 ]; then press "Highlight & blur: row"; press Hide; key Escape; else press "Hide: Highlight & blur"; fi
saved "their row can be hidden" 'row("items")["hidden"]' True
press Export; sleep .6; shot 96-export
is "the export warns that nothing is covered" "$(count 'What your masks cover will be visible')" 1
key Escape ctrl+z

press "Highlight 1 from"; with ctrl "Cover 2 from"; is "both can be chosen" "$(count '2 highlights, masks or glasses')" 1
key x; saved "and deleted together" 'I' "[]"
sleep .2; is "then the row goes too" "$(there)" no
key ctrl+z; saved "undo brings them back" 'len(I)' 2
key h; saved "H highlights as well" 'len(I), I[2]["kind"]' "(3, 'highlight')"
key Home space; sleep 5; key space; kill -0 $app && is "it still runs with them" yes yes
often 40 ctrl+z; saved "all of it can be undone" 'I, c' "([], [])"

elif [ $part = glass ]; then
# Z5. At 4 s nothing is zoomed.
row=$(high "$video") second=$(($(s 1 12.02) - $(s 0 12.02))) glass="The magnifying glass" edge="Edge of the magnifying glass"
z() { s "$1" 12.02; }
where='(round(I[0]["x"], 2), round(I[0]["y"], 2), round(I[0]["size"], 2))'
twice() { area 0: >/dev/null; grep -c '2×$' "$home/places.texts" || true; }
click "$(z 4)" $row; key Escape; sleep .2; before=$(twice); tool Magnify; sleep .3; shot 97-glass
saved "a glass is all there at the white line" 'len(I), I[0]["kind"], 3.6 < time(0)[0] < 3.9, round(time(0)[1] - time(0)[0], 1)' "(1, 'magnify', True, 3.0)"
saved "it goes along with the mouse, and grows" 'I[0]["follow"], I[0]["comes"], I[0]["level"], round(I[0]["size"], 2)' "(True, 'grow', 2.0, 0.3)"
is "its settings show" "$(count 'Strength'), $(count 'Dim the rest'), $(count 'The mouse is always in the middle, and keeps its own size.')" "1, 0, 1"
is "its bar says how much larger" "$(($(twice) - before)), $(count 'Magnifying glass 1 from')" "1, 1"
before=$(get "$where"); by "$glass" 60 40
saved "at the mouse, it cannot be moved" "$where == $before" True
by "$edge" 30 30 last; saved "but its edge makes it larger" "${where}[:2] == $before[:2], ${where}[2] > $before[2] + .05" "(True, True)"; shot 98-larger
key ctrl+z; saved "one pull is one step" "$where == $before" True

press "Stays at a spot"; saved "it can stay" 'I[0]["follow"]' False
is "and the hint says how to move it" "$(count 'Pull the glass in the picture to another spot, and its edge to make it larger.')" 1
by "$glass" -60 40; saved "then it can be moved" "${where}[0] < $before[0], ${where}[1] > $before[1], ${where}[2] == $before[2]" "(True, True, True)"
by "$edge" -80 -80 last; saved "it never gets too small" "${where}[2]" 0.1; shot 99-spot; key ctrl+z
by "Strength" 60 0; saved "stronger" 'I[0]["level"] > 2.4' True
by "Size" 40 0; saved "larger" "${where}[2] > .35" True
by "Edge" -200 0; saved "without its white edge" 'I[0]["line"]' 0.0
by "Shadow" 40 0; saved "with more shadow" 'I[0]["shadow"] > .6' True
press Fade; saved "it can fade in" 'I[0]["comes"]' fade; shot 99-changed

by "End of highlight, mask or glass 1" $second 0
saved "an end can be pulled" 'round(time(0)[1] - time(0)[0])' 4
click "$(z 4)" $row; key Escape g; saved "G adds one as well" 'len(I), I[1]["kind"]' "(2, 'magnify')"
key b; press Cover; saved "a mask stands in the same row" '[i["kind"] for i in I]' "['magnify', 'magnify', 'cover']"
if [ $small = 1 ]; then press "Highlight & blur: row"; press Hide; key Escape; else press "Hide: Highlight & blur"; fi
saved "the row can be hidden" 'row("items")["hidden"]' True; key ctrl+z
key Home space; sleep 5; key space; kill -0 $app && is "it still runs with them" yes yes
target/release/swoomo export --size 720 --fps 30 "$p" "$home/out.mp4" >"$home/export" 2>&1 || tail -2 "$home/export"
is "and it can be exported" "$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$home/out.mp4" | cut -d. -f1)" 12
press "Magnifying glass 2 from"; press "Delete magnifying glass"; saved "its bin takes it away" '[i["kind"] for i in I]' "['magnify', 'cover']"
often 40 ctrl+z; saved "all of it can be undone" 'I, c' "([], [])"

elif [ $part = keys ]; then
# C10. One shortcut in every second: Ctrl+S, Ctrl+Shift+P, Alt+Tab and Ctrl+C in turn.
row=$(high "$video") second=$(($(s 1 12.02) - $(s 0 12.02))) kinds="Hide every "
all() { count '(Ctrl|Alt)\+.* at '; }
is "every shortcut has its bar" "$(all), $(count 'Ctrl\+S at'), $(count 'Ctrl\+Shift\+P at'), $(count 'Alt\+Tab at')" "12, 3, 3, 3"
click "$(s 4 12.02)" $row; key Escape; press "Pressed keys: settings"; sleep .3; shot 110-keys
is "the list has every kind once" "$(count "$kinds"), $(places text '3×' | wc -w)" "4, 4"
press Label; saved "a label is dark at first" 'K["style"], K["dark"]' "('label', True)"
press Light; saved "and can be light" 'K["style"], K["dark"]' "('label', False)"; sleep .3; shot 111-label
press "Drawn keys"; saved "drawn keys are light again" 'K["style"], K["dark"]' "('drawn', False)"
press Dark; saved "and can be dark" 'K["style"], K["dark"]' "('drawn', True)"
by Size 40 0; saved "larger" 'K["size"] > 1.2' True
by "Stays for" 30 0; saved "they stay longer" 'K["stays"] > 1.8' True
press "Top right"; saved "in another place" 'K["place"]' top_right; sleep .3; shot 112-changed

# All of a kind.
press "Hide every Ctrl+C"; saved "the eye hides all of a kind" 'P["hidden"], P["parts"]' "([['Ctrl', 'C']], [])"
is "their bars say so" "$(count 'Ctrl\+C at .*, hidden'), $(count '.* at .*, hidden')" "3, 3"
press "Show every Ctrl+C"; saved "and shows them again" 'P["hidden"]' "[]"

# One of them.
press "Alt+Tab at"; is "a bar opens its settings" "$(count 'Hide this one'), $(count 'Hide every Alt\+Tab')" "1, 1"; sleep .2; shot 113-one
press "Hide this one"; saved "one can be hidden" 'P["hidden"], [i["hidden"] for i in P["parts"]]' "([], [True])"
is "only that one" "$(count 'Alt\+Tab at .*, hidden'), $(count '.* at .*, hidden')" "1, 1"
press "Show this one"; saved "and shown again" 'P["parts"]' "[]"
key x; saved "X hides it as well" '[i["hidden"] for i in P["parts"]]' "[True]"; key ctrl+z
press "Alt+Tab at"; press "Hide every Alt+Tab"; saved "or all like it" 'P["hidden"]' "[['Alt', 'Tab']]"; key ctrl+z
key Escape; press "Ctrl+S at"; by "Start of shortcut 1" $((-second / 2)) 0
saved "a start can be pulled" 'len(P["parts"]), P["parts"][0]["start"] < P["parts"][0]["t"] - 3e8' "(1, True)"
key ctrl+z; saved "one pull is one step" 'P["parts"]' "[]"

# Cuts take them along, and a hidden row takes all of them out of the video.
key Escape; click "$(s 3.3 12.02)" $row; key c; click "$(s 1 12.02)" $row; key x
saved "cuts leave the shortcuts as they are" 'len(c), P["parts"]' "(1, [])"
is "what was cut out has no bars" "$(all)" 9
key ctrl+z ctrl+z Escape
press "Pressed keys: settings"; press "Show pressed keys"; saved "the switch hides all" 'row("keys")["hidden"]' True
press Export; sleep .6; is "the export says so" "$(count 'Not in this video, because the row is hidden: Pressed keys')" 1; key Escape
press "Show pressed keys"; saved "and brings them back" 'row("keys")["hidden"]' False
change Lock "Pressed keys"; saved "the lock holds them" 'row("keys")["locked"]' True
is "then nothing can be pulled" "$(count 'Start of shortcut')" 0; change Unlock "Pressed keys"
key Home space; sleep 5; key space; kill -0 $app && is "it still runs with them" yes yes
target/release/swoomo export --size 720 --fps 30 "$p" "$home/out.mp4" >"$home/export" 2>&1 || tail -2 "$home/export"
is "and it can be exported" "$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$home/out.mp4" | cut -d. -f1)" 12
often 40 ctrl+z; saved "all of it can be undone" 'K["style"], K["size"], K["place"], P' "('drawn', 1.0, 'bottom', {'hidden': [], 'parts': []})"

elif [ $part = notes ] || [ $part = shapes ]; then
# At 4 s, there is hardly any zoom.
row=$(high "$video") second=$(($(s 1 12.02) - $(s 0 12.02))) frame="The chosen text or shape" corner="Corner of the text or shape"
z() { s "$1" 12.02; }
there() { [ "$(count '.*Text & shapes')" != 0 ] && echo yes || echo no; }
shape() { shapes; sleep .2; press "$1"; }
# The made-up keyboard loses letters of other languages, so they are pasted. This
# is the clipboard of the box, not the real one.
write() { printf %s "$1" | xclip -display "$DISPLAY" -selection clipboard -in >/dev/null 2>&1; key ctrl+a ctrl+v; sleep .3; }
if [ $part = notes ]; then
# E18.
is "without one there is no row for them" "$(there)" no
click "$(z 4)" $row; key Escape t; sleep .3; x type --delay 40 "Press Publish"; sleep .4; shot 100-text
saved "T makes a text, and what is typed replaces its words" 'len(N), N[0]["kind"], N[0]["words"], N[0]["moves"], 3.6 < when(0)[0] < 3.9' "(1, 'text', 'Press Publish', True, True)"
is "it has a row now" "$(there), $(count 'Press Publish 1 from')" "yes, 1"
key Escape; before=$(get 'put(0)'); by "$frame" 40 -30
saved "it can be moved in the picture" "put(0)[0] > $before[0], put(0)[1] < $before[1]" "(True, True)"
before=$(get 'N[0]["size"]'); by "$corner" 60 30 last
saved "a corner makes the letters larger" "N[0]['size'] > $before * 1.1, N[0]['width']" "(True, 0.0)"
key ctrl+z; saved "one pull is one step" "N[0]['size'] == $before" True
before=$(get '[*put(0), N[0]["size"]]'); by "Side of the text or shape" -40 0 last; sleep .3; shot 101-lines
saved "a side breaks its lines, and the other side stays" "0 < N[0]['width'], put(0)[0] < $before[0], N[0]['size'] == $before[4]" "(True, True, True)"
press "Do not break the lines"; saved "and it can be one line again" 'N[0]["width"]' 0.0
press "Accent: style"; saved "a style brings its colour" 'N[0]["style"], N[0]["color"]' "('accent', [255, 122, 69])"
press "Colour 6"; press "Title: style"; saved "but a chosen colour stays" 'N[0]["style"], N[0]["color"]' "('title', [75, 140, 247])"
press "Comes in: Typed"; press "Goes out: Slide"; saved "how it comes and goes" 'N[0]["comes"], N[0]["goes"]' "('typed', 'slide')"

# Letters of other languages, and fonts.
press "What it says"; write "Привет 你好 مرحبا"; sleep .5; shot 102-languages
saved "other languages can be typed" 'N[0]["words"]' "Привет 你好 مرحبا"
is "and there are fonts for them" "$(count 'No font on this computer')" 0
key Escape; press "Font: "; sleep .6; x type --delay 40 "dejavu sans mono"; sleep .3; shot 103-fonts; press "DejaVu Sans Mono"
saved "a font can be found by its name" 'N[0]["font"]' "DejaVu Sans Mono"

# Its time.
by "End of text or shape 1" $second 0; saved "an end can be pulled" 'round(when(0)[1] - when(0)[0])' 4
before=$(get 'when(0)[0]'); by "Привет" -$second 0
saved "it can be moved in time" "round($before - when(0)[0]), round(when(0)[1] - when(0)[0])" "(1, 4)"

# A click in the picture chooses it, two write in it, and beside everything it plays.
click "$(z 4)" $row; key Escape; press "In the picture: Привет"; is "a click in the picture chooses it" "$(count 'Delete text')" 1
is "and does not play" "$(count 'Play')" 1
x mousemove --window "$w" $(spot "$frame") sleep .4 click --repeat 2 --delay 60 1 sleep .3 type --delay 40 "Done"; saved "a double click writes" 'N[0]["words"]' Done
press "Moves with the picture in zooms"; saved "it can keep its place in the video" 'N[0]["moves"]' False
press "Moves with the picture in zooms"; saved "and move again" 'N[0]["moves"]' True

else
# E19. An arrow at the same time stands below the text.
click "$(z 4)" $row; key Escape t; sleep .3; x type --delay 40 Hello; sleep .3; key Escape
click "$(z 4)" $row; key Escape; shape Arrow; sleep .4; shot 104-arrow
saved "an arrow" 'len(N), N[1]["kind"]' "(2, 'arrow')"
is "two at the same time stand in two lines" "$(($(area "Arrow 2 from" | cut -d' ' -f2) - $(area "Hello 1 from" | cut -d' ' -f2)))" 30
before=$(get 'put(1)'); by "End of the line" 30 20
saved "its end can be pulled, and its start stays" "put(1)[2] > $before[2], abs((put(1)[0] - put(1)[2] / 2) - ($before[0] - $before[2] / 2)) < .004" "(True, True)"
before=$(get 'N[1]["bend"]'); by "Bend of the line" 0 40; saved "it can be bent" "N[1]['bend'] != $before" True
by "Thickness" 40 0; saved "and be thicker" 'N[1]["line"] > 8' True
key Escape; shape Box; before=$(get 'put(2)'); by "$corner" 30 25 last
saved "the corner of a box, while the other one stays" "put(2)[2] > $before[2], put(2)[3] > $before[3], abs((put(2)[0] - put(2)[2] / 2) - ($before[0] - $before[2] / 2)) < .004" "(True, True, True)"
by "Colour inside" 40 0; saved "a box can have a colour inside" 'N[2]["fill"] > .2' True; shot 105-box
key Escape; shape Step; key Escape; shape Step; saved "steps count on" '[n["number"] for n in N if n["kind"] == "number"]' "[1, 2]"
key x; saved "X deletes the chosen one" 'len(N)' 4

# Free drawing. Each line is one step.
key Escape; shape "Free drawing"; sleep .3; read -r X Y < <(spot "Free drawing")
pull $((X - 60)) $((Y + 20)) $((X + 30)) $((Y + 50)); saved "drawing with the mouse" 'len(N), N[4]["kind"], len(N[4]["strokes"])' "(5, 'drawing', 1)"
pull $((X - 30)) $((Y - 30)) $((X + 60)) $((Y + 10)); saved "a second line belongs to it" 'len(N), len(N[4]["strokes"])' "(5, 2)"; shot 106-drawing
key ctrl+z; saved "one line is one step" 'len(N[4]["strokes"])' 1
key Escape; is "Escape ends it" "$(count 'Draw more')" 1
key Escape

# A picture of one's own. Without a window of the desktop, there is a list here.
ffmpeg -v error -y -f lavfi -i color=white:64x32 -frames:v 1 "$home/logo.png"; echo no >"$home/broken.png"
shape "Picture…"; for _ in 1 2 3 4 5 6 7 8 9 10; do [ "$(count 'logo.png')" = 0 ] || break; sleep .2; done; shot 107-choose
press "logo.png"; sleep .6
saved "a picture is copied into the recording" 'len(N), N[5]["kind"], N[5]["file"], os.path.exists(sys.argv[1] + "/pictures/1.png")' "(6, 'picture', '1.png', True)"
saved "and keeps its shape" 'abs(N[5]["width"] * 16 / (N[5]["height"] * 9) - 2) < .01' True
sleep .3; is "it shows in the picture" "$(tint $(spot "$frame"))" light; shot 108-picture
target/release/test-portal dark >"$home/portal" 2>&1 & sleep .5; target/release/test-portal folder "$home/broken.png"
key Escape; shape "Picture…"; sleep 1.6; shot 109-broken
is "the desktop's own window works too, and a broken file is not used" "$(count 'This picture cannot be used'), $(get 'len(N)')" "1, 6"
press "Close this message" 2>/dev/null || true

# A hidden row, several at once, and all the way back.
key Escape; if [ $small = 1 ]; then press "Text & shapes: row"; press Hide; key Escape; else press "Hide: Text & shapes"; fi
saved "their row can be hidden" 'row("notes")["hidden"]' True
key ctrl+z; press "Arrow 2 from"; with ctrl "Box 3 from"; is "several can be chosen" "$(count '2 texts or shapes')" 1
key x; saved "and deleted together" 'len(N)' 4
fi
key Escape Home space; sleep 5; key space; kill -0 $app && is "it still runs with them" yes yes
target/release/swoomo export --size 720 --fps 30 "$p" "$home/out.mp4" >>"$home/log" 2>&1; is "and can be exported" "$?" 0
often 60 ctrl+z; saved "all of it can be undone" 'N, c' "([], [])"
if [ $part = notes ]; then
# As on another computer: a font, letters and a picture that are not there.
click "$(z 4)" $row; key Escape t; sleep .3; x type --delay 40 "Hello"; saved "a text once more" 'N[0]["words"]' Hello
kill $app; wait $app 2>/dev/null || true
python3 - "$p/project.json" <<'P'
import json, sys
e = json.load(open(sys.argv[1]))
n = e["notes"][0]
length = n["end"] - n["start"]
later = lambda i, **k: {**n, "start": n["start"] + i * length, "end": n["end"] + i * length, **k}
e["notes"] = [{**n, "font": "Font of Nobody"}, later(-1, words="Odd \U0010fffd"), later(1, kind="picture", file="gone.png", words="")]
json.dump(e, open(sys.argv[1], "w"))
P
open; press "Hello 1 from"; sleep .3; shot 110-font
is "a missing font is named" "$(count 'The font “Font of Nobody” is not on this computer, so Inter')" 1
is "and the text still shows" "$(count 'In the picture: Hello')" 1
press "Odd"; sleep .3; is "letters that no font has" "$(count 'No font on this computer has all')" 1
press "Picture 3 from"; sleep .3; is "a picture that is gone" "$(count 'This picture is not in the recording')" 1
saved "and looking at one changes nothing" 'N[2]["width"]' 0.0
press Export; sleep .8; shot 111-export
is "the export says all three before" "$(count 'The font “Font of Nobody”'), $(count 'No font .*Odd'), $(count 'One of your pictures')" "1, 1, 1"
is "and its buttons can be seen" "$(places full 'Export MP4')" yes
press "Export MP4"; sleep .3; press Cancel; sleep .6; is "also after Cancel" "$(places full 'Export MP4')" yes
key Escape
target/release/swoomo export --size 720 --fps 30 "$p" "$home/out2.mp4" >>"$home/log" 2>&1; is "and it still works" "$?" 0
fi

elif [ $part = titles ]; then
# E20. A marker at 6 s shows whether everything stays at its moment.
row=$(high "$video") second=$(($(s 1 12.02) - $(s 0 12.02))) words="The chosen text or shape"
key Home Right Right Right Right Right Right m Escape
click "$(s 4 12.02)" $row; key Escape; tool Title; sleep .2; x type --delay 40 "How it works"; sleep .4; shot 120-title
saved "a title card at the white line, and what is typed are its words" 'len(c), 3.9 <= c[1][0] <= 4.1, c[1][0] == c[1][1] == c[2][0], T[0]["text"]["words"], long' "(3, True, True, 'How it works', [3.0])"
is "it shows, and the video is longer" "$(count 'In the picture: How it works'), $(count '0:04\.\d of 0:15\.0')" "1, 1"
is "what comes after it waits, but stays at its moment" "$(count 'Marker at 0:09.0'), $(get 'm')" "1, [(6.0, '')]"

# Its look. The settings are like those of texts and of the background.
key Escape; press "Background 10"; sleep .4; is "a light background" "$(tint $(places picture .5 .9))" light
press "Background 9"; sleep .4; is "and a dark one" "$(tint $(places picture .5 .9)), $(get 'T[0]["background"][0] == T[0]["background"][1]')" "dark, True"; shot 121-dark
press "Accent: style"; press "Comes in: Typed"; press "Goes out: Slide"
saved "the styles and movements of texts" '[T[0]["text"][k] for k in ("style", "comes", "goes")]' "['accent', 'typed', 'slide']"
by Length 40 0; saved "a slider changes how long it shows" 'long[0] > 4' True
key ctrl+z; saved "one pull is one step" 'long' "[3.0]"
by "$words" 40 -30; saved "its words can be moved in the picture" 'T[0]["text"]["x"] > .51, T[0]["text"]["y"] < .49' "(True, True)"
x mousemove --window "$w" $(spot "$words") sleep .4 click --repeat 2 --delay 60 1 sleep .3 type --delay 40 "Step two"; saved "a double click writes" 'T[0]["text"]["words"]' "Step two"
key Escape

# Its place and its length on the timeline.
second=$(($(s 1 15.02) - $(s 0 15.02)))
by "End of title card 1" $second 0; saved "its end can be pulled" 'long, len(c), m' "([4.0], 3, [(6.0, '')])"
key ctrl+z; by "Start of title card 1" $second 0; saved "its start too" 'long, len(c), m' "([2.0], 3, [(6.0, '')])"
to "Title card 1 of" "$(s 11 14.02)" $row; shot 122-moved
saved "it can be moved, and where it was the segment is whole again" 'len(c), 8.9 <= c[1][0] <= 9.1, long' "(3, True, [2.0])"
is "the marker is back at its place in the video" "$(count 'Marker at 0:06.0')" 1
key c; is "it cannot be cut, and the editor says why" "$(count 'A title card cannot be cut'), $(get 'len(c)')" "1, 3"; press "Close this message"
key bracketright; is "and it has no speed" "$(count 'A title card has no speed'), $(get '[i[2] for i in c]')" "1, [1.0, 1.0, 1.0]"; press "Close this message"

# While it crops, one sees the recording.
before=$(get 'T'); press "Title card 1 of"; crop; sleep .5; shot 123-crop
to "Edge of the crop" $(places picture .5 .5) last; key Return
saved "one can crop while a title card shows" '[round(e["crop"][k], 1) for k in ("width", "height")], T == '"$before" "([0.5, 0.5], True)"
key ctrl+z

# New things begin beside it.
press "Title card 1 of"; key Escape t; sleep .2; x type --delay 40 Hello; saved "a text begins after it" 'len(N), when(0)[0] == c[2][0]' "(1, True)"
key Escape shift+z; press "Title card 1 of"; key z; saved "a zoom too" 'any(i[0] == c[2][0] for i in z or [])' True
key ctrl+z ctrl+z ctrl+z ctrl+z Escape

# At both ends of the video, and copies of the same look.
key Home shift+t; x type --delay 40 "Welcome"; sleep .3; key Escape Escape End shift+t; x type --delay 40 "Thank you"; sleep .3; key Escape; shot 124-three
saved "one at each end, in the same look" '[i[0] == i[1] for i in c], [t["text"]["words"] for t in T], len({str(t["background"]) + t["text"]["style"] for t in T})' "([True, False, True, False, True], ['Welcome', 'Step two', 'Thank you'], 1)"
press "Title card 2 of"; with ctrl "Title card 3 of"; is "several can be chosen" "$(count '2 title cards')" 1
key x; saved "and deleted together, which makes the segment whole" 'len(c), len(T)' "(2, 1)"
key ctrl+z; saved "undo brings them back" 'len(c), len(T)' "(5, 3)"
press "Title card 1 of"; with ctrl "Segment 1 of"; is "also with a segment" "$(count '1 segment and 1 title card')" 1
change Lock Video; key Escape shift+t; is "a locked row gets no title card" "$(count 'The row “Video” is locked. Click'), $(get 'len(T)')" "1, 3"
press "Close this message"; change Unlock Video

# It plays over the first one, of 2 seconds, and exports all. A sound device that
# was asleep needs up to 2 seconds for its first sound.
key Home space; sleep 5; key space; is "it plays over a title card" "$(python3 -c "n = $(now); print(2.1 < n < 7 or n)")" True
target/release/swoomo export --size 720 --fps 30 "$p" "$home/out.mp4" >"$home/export" 2>&1 || tail -2 "$home/export"
is "the video is as long as all of it" "$(ffmpeg -i "$home/out.mp4" 2>&1 | grep -o 'Duration: [0-9:.]*' | python3 -c "
t = input().split()[1].split(':'); print(round(float(t[1]) * 60 + float(t[2])))")" "$(get 'round(sum((i[1] - i[0]) / i[2] for i in c) + sum(long))')"
before=$(get 'c, T'); often 60 ctrl+z; saved "all of it can be undone" 'c, m' "([], [])"
often 80 ctrl+shift+z; saved "and done again" "(c, T) == $before" True
kill -0 $app && is "it still runs with title cards" yes yes

elif [ $part = several ]; then
# E7. The buttons beside Play. Two markers show where they led to.
for _ in 1 2 3; do press "One second on"; done; press "One picture on"; press "One picture on"; key m
press "One second back"; press "One picture back"; key m
saved "one second and one picture, back and on" '[round(i["t"] / 1e6) for i in e["markers"]]' "[2017, 3033]"
key Home; x mousemove --window "$w" $(spot "One second on") sleep .1 mousedown 1 sleep .8 mouseup 1 sleep .3; key m
saved "a button that is held goes on" 'len(m), 3 <= m[2][0] <= 8' "(3, True)"
key ctrl+z

# E22. From marker to marker, past everything else.
ways() { echo "$(places state "Previous marker"), $(places state "Next marker")"; }
key Escape Home; is "before the first marker there is only a next one" "$(ways)" "- grey, - ready"
press "Next marker"; is "a button goes to the next marker" "$(now), $(ways)" "2.0, - grey, - ready"
key shift+Down; is "Shift+↓ too, and that was the last one" "$(now), $(ways)" "3.0, - ready, - grey"
key shift+Down; is "there it stays" "$(now)" 3.0
press "Previous marker"; is "a button goes back" "$(now)" 2.0
key End shift+Up; is "Shift+↑ comes back from the end" "$(now)" 3.0
press "Marker at 0:03.0"; key shift+Up; is "if a marker is chosen, the next one is chosen then" "$(now), $(places state "Marker at 0:02.0"), $(places state "Marker at 0:03.0")" "2.0, on ready, off ready"
key Escape; [ $small = 1 ] || shot 40-markers

# Z1. All automatic zooms go and come back, and mine stay.
is "there are automatic zooms" "$(count 'Zoom \d+ from')" 4
key shift+z; saved "one key hides all automatic zooms" 'e["auto_zoom"], z' "(False, None)"
is "none is left on the timeline" "$(count 'Zoom \d+ from')" 0; shot 30-hidden
click "$(s 8 12.02)" "$(high "$zoom")"; key Escape
saved "a zoom of my own is not automatic" '[i["auto"] for i in Z], Z[3]["exact"]' "([True, True, True, False, True], True)"
is "and only this one shows" "$(count 'Zoom \d+ from')" 1
# In a small window the button is in the menu of the row.
if [ $small = 1 ]; then press "Zoom: row"; press "Bring the automatic zooms back"; key Escape; else press Auto; fi
saved "the button brings them back" 'e["auto_zoom"], len(Z)' "(True, 5)"
is "all of them show, and mine in its place" "$(count 'Zoom \d+ from')" 5; shot 31-back
press "Zoom 2 from"; key x shift+z; is "hidden again, one that was deleted stays away" "$(count 'Zoom \d+ from'), $(get 'len(Z)')" "1, 4"
key shift+z

# E1. The markers are at 2 and 3 s, two more come at 6 and 9 s.
key Home Right Right Right Right Right Right m Right Right Right m Escape
key shift+c; saved "it cuts at all markers at once" '[i[0] for i in c], len(m)' "([0.0, 2.0, 3.0, 6.0, 9.0], 4)"
is "exactly there" "$(get '[i["start"] for i in e["clips"][1:]] == [i["t"] for i in e["markers"]]')" True
key shift+c; is "a second time there is nothing to cut" "$(count 'It is cut at every marker already')" 1; press "Close this message"
key ctrl+z; saved "that was one step" 'c' "[]"
press "Marker at 0:06.0"; press "Cut here"; saved "Cut here cuts only there" '[i[0] for i in c]' "[0.0, 6.0]"
shot 32-marker; press "Cut at all markers"; saved "and the other button at the rest" 'len(c)' 5

# E17. Five segments: 0 to 2, 3, 6, 9 and 12 s.
press "Segment 1 of"; with ctrl "Segment 3 of"; with ctrl "Segment 4 of"; with ctrl "Segment 3 of"; shot 33-several
key x; saved "Ctrl chooses several, and X deletes them at once" '[i[0] for i in c]' "[2.0, 3.0, 9.0]"
is "the zooms stay at their moments" "$(get 'len(Z)')" 4
key ctrl+z; saved "one step brings them back" 'len(c)' 5
press "Segment 2 of"; with shift "Segment 4 of"; press "2×"
saved "Shift takes all in between, and they get faster together" '[i[2] for i in c]' "[1.0, 2.0, 2.0, 2.0, 1.0]"
key bracketleft; saved "a key makes them slower together" '[i[2] for i in c]' "[1.0, 1.5, 1.5, 1.5, 1.0]"
key ctrl+z ctrl+z
# A box from the free place under the segments. The first one is not touched.
read -r X Y WIDE HIGH < <(area "Segment 4 of"); under=$((Y + HIGH + 2)) X=$((X + WIDE / 2)) a=($(spot "Segment 2 of"))
x mousemove --window "$w" $X $under sleep .1 mousedown 1 sleep .1 mousemove --window "$w" $((X - 20)) $((under - 9)) sleep .1 mousemove --window "$w" "${a[@]}" sleep .2; shot 34-box; x mouseup 1; sleep .3
key x; saved "a box takes what it touches" '[i[0] for i in c]' "[0.0, 9.0]"
key ctrl+z ctrl+a; shot 35-all; key x
is "one segment has to stay" "$(get 'len(c)'), $(count 'One segment has to stay')" "5, 1"
press "Close this message"; with ctrl "Segment 5 of"; key x; saved "all but one can go" '[i[0] for i in c]' "[9.0]"
key ctrl+z
press "Segment 1 of"; with ctrl "Marker at 0:06.0"; with ctrl "Zoom 1 from"; shot 36-mixed; press "Delete all of these"
saved "different things go together" 'len(c), [i[0] for i in m], len(Z)' "(4, [2.0, 3.0, 9.0], 3)"
key ctrl+z; saved "and come back together" 'len(c), len(m), len(Z)' "(5, 4, 4)"
press "Marker at 0:06.0"; key ctrl+a x; saved "Ctrl+A takes all like the one that is chosen" 'len(c), m' "(5, [])"
key ctrl+z

before=$(get 'c, m, z')
often 30 ctrl+z
saved "all of it can be undone too" 'c, m, z, e["auto_zoom"]' "([], [], None, True)"
often 40 ctrl+shift+z
saved "and done again" 'len(c), m' "(5, [])"
key ctrl+z; saved "as it was" 'c, m, z' "$before"
# The list of keys is half as high as the window, with 20 around it.
half() { python3 -c "a, b = '$(places text Keys)'.split(), '$(area Close last)'.split(); print(int(b[1]) + int(b[3]) - int(a[1]) + 40)"; }
key ctrl+slash; sleep .3; shot 37-keys; is "the list of keys takes half the height" "$(python3 -c "print(abs($(half) - max($H / 2, 280)) < 6)")" True
at $((W / 2)) $((H / 2)); x click --repeat 25 --delay 20 5; sleep .5; shot 38-keys-end
is "and scrolls to its end" "$(python3 -c "print($(area 'This list' | cut -d' ' -f2) < $(area Close last | cut -d' ' -f2))")" True
size 860 700; shot 39-keys-other-size; is "also in another window" "$(python3 -c "print(abs($(half) - 350) < 6)")" True
press Close last; is "a button closes it" "$(count 'This list')" 0; size $W $H
key Home space; sleep 1; key space; kill -0 $app && is "it still runs with several" yes yes

elif [ $part = camera ]; then
# L5, L6: a recording with a camera.
row=$(high "$video") strip=$(high "$camera") second=$(($(s 1 8.02) - $(s 0 8.02)))
c() { s "$1" 8.02; }
click "$(c 7)" $row; key Home; shot 12-camera
click "$(c 2)" $strip; shot 13-part; key c; key 2
saved "C cuts the strip that was clicked last, and a key changes the new part" 'v, len(c)' "([(0.0, 'small'), (2.0, 'full')], 0)"
click "$(c 4)" $strip; press Cut
saved "the button cuts the camera alone, into two equal parts" 'v, len(c)' "([(0.0, 'small'), (2.0, 'full'), (4.0, 'full')], 0)"
key Escape
press "Camera part 3 from"; press "Screen and camera side by side (3)"
saved "its settings change it" 'v[2][1], len(c)' "('split', 0)"
press "Camera left"; by Width 40 0; sleep .3; shot 14-split
saved "side by side: the side and the width" 'e["camera"]["parts"][2]["first"], e["camera"]["parts"][2]["share"] > 0.5' "(True, True)"
key ctrl+z ctrl+z
by "Border between two camera parts" -$second 0 last
saved "a border between two parts can be pulled" 'round(v[2][0]), len(v)' "(3, 3)"
press "Camera part 3 from"; key x; shot 15-hidden
saved "X hides the camera there" 'v' "[(0.0, 'small'), (2.0, 'full'), (3.0, 'screen')]"
press "Camera part 3 from"; press "The camera in a small box over the screen (1)"
saved "a click on the hidden part brings it back" 'v[2][1]' small
# E17 and E1 for the camera.
press "Camera part 1"; key Escape; with ctrl "Camera part 1"; with ctrl "Camera part 3"; key 3
saved "a key changes all parts that are chosen" '[i[1] for i in v]' "['split', 'full', 'split']"
key ctrl+z; key Home Right m; click "$(c 1.5)" $strip; key shift+c
saved "Shift+C cuts the camera, if that was clicked last" '[i[0] for i in v], len(c)' "([0.0, 1.0, 2.0, 3.0], 0)"
key ctrl+z ctrl+z
key Escape Home; sleep .4; to "The camera's box" $(places picture .096 .148); shot 16-moved
saved "the small box can be dragged, and snaps to a corner" 'at(0)' "(0.0, 0.0, 0.26)"
saved "other parts keep their place" 'at(2)' "(1.0, 1.0, 0.26)"
a=($(area "The camera's box")); by "Corner of the camera's box" $((a[2] / 2)) $((a[3] / 2)) last; at $((a[0] + a[2] / 2)) $((a[1] + a[3] / 2)); sleep .3; shot 17-larger
saved "a corner makes it larger, and the other one stays" '"yes" if 0.36 < at(0)[2] < 0.42 and abs(at(0)[0]) + abs(at(0)[1]) < 0.01 else at(0)' yes
press "Camera: settings"; press Circle; saved "it can be a circle" '[i["shape"] for i in cam["parts"]]' "['circle', 'square', 'square']"
at $(places picture .8 .5); sleep .3; shot 18-circle
click "$(c 5)" $row; key c; click "$(c 6)" $row; key x; sleep .3; shot 19-cut
saved "cuts in the video leave the camera at its moments" 'len(c), [round(i[0]) for i in v]' "(1, [0, 2, 3])"
often 25 ctrl+z
saved "all of it can be undone too" 'v, c, at(0), cam["parts"][0]["shape"]' "([(0.0, 'small')], [], (1.0, 1.0, 0.26), 'square')"
often 25 ctrl+shift+z
key Home space; sleep 2; key space; kill -0 $app && is "it still runs with a camera" yes yes

elif [ $part = design ]; then
# U1. The eye and the lock.
change Hide Zoom; shot 50-hidden
saved "the eye hides a row" 'row("zoom")["hidden"], row("video").get("hidden")' "(True, False)"
press Export; sleep .6; shot 51-export
is "the export says that it will be missing" "$(count 'Not in this video, because the row is hidden: Zoom')" 1
key Escape; is "Esc closes the export" "$(count 'Not in this video')" 0
key z; is "Z says why nothing happens" "$(count 'The row “Zoom” is hidden')" 1; press "Close this message"
change Show Zoom; saved "and it comes back" 'row("zoom")["hidden"]' False

# The made-up speaker of the box sleeps up to two seconds before it plays.
key Home space; for _ in $(seq 60); do t=$(now); [ "$t" = 0.0 ] || break; sleep .05; done
change Mute "Computer sound"; sleep .5; key space
saved "the loudspeaker mutes a sound" 'row("system")["hidden"]' True
is "it plays on meanwhile" "$(python3 -c "t = $(now) - $t; print(.5 < t < 6 or f'{t:.1f} s')")" True
key ctrl+z; saved "that can be undone too" 'row("system").get("hidden", False)' False

row=$(high "$video"); change Lock Video; shot 52-locked
saved "the lock holds a row" 'row("video")["locked"]' True
click "$(s 4 12.02)" $row; is "nothing in it can be chosen" "$(count 'Segment 1 of 1$')" 0
key c; saved "nor cut" 'c' "[]"; is "and it says why" "$(count 'The row “Video” is locked. Click')" 1
press "Close this message"
press "Zoom 2 from"; key x; saved "the other rows are free" 'len(z)' 3
change Unlock Video; click "$(s 4 12.02)" $row; key c; saved "unlocked, it can be cut again" 'len(c)' 2

# One group at a time, and what is chosen instead of it.
for g in Background:Margin Cursor:"Remove shaking" Clicks:Ripple Zoom:Focused; do
  press "${g%%:*}: settings"; is "the icon ${g%%:*} opens its settings" "$(places state "${g%%:*}: settings"), $(count "${g#*:}")" "on ready, 1"
done
press "Segment 2 of"; is "a segment shows its own" "$(count 'Delete segment'), $(count Focused)" "1, 0"
press Back; is "Back leads to the group from before" "$(count 'Delete segment'), $(count Focused)" "0, 1"

# The borders. A made-up portal is not there, so what is saved counts.
wide() { area "Width of the settings" | (read -r X _ WIDE _; echo $((W - 52 - X - WIDE / 2))); }
usual=$(wide) low=$(area "Height of the timeline" | cut -d' ' -f2)
by "Width of the settings" -30 0
is "the border of the settings can be pulled" "$(wide), $(setting panel_width | cut -d. -f1)" "$((usual + 30)), $((usual + 30))"
by "Height of the timeline" 0 -25; shot 53-pulled
is "the one of the timeline too" "$(($(area "Height of the timeline" | cut -d' ' -f2) - low < -5))" 1
high=$(area "Height of the timeline" | cut -d' ' -f2)
kill $app; wait $app 2>/dev/null || true; open
is "both stay for the next time" "$(wide), $(area "Height of the timeline" | cut -d' ' -f2)" "$((usual + 30)), $high"
x mousemove --window "$w" $(spot "Width of the settings") sleep .1 click --repeat 2 --delay 60 1 sleep .4
x mousemove --window "$w" $(spot "Height of the timeline") sleep .1 click --repeat 2 --delay 60 1 sleep .4
is "a double click brings the usual sizes back" "$(wide), $(area "Height of the timeline" | cut -d' ' -f2), $(setting panel_width), $(setting timeline_height)" "$usual, $low, None, None"
is "the cut from before is still there" "$(get 'len(c)')" 2

# U2. The recording bar and the editor are two programs with the same settings.
is "it begins with the theme from the settings" "$(tint $((W / 2)) 3)" $theme
echo "{\"theme\":\"$other\"}" >"$settings.new"; mv "$settings.new" "$settings"; sleep 1.2; shot 54-other-theme
is "it follows them at once" "$(tint $((W / 2)) 3)" $other
kill -0 $app && is "it still runs after all this" yes yes

elif [ $part = settings ]; then
# U2. Like the desktop, before and while the editor is open.
is "it is $theme like the desktop" "$(tint $((W / 2)) 3)" $theme
portal $other; sleep .6; is "and $other as soon as the desktop is" "$(tint $((W / 2)) 3)" $other
by "Width of the settings" -30 0; is "the side panel is wider" "$([ "$(setting panel_width)" != None ] && echo yes)" yes

# U3. The settings in front of the editor. Under their list is the ground.
ground() { local a; a=($(area About)); tint $((a[0] + a[2] / 2)) $((a[1] + a[3] + 8)); }
opened() { places full About; }
press Settings; sleep .8; is "the gear opens the settings" "$(opened)" yes; shot 70-settings
press "${theme^}"; is "$theme, whatever the desktop says" "$(ground), $(setting theme)" "$theme, $theme"
press "Like the system"; is "like the desktop again" "$(ground), $(setting theme)" "$other, system"
portal $theme; sleep .6; is "also while they are open" "$(ground)" $theme
press "Automatic zooms in new recordings"; is "no automatic zooms in new recordings" "$(setting auto_zoom)" False
portal folder "$home/My videos"; press Change; sleep 1.5
is "the desktop's own window chooses the folder" "$(setting folder)" "$home/My videos"
press "Usual folder"; is "and one click brings the usual one back" "$(setting folder)" None
key c; key Delete; saved "keys do not reach the editor behind them" 'c' "[]"
# Everything on a page can be reached, if need be with the wheel.
page() { # its name, what is on it
  local n=0 name missing=
  press "$1"; sleep .5; shot "71-$1"; rm -f "$home"/at-*; cp "$home/places" "$home/at-0"; at $((W / 2 + 60)) $((H / 2 + 40))
  for n in 1 2 3 4 5 6 7 8 9; do x click 5; sleep .15; cp "$home/places" "$home/at-$n"; done
  x click --repeat 12 --delay 10 4; sleep .2
  for name in "${@:2}"; do [ "$(places full "$name" "$home"/at-*)" = yes ] || missing+="$name, "; done
  is "all of $1 can be reached" "$missing" ""
}
page General Light Dark "Like the system" Change "Automatic zooms in new recordings" "Look of new recordings: Like the last video"
# A click in the window brings it to the front, and the list was behind it then.
for n in first second; do press General; press "Language: "; sleep .2; is "a list lies over the window, also the $n time" "$(places full Deutsch)" yes; key Escape; done
is "and Escape has closed only the list" "$(count 'Deutsch$'), $(count 'Language: ')" "0, 1"
page Recording Off "3 s" "5 s" "10 s"
page Shortcuts Ctrl+Alt+R Ctrl+Alt+P
page Storage "Open folder" "Delete copies"
page About; is "it says which version it is" "$(count 'Version \d')" 1
page Editor "Small copy for fast editing (proxy)" "Usual sizes"; press "Usual sizes"; is "the usual sizes come back" "$(setting panel_width)" None
key Escape; is "Escape closes them" "$(opened)" no
press Settings; press Close last; is "and so does the cross" "$(opened)" no
kill -0 $app && is "it still runs after the settings" yes yes

# R13. The bar has the shortcuts, and the editor is another program.
SWOOMO_PLACES=$home/other target/release/swoomo-app >>"$home/log" 2>&1 & bar=$!
sleep 2; x windowactivate --sync "$w" 2>/dev/null || true
press Settings; press Shortcuts; sleep .5
is "they work" "$(count 'They work in every app')" 1
press Ctrl+Alt+R; key ctrl+shift+j; sleep .6; shot 72-new-keys
is "the editor changes a shortcut of the bar" "$(setting toggle_key), $(count 'They work in every app')" "Ctrl+Shift+J, 1"
key Escape
recording() { target/release/swoomo status 2>&1 | grep -c seconds || true; }
key ctrl+alt+r; sleep 1; is "the old keys do nothing" "$(recording)" 0
key ctrl+shift+j; sleep 3; is "the new ones record" "$(recording)" 1
# Without the bar, which would open one more editor.
kill $bar; wait $bar 2>/dev/null || true; bar=
target/release/swoomo stop >>"$home/log" 2>&1 || true; sleep 1
is "and it has ended" "$(recording)" 0

elif [ $part = looks ]; then
# L3. The list of sizes.
sizes() { press "Video size"; sleep .3; }
sizes; shot 120-sizes
is "the list has every size" "$(count '(Original|21:9|2:1|16:9|3:2|4:3|5:4|1:1|4:5|3:4|2:3|9:16|Twitter: (Tweet, 16:9|Cover, 3:1)|YouTube: (Banner|Thumbnail|Video), 16:9|Instagram: (Post, 1:1|Portrait, 4:5|Story, 9:16))$')" 20
press "9:16"; saved "a size can be chosen, and all of the recording still shows" 'e["shape"], e["fill"]' "([9, 16], False)"
sleep .5; shot 121-upright; is "and the list closes" "$(count '21:9$')" 0
target/release/swoomo export --size 720 "$p" "$home/upright.mp4" >>"$home/log" 2>&1
shape_of() { ffprobe -v error -select_streams v -show_entries stream=width,height -of csv=p=0 "$1"; }
is "the video has that size" "$(shape_of "$home/upright.mp4")" 720,1280
sizes; is "that is the first choice" "$(places state "Show everything" | cut -d' ' -f1), $(($(area "Show everything" | cut -d' ' -f1) < $(area "Fill the video" | cut -d' ' -f1)))" "on, 1"
press "Fill the video"; saved "the recording can fill it" 'e["fill"]' True; key Escape
# Z2. To choose the spot of a zoom, one has to see all of the recording.
press "Zoom 2 from"; press "Stay at a spot"; sleep .5; shot 122-aim
click $(places picture .35 .35)
saved "the spot of a zoom can be anywhere in the recording" '0.27 < Z[1]["x"] < 0.4, 0.27 < Z[1]["y"] < 0.4' "(True, True)"
key ctrl+z ctrl+z Escape; saved "undo leaves the size" 'z, e["shape"]' "(None, [9, 16])"
sizes; press "Show everything"; saved "all of the recording can show" 'e["fill"]' False; key Escape; sleep .4; shot 123-everything
# The end of the list may be below.
sizes; at $(spot 21:9); x click --repeat 15 --delay 10 5 sleep .3; press "Instagram: Portrait, 4:5"; saved "by where the video goes" 'e["shape"]' "[4, 5]"
# Several have the same shape, but only one of them was clicked.
marked() { python3 - "$home/places" <<'P'
import re, sys
rows = [l.rstrip("\n").split("\t") for l in open(sys.argv[1])]
print([r[6] for r in rows if r[4] == "on" and re.match(r"Original|\d+:\d+$|(Twitter|YouTube|Instagram): ", r[6])])
P
}
for one in "YouTube: Video, 16:9" "Twitter: Tweet, 16:9" "YouTube: Thumbnail, 16:9"; do sizes; press "$one"; sizes; is "only “$one” is marked" "$(marked)" "['$one']"; key Escape; done
# In a small window, the list is where it was scrolled to.
sizes; at $(spot "YouTube: Video, 16:9"); x click --repeat 15 --delay 10 4 sleep .3; press 16:9; sizes; is "and only 16:9 itself" "$(marked)" "['16:9']"; key Escape
key ctrl+z; sizes; is "undo marks the one before" "$(marked)" "['YouTube: Thumbnail, 16:9']"; key Escape
sizes; key Escape; is "Escape closes the list" "$(count '21:9$')" 0
crop; sleep .3; is "no other size while cropping" "$(places state "Video size" | cut -d' ' -f2)" grey; key Escape
often 15 ctrl+z; saved "undo" 'e["shape"], e["fill"]' "(None, False)"

# L1. Behind the recording.
press "Background: settings"; press Wallpapers; press "Wallpaper 9"
saved "a wallpaper of ours" 'F["wall"], F["background"] != [[72, 61, 199], [226, 109, 146]]' "({'drawn': 'ridges'}, True)"; shot 124-wallpaper
by Blur 20 0; saved "it can be blurred" '0.1 < F["blur"] < 0.9' True; shot 125-blurred
starred() { python3 -c "import json; print([f['wall'] for f in json.load(open('$home/.config/swoomo/favourites.json'))])"; }
press "Add to favourites"; is "it is a favourite" "$(starred)" "[{'drawn': 'ridges'}]"
press Random; saved "another one by chance" 'list(F["wall"]) == ["drawn"] and F["wall"]["drawn"] != "ridges"' True
press Colours; press "Background 3"; saved "two colours again" 'F["wall"], F["background"]' "(None, [[20, 120, 190], [110, 215, 205]])"
press "Top left colour"; sleep .2; shot 126-colour; key Escape
press "Favourite 1"; saved "back to the favourite" 'F["wall"]' "{'drawn': 'ridges'}"
press "Remove from favourites"; is "it is none any more" "$(starred), $(count 'Favourite 1$')" "[], 0"
ffmpeg -v error -y -f lavfi -i testsrc=size=640x360 -frames:v 1 "$home/beach.png"
press "Own picture"; press "Choose a picture"; sleep 1.4; saved "nothing was chosen" 'F["wall"]' "{'drawn': 'ridges'}"
portal folder "$home/beach.png"; press "Choose a picture"; sleep 1.8
saved "a picture of one's own" 'F["wall"], len(N)' "({'own': '1.png'}, 0)"; shot 127-own
is "it is in the recording's folder" "$(ls "$p/pictures")" 1.png
press "Add to favourites"; is "its favourite has a picture too" "$(starred), $(ls "$home/.config/swoomo/pictures")" "[{'own': '1.png'}], 1.png"

# L13. Looks with a name.
write() { printf %s "$1" | xclip -display "$DISPLAY" -selection clipboard -in >/dev/null 2>&1; key ctrl+a ctrl+v; sleep .3; }
looks=$home/.config/swoomo/looks
press "Looks: settings"; sleep .3; is "none yet" "$(count 'None yet'), $(places state Save | cut -d' ' -f2)" "1, grey"
press "Name of the look"; write "Für c"; is "keys go into the name, and cut nothing" "$(get 'len(c)')" 0; press Save; sleep .4
is "a look is kept" "$(ls "$looks"), $(places state 'Use the look “Für c”' | cut -d' ' -f1)" "Für c.swoomo-look, on"; shot 128-looks
press "Cursor: settings"; press "Dark cursor"; sizes; press "1:1"; press "Background: settings"; press Colours; press "Background 9"
saved "then it looks different" 'e["cursor_style"], e["shape"], F["wall"]' "('dark', [1, 1], None)"
press "Looks: settings"; is "which one can see" "$(places state 'Use the look “Für c”' | cut -d' ' -f1)" off
press "Use the look “Für c”"; saved "and like before again" 'e["cursor_style"], e["shape"], F["wall"]' "('pop', None, {'own': '1.png'})"
key ctrl+z; saved "in one step" 'e["cursor_style"], e["shape"], F["wall"]' "('dark', [1, 1], None)"
press "Name of the look"; write "Für c"; press Replace; sleep .3
is "it can be replaced" "$(ls "$looks" | wc -l), $(python3 -c "import json; print(json.load(open('$looks/Für c.swoomo-look'))['look']['cursor_style'])")" "1, dark"
portal folder "$home"; press "Für c: more"; press "Save as a file"; sleep 1.6
is "it can be saved as a file" "$(ls "$home" | grep look), $(count 'Saved as')" "Für c.swoomo-look, 1"; shot 129-file
press "Für c: more"; press "Delete look"; sleep .3; press Keep; is "nothing is deleted without asking" "$(ls "$looks" | wc -l)" 1
press "Für c: more"; press "Delete look"; sleep .3; shot 130-delete; press Delete; sleep .3
is "and then it is gone" "$(ls "$looks" | wc -l), $(count 'Für c: more')" "0, 0"
press "Clicks: settings"; press Rings; press "Looks: settings"
portal folder "$home/Für c.swoomo-look"; press "Open a file"; sleep 1.8
is "someone else's file can be opened" "$(ls "$looks"), $(places state 'Use the look “Für c”' | cut -d' ' -f1)" "Für c.swoomo-look, on"
saved "and the video looks like that" 'e["click"]["kind"], e["shape"]' "('ripple', [1, 1])"
press "Name of the look"; write "Zwei"; press Save; sleep .4; shot 132-two
is "two looks stand below each other" "$(($(area 'Use the look “Zwei”' | cut -d' ' -f2) - $(area 'Use the look “Für c”' | cut -d' ' -f2) >= $(area 'Use the look “Zwei”' | cut -d' ' -f4)))" 1
press "Zwei: more"; press "Delete look"; sleep .3; press Delete; sleep .3
echo nonsense >"$home/bad.swoomo-look"; portal folder "$home/bad.swoomo-look"; press "Open a file"; sleep 1.6; shot 131-bad
is "any other file does no harm" "$(count 'That did not work: .*this is not a look from Swoomo'), $(ls "$looks" | wc -l)" "1, 1"; press "Close this message"

# R20. A new recording looks like the last video, or as the settings say.
is "like the last video, as long as nobody changes it" "$(setting new_look)" None
record() { # prints how the new recording looks
  local new
  rm -rf "$home/Videos/Swoomo"; mkdir -p "$home/Videos/Swoomo"
  SWOOMO_PLACES=$home/other target/release/swoomo-app --fake --record >>"$home/log" 2>&1 & bar=$!
  sleep 3; target/release/swoomo stop >>"$home/log" 2>&1 || true
  for _ in $(seq 30); do new=$(ls -d "$home"/Videos/Swoomo/*.swoomo/project.json 2>/dev/null | tail -1); [ -z "$new" ] || break; sleep .1; done
  sleep .5; kill $bar 2>/dev/null; wait $bar 2>/dev/null || true; bar=
  pkill -f -- "--edit $home/Videos" || true
  # Without a file, everything is as usual.
  [ -n "$new" ] || { echo "None None pop 0"; return; }
  python3 -c "import json; e = json.load(open('$new')); print(e['shape'], e['frame']['wall'], e['cursor_style'], len(e['clips']))"
}
press "Background: settings"; press "Own picture"; press "Favourite 1"; saved "its own picture again" 'F["wall"]' "{'own': '1.png'}"; sleep .5
is "a new recording looks like it" "$(record), $(ls "$home"/Videos/Swoomo/*.swoomo/pictures)" "[1, 1] {'own': '1.png'} dark 0, 1.png"
press "Looks: settings"; press "Look of new recordings: "; press "The usual one"; is "or as usual" "$(setting new_look), $(record)" "usual, None None pop 0"
press "Look of new recordings: "; press "Für c"; is "or like a look" "$(setting new_look), $(record)" "{'named': 'Für c'}, [1, 1] None dark 0"
press "Für c: more"; press "Delete look"; sleep .3; press Delete; is "which is not deleted for them only" "$(setting new_look)" last
kill -0 $app && is "it still runs after all this" yes yes

elif [ $part = sound ]; then
# A1. Somebody reads something in this recording. It stays as it was recorded.
row=$(high "$video") heads=$([ $small = 1 ] && echo "Microphone: row" || echo "Mute: Microphone")
press "Sound: settings"; sleep .3; shot 140-sound
is "the microphone has a volume and nothing else" "$(count 'Volume: Microphone'), $(count 'Voice')" "1, 0"
by "Volume: Microphone" -40 0; saved "the microphone can be quieter" '0 < S["microphone"] < .95, S["system"]' "(True, 1.0)"
key ctrl+z; saved "one pull is one step" 'S["microphone"]' 1.0
press "Cursor: settings"; is "another group" "$(count 'Volume: Microphone')" 0
click "$(s 5 12.02)" "$(high "$heads")"; is "a click on a sound's row shows its settings" "$(count 'Volume: Microphone')" 1
change Mute Microphone; saved "a sound can be muted" 'row("microphone")["hidden"], row("system").get("hidden", False)' "(True, False)"; shot 142-muted
is "its settings say so" "$(count 'The row “Microphone” is muted')" 1
press Unmute; saved "and bring it back" 'row("microphone")["hidden"]' False

# A single segment, and several.
click "$(s 6 12.02)" $row; key c; press "Segment 2 of"; by "Volume" -30 0; shot 143-segment
saved "a segment can be quieter than the others" 'e["clips"][0]["volume"], 0 < e["clips"][1]["volume"] < .95' "(1.0, True)"
with ctrl "Segment 1 of"; is "several can have different ones" "$(count 'Volume')" 1; by "Volume" -30 0
saved "and get the same" '0 < e["clips"][0]["volume"] < .95, e["clips"][0]["volume"] == e["clips"][1]["volume"]' "(True, True)"
key Escape; often 9 ctrl+z; saved "all of it can be undone" 'len(c), S["microphone"]' "(0, 1.0)"

# What one hears. In here, the computer's sound rises and falls again every
# 30000 samples, so that many are always equally loud.
change Mute Microphone; press "Sound: settings"; by "Volume: Computer sound" -8 0; first=$(get 'S["system"]')
key Home space; sleep .3; a=$(loud); by "Volume: Computer sound" -35 0; second=$(get 'S["system"]'); b=$(loud)
is "a volume can be heard while it plays ($a at $first, $b at $second)" "$(python3 -c "print($a > 3000 and abs($b / $a - $second / $first) < .04)")" True
# Two measurements alone take 1.9 s. All of it would not fit into this recording.
t=$(now); is "it went on playing ($t)" "$(python3 -c "print($t > 2)")" True; key Home
change Mute "Computer sound"; sleep .2; is "and so can muting" "$(loud)" 0
change Unmute "Computer sound"; sleep .2; is "and the end of it" "$(python3 -c "print(abs($(loud) / $b - 1) < .04)")" True
key space; t=$(now); is "and it went on playing ($t)" "$(python3 -c "print($t > 2)")" True
often 12 ctrl+z

# X2. A GIF, from the window for exports.
press Export; press "Size: "; sleep .2; shot 143-list
is "a list says how large each size is" "$(count '720p, 1280 × 720$'), $(count '1080p, 1920 × 1080$'), $(count '4K, 3840 × 2160$')" "1, 1, 1"
key Escape; is "Escape closes the list, and not the window" "$(count '720p, '), $(count 'Export MP4$')" "0, 1"
pick() { press "$1: "; sleep .2; press "$2"; is "$1 is $2" "$(count "$1: $2")" 1; }
pick Format GIF; pick Size 480p; pick "Pictures a second" 10; pick "How often it plays" "2×"; for _ in $(seq 60); do [ "$(count 'About ')" = 0 ] || break; sleep .1; done; shot 144-gif
is "it says how large it gets" "$(count '854 × 480'), $(count 'About ')" "1, 1"
# Its buttons end where the lists end, and the main one is the last.
edge() { area "$1" | awk '{print $1 + $3}'; }
E=$(edge "Size: "); is "the buttons are at the right side" "$(($(edge 'Export GIF') - E)), $([ "$(edge Cancel)" -lt "$(area 'Export GIF' | cut -d' ' -f1)" ] && echo before)" "0, before"
press "Export GIF"; sleep .3; is "also while it works" "$(($(edge Cancel) - E))" 0; for _ in $(seq 400); do [ "$(count 'Open the GIF')" = 0 ] || break; sleep .1; done; shot 145-ready
is "and when it is ready" "$(($(edge 'Open the GIF') - E))" 0
is "a GIF is saved" "$(ffprobe -v error -count_frames -show_entries stream=codec_name,width,height,r_frame_rate,nb_read_frames -of csv=p=0 "$home/demo.gif")" "gif,854,480,10/1,120"
is "it plays twice" "$(python3 -c "d = open('$home/demo.gif', 'rb').read(); i = d.index(b'NETSCAPE2.0'); print(int.from_bytes(d[i + 13:i + 15], 'little') + 1)")" 2
press "Back to editing"

kill -0 $app && is "it still runs with sounds" yes yes

elif [ $part = music ]; then
# A3. Music of one's own: a tone of five seconds, and another one.
song() { ffmpeg -v error -y -f lavfi -i "sine=$2:d=$3" -af volume=4 -ac 2 "$home/$1"; }
song "Morning walk.mp3" 440 5; song other.flac 660 20; echo nonsense >"$home/bad.mp3"
says() { grep -c "$1" "$home/places.texts" || true; }
folder=$p/music
press "Sound: settings"; sleep .3; shot 150-none
is "there is no music at first" "$(count 'Add music$'), $(count 'Start of the music'), $(ls "$folder" 2>/dev/null | wc -l)" "1, 0, 0"
press "Add music"; sleep 1.4; saved "nothing was chosen" 'M' "{}"
portal folder "$home/bad.mp3"; press "Add music"; sleep 1.8
is "what is no music does no harm" "$(count 'This music cannot be used: there is no music in this file that can be read'), $(ls "$folder" | wc -l)" "1, 0"; press "Close this message"
portal folder "$home/Morning walk.mp3"; press "Add music"; sleep 1.8
saved "music of one's own" 'M["file"], M["name"], round(M["volume"], 2), M["quieter"], M["fades"], ends' "('1.wav', 'Morning walk.mp3', 0.4, True, True, [None, None])"
sleep .4; shot 151-music
is "it has a row, its name and its length" "$(count 'Start of the music'), $(count 'Morning walk.mp3$'), $(says '0:05, repeats')" "1, 1, 1"
by "Volume: Music" 10 0; saved "it can be louder" '0.42 < M["volume"] < 1.5' True
key ctrl+z; saved "one pull is one step" 'round(M["volume"], 2)' 0.4
press "Fades out at the end"; saved "it can stop at once" 'M["fades"]' False
press "Quieter while someone speaks"; saved "or stay equally loud" 'M["quieter"]' False; key ctrl+z ctrl+z

# Only in one part.
second=$(($(s 1 12.02) - $(s 0 12.02))) row=$(high "$video")
by "End of the music" $((-4 * second)) 0; saved "its end can be pulled" 'ends[0], 7.8 < ends[1] < 8.3' "(None, True)"
by "Start of the music" $((2 * second)) 0; saved "and its start" '1.8 < ends[0] < 2.2, 7.8 < ends[1] < 8.3' "(True, True)"; shot 152-part
key Escape; click "$(s 1 12.02)" $row; key c; click "$(s .5 12.02)" $row; key x; shot 156-cut; saved "a cut leaves it at its moment" 'len(c), 1.8 < ends[0] < 2.2' "(1, True)"
key ctrl+z ctrl+z; saved "undo" 'len(c)' 0
press "Sound: settings"; by "End of the music" $((6 * second)) 0; by "Start of the music" $((-3 * second)) 0; saved "back at the ends, it goes with the whole video" 'ends' "[None, None]"
click "$(s 5 12.02)" $row; key Escape; press "Cursor: settings"; click "$(s 5 12.02)" $(($(high "Start of the music") - 6)); is "a click on it shows its settings" "$(count 'Remove the music')" 1
change Lock Music; is "the lock holds it" "$(count 'Start of the music'), $(places state 'Remove the music' | cut -d' ' -f2)" "0, grey"; change Unlock Music

# What one hears.
change Mute "Computer sound"; change Mute Microphone; press "Sound: settings"
key Home space; sleep .3; a=$(loud); by "Volume: Music" 25 0; v=$(get 'M["volume"]'); b=$(loud)
is "one hears it, and its volume while it plays ($a, $b at $v)" "$(python3 -c "print($a > 1500 and abs($b / $a - $v / .4) < .1)")" True
key Home; change Mute Music; sleep .3; is "it can be muted" "$(loud)" 0; key space
press Export; sleep .6; is "the export says so" "$(count '.*uted.*Music')" 1; key Escape
change Unmute Music; change Unmute Microphone; key ctrl+z ctrl+z; often 2 ctrl+shift+z
# The voice begins at once. Muted by its volume, one would hear nobody, and the
# music stays as loud as it is.
press "Sound: settings"; key End Home space; sleep .2; c=$(loud); by "Volume: Microphone" -200 0; key Home; sleep .5; d=$(loud); key space
is "a voice nobody hears changes nothing ($c, $d)" "$(python3 -c "print($d > 1500)")" True
by "Volume: Microphone" 90 0

# Another file, and none.
portal folder "$home/other.flac"; press "Choose other music"; sleep 1.8
saved "another file keeps the settings" 'M["file"], M["name"], round(M["volume"], 3) == round('"$v"', 3)' "('2.wav', 'other.flac', True)"
is "and does not have to repeat" "$(says '0:20$')" 1; shot 153-other
press "Remove the music"; saved "the bin takes it away" 'e["music"]' None; is "with its row" "$(count 'Start of the music')" 0
key ctrl+z; saved "undo brings it back" 'M["file"]' 2.wav; is "with its row" "$(count 'Start of the music')" 1

# C9. The sounds of clicks.
key Escape; press "Clicks: settings"; sleep .2; is "there is none at first" "$(places state 'Sound: Off' | cut -d' ' -f1)" on
for one in Soft Mouse Drop; do
  timeout 5 parec -d silent.monitor --rate=48000 --channels=1 --format=s16le --latency-msec=20 2>/dev/null | python3 -c "
import array, sys
while d := sys.stdin.buffer.read(4096):
    if max(map(abs, array.array('h', d))) > 3000:
        print('heard')
        break" >"$home/heard" & sleep .7; press "Sound: $one"; wait $! || true
  is "one hears it when choosing: $one" "$(cat "$home/heard")" heard
done
saved "and it is in the project" 'C["sound"], C["volume"]' "('drop', 0.5)"; by "Volume: Clicks" 10 0; saved "it can be louder" '0.55 < C["volume"] < 1.6' True; shot 154-clicks
key Home space; sleep 3; key space; kill -0 $app && is "it still runs with all of them" yes yes
target/release/swoomo export --size 720 --fps 30 "$p" "$home/out.mp4" >"$home/export" 2>&1 || tail -2 "$home/export"
is "and it can be exported" "$(ffprobe -v error -show_entries stream=codec_type -of csv=p=0 "$home/out.mp4" | sort | tr '\n' ' ')" "audio video "

# Nobody has to look for a file that has gone, and what nobody uses goes.
kill $app; wait $app 2>/dev/null || true; rm "$folder/2.wav"; touch -d '5 minutes ago' "$folder/1.wav"; open; press "Sound: settings"; at $(spot "Volume: Music"); sleep .4; shot 155-gone
is "a missing file is said, and the old one is gone" "$(says 'This file is missing in the recording'), $(ls "$folder" | wc -l)" "1, 0"
press Export; sleep .4; is "the export says it too" "$(says 'The music is missing in the recording’s folder')" 1; key Escape
kill -0 $app && is "it still runs without it" yes yes

elif [ $part = speak ] || [ $part = voices ]; then
# A8. Speaking while the video plays. The made-up microphone reads aloud what the
# recording has too, so what counts is where it is.
says() { grep -c "$1" "$home/places.texts" || true; }
voices=$p/voice row=$(high "$video") second=$(($(s 1 12.02) - $(s 0 12.02)))
files() { find "$voices" -name "*.$1" 2>/dev/null | wc -l; }
wait_for() { local n; for n in $(seq 120); do [ "$(count "$1")" = 0 ] || return 0; sleep .05; done; echo "WRONG \"$1\" never came"; wrong=1; }
gone() { local n; for n in $(seq 200); do [ "$(count "$1")" != 0 ] || return 0; sleep .05; done; echo "WRONG \"$1\" stays"; wrong=1; }
ready() { local n; for n in $(seq 60); do [ "$(places state Record | cut -d' ' -f2)" != ready ] || return 0; sleep .05; done; echo "WRONG the microphone does not answer"; wrong=1; }
# Waits until it counts no longer.
talks() { local n; for n in $(seq 120); do [ "$(count '\d:\d\d\.\d$')" = 0 ] || return 0; sleep .05; done; echo "WRONG nobody speaks"; wrong=1; }
click "$(s 2 12.02)" $row; key Escape; press "Sound: settings"; sleep .2; shot 170-sound
if [ $part = speak ]; then
press "Speak afterwards"; ready; shot 171-line
is "the page to speak is open, from the white line on" "$(places state 'From the white line' | cut -d' ' -f1), $(says 'From 0:0[12].. to the end')" "on, 1"
press "One part"; is "or for one part" "$(says 'From 0:0[12].. to 0:0[67]..')" 1
by "End of the part to speak" $((-second)) 0; by "Start of the part to speak" $second 0; sleep .2; shot 172-part
is "whose ends can be pulled" "$(says 'From 0:0[23].. to 0:0[56]..')" 1
key c x; saved "nothing else can be changed now" 'len(c), V' "(0, [])"
press Record; sleep .4; shot 173-countdown; is "it counts down" "$(says 'Speak as soon as the video plays'), $(count '[123]$')" "1, 1"
talks; t=$(now); key Left Home; is "then the video plays, whatever keys someone presses" "$(python3 -c "print($(now) > $t)")" True
is "nobody hears the old voice or the computer" "$(loud)" 0
wait_for "Speak it again"; shot 175-spoken
saved "at the end, the voice is there, and chosen" 'len(V), first, used, row("microphone").get("hidden", False), S["recorded"]' "(1, $(get first), $(get used), False, True)"
is "it is as long as the part, and nothing else is left on the disk" "$(get '2.8 < used[0] < 3.3, 2.7 < first[0] < 3.3'), $(files wav), $(files part)" "(True, True), 1, 0"
one=$(get 'V[0]["file"]')
by Volume -30 0; saved "it has its own volume" '0 < V[0]["volume"] < .95, S["microphone"]' "(True, 1.0)"; key ctrl+z
press "New voice 1 from"; by "End of new voice 1" $((-second / 3)) 0; saved "one can use less of it" 'used[0] < 2.95' True; shot 176-shorter
by "End of new voice 1" $((3 * second)) 0; saved "but not more than was spoken" '2.8 < used[0] < 3.3' True
key ctrl+z ctrl+z; saved "each of them is one step" 'len(V), 2.8 < used[0] < 3.3' "(1, True)"

# Again: thrown away, stopped, and undone.
press "Speak it again"; ready; is "the same part once more" "$(places state 'One part' | cut -d' ' -f1)" on
press Record; talks; key Escape; sleep .3; is "Esc throws it away" "$(count 'Record$'), $(files wav), $(files part)" "1, 1, 0"
press Record; talks; press "Start again"; sleep .3; is "or it begins again" "$(count '[123]$')" 1; talks; wait_for "Speak it again"
saved "the new one takes the place of the last one" 'len(V), V[0]["file"] != "'"$one"'"' "(1, True)"
key ctrl+z; saved "and undo brings that back" 'V[0]["file"]' "$one"; key ctrl+shift+z
click "$(s 7 12.02)" $row; key Escape; press "Sound: settings"; press "Speak afterwards"; ready; press Record; talks; sleep .7; shot 174-speaking; key space
wait_for "Speak it again"; saved "Space stops, and what was said is kept" 'len(V), 6.7 < first[1] < 7.3, 0.5 < used[1] < 2.5' "(2, True, True)"
is "both have a bar" "$(count 'New voice [12] from')" 2
press "New voice 2 from"; key Delete; saved "one can be deleted" 'len(V)' 1; is "with its bar" "$(count 'New voice')" 1; key ctrl+z

# A cut before it.
before=$(get '[v["pieces"] for v in V]'); click "$(s 1 12.02)" $row; key c; click "$(s .5 12.02)" $row; key x
saved "it stays with its picture when something is cut out" 'len(c), [v["pieces"] for v in V] == '"$before" "(1, True)"; is "on the timeline too" "$(count 'New voice 1 from 0:0[12]')" 1; key ctrl+z ctrl+z

else
# With headphones, and the window is closed in the middle.
click "$(s 5 12.02)" $row; key Escape; press "Sound: settings"; press "Speak afterwards"; ready; press Record; talks; sleep .7; press Stop; wait_for "Speak it again"
press "Speak it again"; ready; press Record; talks; wait_for "Speak it again"; saved "two were spoken, and one is used" 'len(V)' 1; is "both are on the disk" "$(files wav)" 2
key Escape; press "Sound: settings"; press "The recorded voice too"; saved "the recorded voice can be silent everywhere" 'S["recorded"]' False; shot 177-both; key ctrl+z
click "$(s 7 12.02)" $row; key Escape; press "Speak afterwards"; ready; press "Play the other sounds for me"; press Record; talks
is "with headphones, one hears the computer" "$(python3 -c "print($(loud) > 1000)")" True
x key alt+F4; for _ in $(seq 60); do kill -0 $app 2>/dev/null || break; sleep .1; done
if kill -0 $app 2>/dev/null; then echo "WRONG the window stays open"; wrong=1; kill $app; fi; wait $app 2>/dev/null || true
saved "whoever closes the window keeps what was said" 'len(V)' 2
target/release/swoomo export --size 720 --fps 30 "$p" "$home/out.mp4" >"$home/export" 2>&1 || tail -2 "$home/export"
is "and all of it can be exported" "$(ffprobe -v error -show_entries stream=codec_type -of csv=p=0 "$home/out.mp4" | sort | tr '\n' ' ')" "audio video "

# What nobody uses goes, and nobody has to look for a file that has gone.
touch -d '5 minutes ago' "$voices"/*; rm "$voices/$(python3 -c "import json; print(json.load(open('$p/project.json'))['takes'][0]['file'])")"; open; sleep .5
press "New voice 1 from"; sleep .4; shot 178-gone
is "a missing file is said, and old ones are gone" "$(says 'This voice is missing in the recording'), $(files wav)" "1, 1"
press Export; sleep .4; is "the export says it too" "$(says 'A voice is missing in the recording’s folder')" 1; key Escape
kill $app; wait $app 2>/dev/null || true
# It says so, and nothing else may go wrong.
sed -i '/^a voice cannot be read: cannot open/d' "$home/log"

# A recording without a microphone gets a row for it. Whoever has muted the old voice
# hears only the new one.
target/release/swoomo record --fake --seconds 6 --name silent --folder "$home" >>"$home/log" 2>&1
p=$home/silent.swoomo; open; press "Sound: settings"; is "a silent recording has no row for a voice" "$(count '(Mute: Microphone|Microphone: row)$')" 0
press "Speak afterwards"; ready; press "One part"; sleep .2; shot 179-silent; press Record; talks; sleep .8; press Stop; wait_for "Speak it again"
saved "one can speak there too" 'len(V)' 1; is "it has a row now" "$(count 'New voice 1 from')" 1; key ctrl+z; sleep .3; is "and undo takes that away" "$(count 'New voice 1 from')" 0
kill $app; wait $app 2>/dev/null || true
SWOOMO_FAKE_VOICE='' target/release/swoomo record --fake --mic --seconds 6 --name quiet --folder "$home" >>"$home/log" 2>&1
p=$home/quiet.swoomo; open; change Mute Microphone
press "Sound: settings"; press "Speak afterwards"; ready; press Record; talks; sleep .8; key space; wait_for "Speak it again"
saved "a new voice is heard, the muted one is not" 'row("microphone")["hidden"], S["recorded"], len(V)' "(False, False, 1)"; shot 180-noise
fi
kill -0 $app && is "it still runs with all of them" yes yes

elif [ $part = fast ]; then
# L3. In a small window, the progress of the copy stands before this button.
rm -rf "$home/.cache/swoomo"; kill $app; wait $app 2>/dev/null || true; open; press "Video size"
for _ in $(seq 60); do [ "$(count "Preparing fast editing")" != 0 ] || break; sleep .1; done; sleep .3
is "the list of sizes stays open while the copy gets ready" "$(count '21:9$')" 1; key Escape
# E21. The small copy makes itself, in pieces of two seconds.
cache=$home/.cache/swoomo
pieces() { find "$cache" -name '*.mkv' 2>/dev/null | wc -l; }
# Waits until the editor says so.
complete() { local i; for i in $(seq 60); do ! grep -q '^small copy' "$home/log" || break; sleep .25; done; grep -o '^small copy: [0-9]*' "$home/log" | tail -1; : >"$home/log"; }
# Closed in the middle of the work, as if the computer had lost its power.
kill -9 $app; wait $app 2>/dev/null || true
rm -rf "$cache"; SWOOMO_STATS=1 target/release/swoomo-app --edit "$p" >>"$home/log" 2>&1 & app=$!
for _ in $(seq 400); do [ "$(pieces)" -lt 2 ] || break; sleep .02; done
kill -9 $app; wait $app 2>/dev/null || true
is "it was closed in the middle" "$(python3 -c "print(0 < $(pieces) < 6)")" True
export SWOOMO_STATS=1; open
is "a bar shows how far it is" "$(count "Preparing fast editing")" 1; shot 79-bar
is "the copy goes on where it was, and gets complete" "$(complete), $(($(pieces) > 5))" "small copy: 100, 1"
is "the sound has its wave" "$(find "$cache" -name 'system.wave' | wc -l)" 1; sleep .5; shot 80-pictures

# E6. The picture under the mouse.
row=$(high "$video"); at "$(s 5 12.02)" $row; sleep .5; shot 81-under-mouse
is "the mouse shows a picture with its time" "$(count 'Picture at 0:0[45]')" 1
at "$(s 9 12.02)" $((row - 38)); sleep .4; is "above the ruler too" "$(count 'Picture at 0:0[89]|Picture at 0:09')" 1
at $((W / 3)) $((H / 4)); sleep .3; is "and it goes with the mouse" "$(count 'Picture at')" 0

# Jumps to where the original is slow: it has a whole picture every 2 seconds.
jumps() { grep -c "^jump: .*from the $1" "$home/log" || true; }
before=$(jumps copy)
for i in 9.4 1.5 7.3 3.6 11.2 5.5 1.7 9.7 3.4 7.6; do click "$(s $i 12.02)" $row .1; done; key Escape; sleep .3
is "jumps show the copy first" "$(python3 -c "print($(jumps copy) - $before >= 8)")" True

# U3. The copies can be deleted, and the editor goes on without them.
target/release/swoomo export --size 720 "$p" "$home/with.mp4" >>"$home/log" 2>&1
press Settings; press Storage; sleep .4; shot 82-storage
is "the settings know the copies" "$(places state 'Delete copies' | cut -d' ' -f2)" ready
press "Delete copies"; sleep .6
is "and delete them" "$(find "$cache" -mindepth 1 | wc -l), $(places state 'Delete copies' | cut -d' ' -f2)" "0, grey"
key Escape; before=$(jumps original); for i in 9 2 7; do click "$(s $i 12.02)" $row .7; done; key Escape
is "without them, the original shows" "$(python3 -c "print($(jumps original) + $(jumps copy) > $before)"), $(now | cut -c1-3 | python3 -c "print(round(float(input())))")" "True, 7"
target/release/swoomo export --size 720 "$p" "$home/without.mp4" >>"$home/log" 2>&1
is "a video is the same with and without a copy" "$(cmp "$home/with.mp4" "$home/without.mp4" && echo same)" same
kill $app; wait $app 2>/dev/null || true; : >"$home/log"; open
is "the next time, they are made again" "$(complete), $(($(pieces) > 5))" "small copy: 100, 1"
sleep .8; is "and the bar goes when it is done" "$(count "Preparing fast editing")" 0
# Without a small copy at all, and with it again.
proxy="Small copy for fast editing (proxy)"
press Settings; press Editor; sleep .3; shot 84-switch; press "$proxy"; is "the small copy can be switched off" "$(setting small_copy)" False
key Escape; before=$(jumps copy); for i in 9.4 1.5 7.3 3.5; do click "$(s $i 12.02)" $row .5; done; key Escape
is "then no jump uses it" "$(($(jumps copy) - before)), $(now | cut -d. -f1)" "0, 3"
kill $app; wait $app 2>/dev/null || true; rm -rf "$cache"; : >"$home/log"; open; sleep 2
is "and none is made" "$(pieces), $(count "Preparing fast editing")" "0, 0"
is "the wave is there without it" "$(find "$cache" -name 'system.wave' | wc -l)" 1
press Settings; press Editor; press "$proxy"; key Escape
is "switched on again, it is made at once" "$(setting small_copy), $(complete), $(($(pieces) > 5))" "True, small copy: 100, 1"
if [ $small = 1 ]; then press Menu; else press "This recording"; fi
press "Delete this recording"; sleep .3; shot 83-delete; press "Move to the trash"; sleep .8
is "nothing stays of a deleted recording, but it is in the trash" "$([ -e "$p" ] && echo there), $(find "$cache" -mindepth 1 | wc -l), $(ls "$home/.local/share/Trash/files")" ", 0, demo.swoomo"

elif [ $part = film ]; then
# R17. A video of another program.
row=$(high "$video"); z() { s "$1" 12.02; }
# Waits until the picture is dark or light. Without the small copy, FFmpeg needs a
# moment for a jump.
turns() {
  local c n
  for n in $(seq 30); do c=$(tint $(places picture .5 .5)); [ "$c" != "$2" ] || break; sleep .1; done
  is "$1 (try $n)" "$c" "$2"
}
is "a film has no zooms, and nothing here is about a mouse" "$(count 'Zoom [0-9]'), $(count 'Cursor: settings'), $(count 'Clicks: settings')" "0, 0, 0"; shot 150-film
saved "its project says so too" 'z, e["auto_zoom"], c' "(None, False, [])"
is "it lies on the disk only once" "$(stat -c %h "$film")" 2
click "$(z 9)" $row; turns "a jump shows its picture" dark
click "$(z 3)" $row; turns "also back to a whole one" light
click "$(z 5)" $row; key Escape space; for _ in $(seq 30); do t=$(now); [ "${t%.*}" -lt 7 ] || break; sleep .1; done; key space
t=$(now); is "it plays ($t)" "$(python3 -c "print(7 <= $t < 8.5)")" True; turns "and shows the right picture" dark

click "$(z 3)" $row; key Escape z; sleep .3; shot 151-zoom
saved "Z zooms in, at a spot" 'len(z), z[0][0] < 3 < z[0][1], Z[0]["stay"]' "(1, True, True)"
is "there is no mouse to follow" "$(count 'Follow the mouse')" 0
before=$(get '(Z[0]["x"], Z[0]["y"])'); click $(places picture .15 .2)
is "the spot is chosen in the picture" "$([ "$(get '(Z[0]["x"], Z[0]["y"])')" != "$before" ] && echo yes)" yes
key Escape shift+z; is "no key brings automatic ones" "$(count 'There are no automatic zooms here'), $(get 'e["auto_zoom"]')" "1, False"; press "Close this message"
click "$(z 3)" $row; key Escape g; sleep .3; shot 152-glass
saved "a magnifying glass can only stay at a spot" 'I[0]["follow"]' False
is "and does not offer the mouse" "$(count 'Follows the mouse'), $(count 'Pull the glass in the picture to another spot, and its edge to make it larger.')" "0, 1"; key ctrl+z
key Escape; press "Zoom: settings"; sleep .2; shot 152-zooms
click "$(z 4)" $row; key c; click "$(z 8)" $row; key c; click "$(z 6)" $row; key Delete
saved "it can be cut" '[(round(i[0]), round(i[1])) for i in c]' "[(0, 4), (8, 12)]"
key Escape; click "$(s 5 8.02)" $row; turns "after the cut comes what is dark" dark

press "Sound: settings"; sleep .2; shot 153-sound
by "Volume: Sound" -40 0; saved "it can be quieter" '0 < S["microphone"] < .95' True; key ctrl+z

target/release/swoomo export --size original --fps 30 "$p" "$home/out.mp4" >>"$home/log" 2>&1
is "the video is as long as what is left" "$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$home/out.mp4" | cut -d. -f1)" 8
press Export; sleep .6; shot 154-export; is "the window for exports knows its size" "$(count 'Size: ')" 1; key Escape
is "a small copy is made as always" "$([ "$(find "$home/.cache/swoomo" -name '*.mkv' | wc -l)" -gt 3 ] && echo yes)" yes
if [ $small = 1 ]; then press Menu; else press "This video"; fi
# U8. As if there was no trash.
mkdir -p "$home/.local/share"; chmod 555 "$home/.local/share"
press "Remove from Swoomo"; sleep .3; shot 155-remove; press Remove; sleep .8
is "removed from Swoomo, the film itself stays" "$([ -e "$p" ] && echo there) $(stat -c %h "$film")" " 1"

elif [ $part = keyboard ]; then
# U1. The whole of it without a mouse. Tab goes to what can be pulled, and the
# arrow keys move that. The file with .focus says where Tab is.
focus() { cat "$home/places.focus" 2>/dev/null || true; }
reach() { # name, and the key if it is not Tab
  local n
  for n in $(seq 160); do
    x key "${2:-Tab}" sleep .05
    case $(focus) in "$1"*) return 0 ;; esac
  done
  echo "WRONG Tab does not reach \"$1\""; wrong=1
}
hold() { x keydown "$1" sleep "$2" keyup "$1" sleep .2; }
x mousemove --window "$w" 5 5
key Home Right Right; is "without a focus, the arrow keys move the white line" "$(now)" 2.0
key m; saved "a marker at the white line" 'm' "[(2.0, '')]"
key Escape; reach "Marker at 0:02.0"; shot 160-marker
key Right Right Right; saved "Tab reaches the marker, and the arrow keys move it" 'm[0][0] > 2' True
is "it keeps the focus" "$(focus | cut -c1-9)" "Marker at"
is "and the white line stays" "$(now)" 2.0
before=$(get 'e["markers"][0]["t"]'); key alt+Right; saved "with Alt in small steps" '0 < e["markers"][0]["t"] - '"$before"' < .1e9' True
before=$(get 'e["markers"][0]["t"]'); hold Right 1.2
saved "a key can be held" 'e["markers"][0]["t"] - '"$before"' > .3e9' True
key ctrl+z; saved "and that is one step for undo" 'e["markers"][0]["t"]' "$before"
key Escape; before=$(now); key Right; is "after Esc, the arrow keys move the white line again" "$(python3 -c "print(round($(now) - $before, 1))")" 1.0

reach "End of segment 1"; key Left Left Left; saved "the end of a segment" 'c[0][1] < 12' True; shot 161-segment
key ctrl+z ctrl+z ctrl+z Escape; saved "three presses are three steps" 'e["clips"] == [] or c[0][1] >= 11.9' True

reach "Zoom 1 from"; key Return; sleep .2; is "Enter chooses a zoom" "$(places state "Zoom 1 from" | cut -d' ' -f1)" on
reach "End of zoom 1"; before=$(get 'z and z[0][1]'); key Left Left; saved "its end" 'z[0][1] != '"$before" True; shot 162-zoom
key Escape Escape

key Home h; sleep .3; saved "a highlight" 'len(I)' 1; b=$(get 'box(0)')
reach "The chosen part of the picture"; key Left Up; saved "its frame moves" 'box(0)[0] < '"$b"'[0] and box(0)[1] < '"$b"'[1] and box(0)[2:] == '"$b"'[2:]' True; shot 163-highlight
b=$(get 'box(0)'); reach "Edge of the chosen part"; key Left Left Up Up; saved "and a corner of it" 'box(0)[2:] != '"$b"'[2:]' True
key Escape Escape ctrl+z

key Home t; sleep .3; key Escape; saved "a text" 'len(N)' 1; b=$(get 'put(0)')
reach "The chosen text or shape"; key Right Down; saved "it moves" 'put(0)[0] > '"$b"'[0] and put(0)[1] > '"$b"'[1]' True; shot 164-text
key Escape Escape

key Home Right Right Right Right shift+t; sleep .3; key Escape; saved "a title card" 'len(T), len(c)' "(1, 3)"
reach "Title card 1 of"; hold Right 1.6; saved "it moves between the segments" 'len(T), c[0][1] > 4.1 or len(c) == 2' "(1, True)"; shot 165-title
key Escape Escape

key f; [ "$(count 'Crop$')" != 0 ] || { reach "More tools"; key Return; }; reach Crop; key Return
sleep .5; is "Enter opens the crop and nothing more" "$(count 'What the crop keeps')" 1
reach "Edge of the crop"; key Down Down Tab Tab Right Right; shot 166-crop; reach "What the crop keeps" shift+Tab; key Left
key Return; saved "and the crop" '(lambda k: k and k["x"] > 0 and k["y"] > 0 and k["x"] + k["width"] < .999 and round(k["y"] + k["height"], 3) == 1)(e["crop"])' True
before=$(get 'e["crop"]'); [ "$(count 'Crop$')" != 0 ] || { reach "More tools"; key Return; }; reach Crop; key Return; sleep .5
reach "What the crop keeps"; key Left; reach Cancel; key Return; is "Enter on Cancel cancels" "$(count 'What the crop keeps') $(get 'e["crop"]')" "0 $before"

# A8.

x mousemove --window "$w" 5 5; key Escape Escape Home; reach "Sound: settings"; key Return; reach "Speak afterwards"; key Return
for _ in $(seq 60); do [ "$(places state Record | cut -d' ' -f2)" != ready ] || break; sleep .05; done
reach "One part"; key Return; reach "End of the part to speak"; key Left Left; shot 167-speak
reach Record; key Return; sleep 1; is "Enter counts down" "$(count '[123]$'), $(count 'Start again$')" "1, 1"
for _ in $(seq 100); do [ "$(count '\d:\d\d\.\d$')" = 0 ] || break; sleep .05; done; sleep .9; key space
for _ in $(seq 60); do [ "$(count 'Speak it again')" = 0 ] || break; sleep .05; done
saved "and Space keeps the new voice" 'len(V), used[0] > .5' "(1, True)"; before=$(get 'V[0]["to"]')
reach "End of new voice 1"; key Left; saved "the arrow keys pull its end" 'V[0]["to"] < '"$before" True
key Delete; saved "and Delete takes it away" 'len(V)' 0

elif [ $part = screen ]; then
# U1, U4. A screen of 1024x600. The editor fills it, and if someone makes the
# window smaller, nothing of it is beside the screen.
where_is() {
  eval "$(x getwindowgeometry --shell "$w" | grep -E '^(WIDTH|HEIGHT)=')"
  eval "$(x mousemove --window "$w" 0 0 sleep .1 getmouselocation --shell | grep -E '^(X|Y)=')"
}
where_is; is "the editor fills the screen" "$((X <= 1 && X + WIDTH >= 1023 && Y < 30 && Y + HEIGHT >= 598)) with $X $Y $WIDTH $HEIGHT" "1 with $X $Y $WIDTH $HEIGHT"
x mousemove --window "$w" 500 -12 sleep .1 click --repeat 2 --delay 80 1 sleep 1; where_is
shot 63-small-screen
is "the window is on the screen" "$((X >= 0 && Y >= 0 && X + WIDTH <= 1024 && Y + HEIGHT <= 600)) with $X $Y $WIDTH $HEIGHT" "1 with $X $Y $WIDTH $HEIGHT"
is "and nearly as large" "$((WIDTH > 960 && HEIGHT > 480))" 1
press "Computer sound: row"; is "also the last row can be reached" "$(count 'Mute$')" 1

else
# U4. Every size and everything that can stand in the settings. If a click does
# not reach all of it at once, it is scrolled from the top to the end.
case $part in small) sizes="720x480" ;; notebook) sizes="1024x600 1366x768" ;; middle) sizes="1920x1080" ;; tall) sizes="1080x1920" ;; large) sizes="3840x2160" ;; esac
k=${WINIT_X11_SCALE_FACTOR:-1}
# Turns the wheel somewhere. False if nothing moves any more. A text that shows
# under the mouse is no move, and neither is another order of the lines.
where_all() { grep -av Label "$1" | sort; }
further() { # x, y, number of the places before
  x mousemove --window "$w" "$1" "$2" sleep .03 click 5
  for _ in 1 2 3 4 5 6; do
    sleep .12
    [ "$(where_all "$home/places")" = "$(where_all "$home/at-$3")" ] || return 0
  done
  return 1
}
seen() { # a name for it
  local n=0 a b missing
  rm -f "$home"/at-*; cp "$home/places" "$home/at-0"
  missing=$(places cut "$W" "$H")
  if [ -n "$missing" ]; then
    read -r a b _ < <(places area "Width of the settings")
    for where in "$((a + 100 * k)) $((b + 120 * k))" "$((W - 20 * k)) $((b + 60 * k))" "$((20 * k)) $((H - 40 * k))"; do
      while [ $n -lt 60 ] && further $where $n; do n=$((n + 1)); cp "$home/places" "$home/at-$n"; done
      x click --repeat 40 --delay 4 4 sleep .15
    done
    missing=$(places cut "$W" "$H" "$home"/at-* | head -5)
  fi
  is "$W×$H: $1" "$missing" ""
}
for size in $sizes; do
  W=${size%x*} H=${size#*x}; size $W $H
  for g in Background Cursor Clicks "Pressed keys" Zoom Camera Sound Looks; do press "$g: settings"; seen "all of $g can be reached"; done
  shot "60-$size"
  press "Zoom 2 from"; press "Stay at a spot"; seen "all of a zoom"; key Escape ctrl+z
  key shift+z Home; sleep .4; key h; seen "all of a highlight"; key b; seen "all of a blur"; press Cover; seen "all of a cover"; shot "64-$size-items"; key Escape ctrl+z ctrl+z ctrl+z
  key g; seen "all of a magnifying glass"; press "Stays at a spot"; seen "all of one at a spot"; shot "64-$size-glass"; key Escape ctrl+z ctrl+z ctrl+z
  press "Ctrl+Shift+P at"; seen "all of a shortcut"; key Escape
  key t; sleep .3; key Escape; seen "all of a text"; shot "65-$size-text"; key Escape
  key Home shift+t; sleep .3; key Escape; seen "all of a title card"; shot "66-$size-title"; key Escape ctrl+z
  shapes; press Box; seen "all of a shape"; key Escape ctrl+z ctrl+z
  press "Segment 1 of"; seen "all of a segment"; key c; press "Segment 2 of"; seen "all of one of two segments"; key ctrl+z Escape
  press "Camera part 1"; key c; press "Camera part 2"; seen "all of a camera part"
  press "Screen and camera side by side (3)"; seen "all of a camera beside the screen"; key ctrl+z ctrl+z Escape
  key Home m; press "Marker at 0:00.0"; seen "all of a marker"; with ctrl "Segment 1 of"; seen "all of several things"; key Escape ctrl+z
  crop; sleep .3; seen "all of the crop"; key Escape
  key ctrl+slash; sleep .3; shot "61-$size-keys"; key Escape
  press Export; sleep .8; shot "62-$size-export"; press "Size: "; spot "Original, 640" >/dev/null; is "$W×$H: all of the sizes for a video" "$(places full '720p, 1280 × 720') $(places full 'Original, 640 × 360')" "yes yes"; key Escape
  press "Format: "; press GIF; sleep .5; press "How often it plays: "; spot "For ever" >/dev/null; is "$W×$H: all of a list for a GIF" "$(places full 'For ever') $(places full '5×')" "yes yes"; shot "67-$size-gif"; key Escape; press "Format: "; press "Video (MP4)"; key Escape
done
fi
if grep -i "panic\|error" "$home/log"; then wrong=1; fi
[ $wrong = 0 ] && echo finished

#!/usr/bin/env bash
# Uses the editor like a person does, with a made-up pointer and keyboard on
# invisible desktops: a simple one, and GNOME's window manager with the
# graphics card. What counts is what the editor saves in project.json.
# A second recording has a camera. Needs `cargo build --release --workspace`
# first. Takes about a minute and a half.
# With SWOOMO_PLACES the editor writes down where every control is, so `press`
# finds them by name.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${BOX:-}" ]; then
  logs=target/editor; mkdir -p $logs
  failed=0; jobs=()
  for box in x11 gnome; do for part in tools camera zooms several; do
    scripts/$box-box.sh "$0" $box $part >$logs/$box-$part.log 2>&1 & jobs+=($!)
  done; done
  for j in "${jobs[@]}"; do wait "$j" || failed=1; done
  for l in {x11,gnome}-{tools,camera,zooms,several}; do echo "$l: $(grep -c '^ok' $logs/$l.log) passed"; grep '^WRONG' $logs/$l.log || true; done
  [ $failed = 0 ] || echo "see $logs/"
  exit $failed
fi

app=; home=$(mktemp -d); trap 'kill $app 2>/dev/null; rm -rf "$home"' EXIT
export HOME=$home SWOOMO_PLACES=$home/places; unset XDG_CONFIG_HOME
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
shot() { [ "$1" != gnome ] || return 0; if [ "$look" = x11 ]; then ffmpeg -v error -y -f x11grab -video_size 1920x1080 -i "$DISPLAY" -frames:v 1 "target/editor/$1.png"; fi; }
look=$1 part=$2

if [ $part = camera ]; then what=(--camera --seconds 8); else what=(--seconds 12); fi
target/release/swoomo record --fake --system "${what[@]}" --name demo --folder "$home" >"$home/log" 2>&1
p=$home/demo.swoomo
target/release/swoomo-app --edit "$p" >>"$home/log" 2>&1 & app=$!
sleep 3; w=$(x search --onlyvisible --name Swoomo | tail -1)
x windowfocus --sync "$w" 2>/dev/null || true

# Everything is counted from the window's corner. The row of segments goes from
# 28 to 1252, and is 777 down.
# One command for a whole movement: starting many is slow and uneven.
at() { x mousemove --window "$w" "$1" "$2" sleep .1; }
click() { x mousemove --window "$w" "$1" "$2" sleep .1 click 1 sleep "${3:-.2}"; }
pull() { # from x, from y, to x, to y
  local steps=() i
  for i in 1 2 3 4 5 6 7 8; do steps+=(mousemove --window "$w" $(($1 + ($3 - $1) * i / 8)) $(($2 + ($4 - $2) * i / 8)) sleep .04); done
  x mousemove --window "$w" "$1" "$2" sleep .1 mousedown 1 sleep .2 "${steps[@]}" sleep .1 mouseup 1 sleep .3
}
key() { x key --delay 100 "$@"; sleep .18; }
# Left, top, width and height of the control with this name, or whose name
# starts like this.
area() {
  python3 - "$home/places" "$1" <<'P'
import sys
all = [l.rstrip("\n").split("\t") for l in open(sys.argv[1])]
good = [l for l in all if l[6] == sys.argv[2]] or [l for l in all if l[6].startswith(sys.argv[2])]
print(*(good[0][:4] if good else [0, 0, 0, 0]))
P
}
# Its middle.
spot() { area "$1" | (read -r x y w h; echo $((x + w / 2)) $((y + h / 2))); }
press() { click $(spot "$1"); }
# How many controls have a name that starts like this.
count() { grep -cP "\t$1" "$home/places" || true; }
# A click while Ctrl or Shift is held.
with() { x keydown "$1" mousemove --window "$w" $(spot "$2") sleep .1 click 1 sleep .1 keyup "$1" sleep .2; }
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
print(eval(sys.argv[2]))
P
}
row=777
# Where a second of a video of this length stands.
s() { python3 -c "print(round(28 + $1 / $2 * 1224))"; }

if [ $part = tools ]; then
click "$(s 4 12.02)" $row; key c
click "$(s 8 12.02)" $row; key c
saved "two cuts give three segments" 'len(c), [round(i[1]) for i in c]' "(3, [4, 8, 12])"
click "$(s 6 12.02)" $row; key Delete
saved "Delete takes out the middle one" '[(round(i[0]), round(i[1])) for i in c]' "[(0, 4), (8, 12)]"
shot 1-deleted
key ctrl+z; saved "undo" 'len(c)' 3
key ctrl+shift+z; saved "redo" 'len(c)' 2
click "$(s 4 8.02)" 809; saved "a click on what was cut brings it back" 'len(c)' 3
key ctrl+z; saved "and undo takes it out again" 'len(c)' 2

key s; at "$(s 2 8.02)" $row; sleep .2; shot 2-scissors; click "$(s 2 8.02)" $row; key Escape
saved "the scissors cut where they click" 'len(c), round(c[0][1])' "(3, 2)"
key ctrl+z

# The end of the first segment, one second to the left. The rest moves up.
pull $(($(s 4 8.02) - 5)) $row $(($(s 3 8.02) - 5)) $row
saved "an end can be pulled" 'round(c[0][1]), round(c[1][0])' "(3, 8)"
key ctrl+z; saved "one pull is one step" 'round(c[0][1])' 4
pull $(($(s 4 8.02) + 6)) $row $(($(s 2 8.02) + 6)) $row
saved "a start can be pulled back out" 'round(c[0][1]), round(c[1][0])' "(4, 6)"
key ctrl+z

click "$(s 6 8.02)" $row; key bracketright bracketright bracketright
saved "keys change the speed of the chosen segment" '[i[2] for i in c]' "[1.0, 2.0]"
shot 3-speed
key ctrl+z ctrl+z ctrl+z

key Home; key Right Right; key m
saved "a marker at the white line" 'm' "[(2.0, '')]"
pull $(($(s 2 8.02) + 5)) 746 $(($(s 3 8.02) + 5)) 746
saved "a marker can be moved" '[round(i[0]) for i in m]' "[3]"
click 1120 117 .3; x type --delay 40 intro; sleep .2; shot 4-marker
saved "a marker can be named" 'm[0][1]' "intro"
click "$(s 7 8.02)" 700; key Down
key Home Down Down c; saved "the arrow keys go past a zoom to the marker, and C cuts there" 'c[0][1] == m[0][0]' True
key ctrl+z
click $(($(s 3 8.02) + 8)) 746; key x; saved "a marker can be deleted" 'm' "[]"

press Crop; sleep .4; shot 5-crop
# The picture is 938 wide and 528 high, starting at 14, 110 or so.
pull 952 624 500 370; shot 6-crop; key Return
saved "a corner crops the picture" '[round(e["crop"][k], 1) for k in ("x", "y", "width", "height")]' "[0.0, 0.0, 0.5, 0.5]"
shot 7-cropped
key ctrl+z; saved "undo the crop" 'e["crop"]' None
press Crop; sleep .2; pull 952 624 500 370; key Escape; saved "Esc leaves the crop as it was" 'e["crop"]' None

# A long pull on a slider is one step.
before=$(get 'e["frame"]["padding"]'); key Escape; pull 1102 210 1190 210
is "a slider changes" "$([ "$(get 'e["frame"]["padding"]')" != "$before" ] && echo yes)" yes
key ctrl+z; saved "one pull on a slider is one step" 'e["frame"]["padding"]' "$before"

key plus plus plus plus; key End; shot 8-close
click 640 $row; key c; saved "cutting works when the timeline is close" 'len(c)' 3
key ctrl+z; key f

# Undo everything that is left: back to the untouched recording.
x key --delay 25 $(printf "ctrl+z %.0s" $(seq 40)); sleep .4
saved "all of it can be undone" 'c, m, e["crop"]' "([], [], None)"
x key --delay 25 $(printf "ctrl+shift+z %.0s" $(seq 60)); sleep .4
saved "and done again, with the last cut" 'len(c)' 3
key Home space; sleep 1; key space

# The wheel moves along the timeline, and with Ctrl it comes closer there.
click "$(s 7 8.02)" 700; key Home; at 640 $row
x keydown ctrl; for _ in 1 2 3 4 5; do x click 4; sleep .05; done; x keyup ctrl; sleep .4; shot 9-wheel
x click 5; x click 5; sleep .4; key f

# Click effects are lower down in the settings.
at 1120 500; x click --repeat 25 --delay 20 5; sleep .5; shot 10-clicks
# A narrow window shows the tools without their names, and all still works.
x windowsize "$w" 860 560; sleep .8; shot 11-narrow
key Home Right; key m; saved "a narrow window works too" '1.0 in [i[0] for i in m]' True
kill -0 $app && is "it still runs" yes yes
target/release/swoomo export --size 720 --fps 30 "$p" "$home/out.mp4" >>"$home/log" 2>&1
is "the video is as long as the segments" "$(ffmpeg -i "$home/out.mp4" 2>&1 | grep -o 'Duration: [0-9:.]*' | python3 -c "
t = input().split()[1].split(':'); print(round(float(t[1]) * 60 + float(t[2])))")" "$(get 'round(sum((i[1] - i[0]) / i[2] for i in c))')"

elif [ $part = zooms ]; then
# Z2, Z3, Z4. The automatic zooms go from 0 to 2.9, 5.9, 10 and 12 s. Their row is
# 829 down.
z() { s "$1" 12.02; }
click "$(z 7)" $row; key Home; shot 20-zooms
click "$(z 4)" 829; shot 21-zoom-menu; key Escape
saved "looking at a zoom changes nothing" 'z' None
click "$(z 4)" 829; key x
saved "X deletes a zoom, and the others stay" '[round(i[0], 0) for i in z], [round(i[1], 0) for i in z]' "([0.0, 6.0, 10.0], [3.0, 10.0, 12.0])"
click "$(z 4)" 829; shot 22-new
saved "a click on a free place adds one" '[(i[0] > 3, i[1] < 6, Z[1]["level"], Z[1]["stay"]) for i in z][1], len(z)' "((True, True, 2.0, False), 4)"
key Escape
pull $(($(z 5.9) - 5)) 829 $(($(z 5) - 5)) 829
saved "an end can be pulled" 'z[1][1]' 5.0
pull "$(z 4.3)" 829 "$(z 3.9)" 829
saved "a zoom can be moved" 'round(z[1][1] - z[1][0], 1) == 1.1, 4.5 < z[1][1] < 4.7' "(True, True)"
# The menu stands above the zoom, 304 wide.
m=$(z 4); click "$m" 829; click $((m + 70)) 741; sleep .3; shot 23-stay
saved "it can stay at a spot" 'Z[1]["stay"], len(z)' "(True, 4)"
before=$(get '(Z[1]["x"], Z[1]["y"])')
key Escape; click "$m" 829; click 300 300; shot 24-spot
is "the spot is chosen in the picture" "$([ "$(get '(Z[1]["x"], Z[1]["y"])')" != "$before" ] && echo yes)" yes
pull 535 432 300 300
saved "a corner of the frame changes the size" '3.5 < Z[1]["level"] < 4.5' True
key ctrl+z
click "$m" 829; click $((m + 46)) 777
saved "it can jump in at once" 'Z[1]["at_once"], Z[1]["level"]' "(True, 2.0)"
key Escape; shot 25-zoomed
key ctrl+z ctrl+z ctrl+z; saved "undo" 'Z[1]["stay"]' False
key Escape End; key z; saved "Z does not add one where one is" 'len(z)' 4
click "$(z 9)" 829; key x; key Home Right Right Right Right Right Right Right; key z; shot 26-key
saved "Z zooms in at the white line" 'len(z), z[2][0] < 7 < z[2][1]' "(4, True)"
key Escape
# Cuts before it leave it at its moment.
before=$(get 'z')
click "$(z 1)" $row; key c; click "$(z 2)" $row; key c; click "$(z 1.5)" $row; key x
saved "cuts leave the zooms at their moments" 'z, len(c)' "($before, 2)"
shot 27-cut
x key --delay 25 $(printf "ctrl+z %.0s" $(seq 25)); sleep .4
saved "all of it can be undone too" 'z, c' "(None, [])"
x key --delay 25 $(printf "ctrl+shift+z %.0s" $(seq 25)); sleep .4
saved "and done again" 'z, len(c)' "($before, 2)"
at 1120 500; x click --repeat 40 --delay 20 5; sleep .5; shot 28-panel
key Home space; sleep 2; key space; kill -0 $app && is "it still runs with zooms" yes yes

elif [ $part = several ]; then
# E7. The buttons beside Play. Two markers show where they led to.
for _ in 1 2 3; do press "One second on"; done; press "One picture on"; press "One picture on"; key m
press "One second back"; press "One picture back"; key m
saved "one second and one picture, back and on" '[round(i["t"] / 1e6) for i in e["markers"]]' "[2017, 3033]"
key Home; x mousemove --window "$w" $(spot "One second on") sleep .1 mousedown 1 sleep .8 mouseup 1 sleep .3; key m
saved "a button that is held goes on" 'len(m), 3 <= m[2][0] <= 8' "(3, True)"
key ctrl+z

# Z1. All automatic zooms go and come back, and mine stay.
is "there are automatic zooms" "$(count 'Zoom \d+ from')" 4
key shift+z; saved "one key hides all automatic zooms" 'e["auto_zoom"], z' "(False, None)"
is "none is left on the timeline" "$(count 'Zoom \d+ from')" 0; shot 30-hidden
click "$(s 8 12.02)" 829; key Escape
saved "a zoom of my own is not automatic" '[i["auto"] for i in Z], Z[3]["exact"]' "([True, True, True, False, True], True)"
is "and only this one shows" "$(count 'Zoom \d+ from')" 1
press Auto; saved "the button brings them back" 'e["auto_zoom"], len(Z)' "(True, 5)"
is "all of them show, and mine in its place" "$(count 'Zoom \d+ from')" 5; shot 31-back
press "Zoom 2 from"; key x shift+z; is "hidden again, one that was deleted stays away" "$(count 'Zoom \d+ from'), $(get 'len(Z)')" "1, 4"
key shift+z

# E1. The markers are at 2 and 3 s, two more come at 6 and 9 s.
key Home Right Right Right Right Right Right m Right Right Right m Escape
key shift+c; saved "it cuts at all markers at once" '[i[0] for i in c], len(m)' "([0.0, 2.0, 3.0, 6.0, 9.0], 4)"
is "exactly there" "$(get '[i["start"] for i in e["clips"][1:]] == [i["t"] for i in e["markers"]]')" True
key shift+c; is "a second time there is nothing to cut" "$(count 'It is cut at every marker already')" 1; press "Close this message"
key ctrl+z; saved "that was one step" 'c' "[]"
press "Marker  at 00:06.0"; press "Cut here"; saved "Cut here cuts only there" '[i[0] for i in c]' "[0.0, 6.0]"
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
a=($(spot "Segment 2 of")); b=($(spot "Segment 4 of"))
x mousemove --window "$w" "${b[0]}" 809 sleep .1 mousedown 1 sleep .1 mousemove --window "$w" $((b[0] - 40)) 800 sleep .1 mousemove --window "$w" "${a[0]}" 785 sleep .2; shot 34-box; x mouseup 1; sleep .3
key x; saved "a box takes what it touches" '[i[0] for i in c]' "[0.0, 9.0]"
key ctrl+z ctrl+a; shot 35-all; key x
is "one segment has to stay" "$(get 'len(c)'), $(count 'One segment has to stay')" "5, 1"
press "Close this message"; with ctrl "Segment 5 of"; key x; saved "all but one can go" '[i[0] for i in c]' "[9.0]"
key ctrl+z
press "Segment 1 of"; with ctrl "Marker  at 00:06.0"; with ctrl "Zoom 1 from"; shot 36-mixed; press "Delete all of these"
saved "different things go together" 'len(c), [i[0] for i in m], len(Z)' "(4, [2.0, 3.0, 9.0], 3)"
key ctrl+z; saved "and come back together" 'len(c), len(m), len(Z)' "(5, 4, 4)"
press "Marker  at 00:06.0"; key ctrl+a x; saved "Ctrl+A takes all like the one that is chosen" 'len(c), m' "(5, [])"
key ctrl+z

before=$(get 'c, m, z')
x key --delay 25 $(printf "ctrl+z %.0s" $(seq 30)); sleep .4
saved "all of it can be undone too" 'c, m, z, e["auto_zoom"]' "([], [], None, True)"
x key --delay 25 $(printf "ctrl+shift+z %.0s" $(seq 40)); sleep .4
saved "and done again" 'len(c), m' "(5, [])"
key ctrl+z; saved "as it was" 'c, m, z' "$before"
# The list of keys is half as high as the window, with 20 around it.
half() { python3 -c "a, b = '$(area Keys)'.split(), '$(area Close)'.split(); print(int(b[1]) + int(b[3]) - int(a[1]) + 40)"; }
key ctrl+slash; sleep .3; shot 37-keys; is "the list of keys takes half the height" "$(python3 -c "print(abs($(half) - 430) < 5)")" True
at 640 430; x click --repeat 15 --delay 20 5; sleep .5; shot 38-keys-end
is "and scrolls to its end" "$(python3 -c "print($(area 'This list' | cut -d' ' -f2) < $(area Close | cut -d' ' -f2))")" True
x windowsize "$w" 860 560; sleep .8; shot 39-keys-narrow; is "also in a small window" "$(python3 -c "print(abs($(half) - 280) < 5)")" True
press Close; is "a button closes it" "$(count 'This list')" 0; shot 40-narrow
key Home space; sleep 1; key space; kill -0 $app && is "it still runs with several" yes yes

else
# L5, L6: a recording with a camera. Its strip is 824 down, so the rest stands
# 32 higher. The picture goes from 14, 80 to 952, 608.
c() { s "$1" 8.02; }
click "$(c 7)" 745; key Home; shot 12-camera
click "$(c 2)" 824; shot 13-menu; key c; key 2
saved "C cuts the strip that was clicked last, and a key changes the new part" 'v, len(c)' "([(0.0, 'small'), (2.0, 'full')], 0)"
key s; click "$(c 4)" 824; key Escape
saved "the scissors cut the camera alone, into two equal parts" 'v, len(c)' "([(0.0, 'small'), (2.0, 'full'), (4.0, 'full')], 0)"
click "$(c 5)" 824; click 980 767
saved "the menu above a part changes it" 'v[2][1], len(c)' "('split', 0)"
click 1050 165; pull 1101 201 1186 201; sleep .3; shot 14-split
saved "side by side: the side and the width" 'e["camera"]["parts"][2]["first"], e["camera"]["parts"][2]["share"] > 0.5' "(True, True)"
key ctrl+z ctrl+z
pull "$(c 4)" 824 "$(c 3)" 824
saved "a border between two parts can be pulled" 'round(v[2][0]), len(v)' "(3, 3)"
click "$(c 5)" 824; key x; shot 15-hidden
saved "X hides the camera there" 'v' "[(0.0, 'small'), (2.0, 'full'), (3.0, 'screen')]"
click "$(c 5)" 824; click 758 767
saved "a click on the hidden part brings it back" 'v[2][1]' small
# E17 and E1 for the camera.
click "$(c 1)" 824; key Escape; with ctrl "Camera part 1"; with ctrl "Camera part 3"; key 3
saved "a key changes all parts that are chosen" '[i[1] for i in v]' "['split', 'full', 'split']"
key ctrl+z; key Home Right m; click "$(c 1.5)" 824; key shift+c
saved "Shift+C cuts the camera, if that was clicked last" '[i[0] for i in v], len(c)' "([0.0, 1.0, 2.0, 3.0], 0)"
key ctrl+z ctrl+z
key Escape Home; sleep .4; pull 868 524 104 158; shot 16-moved
saved "the small box can be dragged, and snaps to a corner" 'at(0)' "(0.0, 0.0, 0.26)"
saved "other parts keep their place" 'at(2)' "(1.0, 1.0, 0.26)"
pull 167 233 236 302; at 100 156; sleep .3; shot 17-larger
saved "a corner makes it larger, and the other one stays" '0.36 < at(0)[2] < 0.42, abs(at(0)[0]) + abs(at(0)[1]) < 0.01' "(True, True)"
click 1027 184; saved "it can be a circle" '[i["shape"] for i in cam["parts"]]' "['circle', 'square', 'square']"
at 700 400; sleep .3; shot 18-circle
click "$(c 5)" 745; key c; click "$(c 6)" 745; key x; sleep .3; shot 19-cut
saved "cuts in the video leave the camera at its moments" 'len(c), [round(i[0]) for i in v]' "(1, [0, 2, 3])"
x key --delay 25 $(printf "ctrl+z %.0s" $(seq 25)); sleep .4
saved "all of it can be undone too" 'v, c, at(0), cam["parts"][0]["shape"]' "([(0.0, 'small')], [], (1.0, 1.0, 0.26), 'square')"
x key --delay 25 $(printf "ctrl+shift+z %.0s" $(seq 25)); sleep .4
key Home space; sleep 2; key space; kill -0 $app && is "it still runs with a camera" yes yes
fi
grep -i "panic\|error" "$home/log" && wrong=1
exit $wrong

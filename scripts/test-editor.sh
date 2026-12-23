#!/usr/bin/env bash
# Uses the editor like a person does, with a made-up pointer and keyboard on
# invisible desktops: a simple one, and GNOME's window manager with the
# graphics card. What counts is what the editor saves in project.json.
# Needs `cargo build --release --workspace` first. Takes about a minute.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${BOX:-}" ]; then
  logs=target/editor; mkdir -p $logs
  scripts/x11-box.sh "$0" simple >$logs/simple.log 2>&1 & simple=$!
  scripts/gnome-box.sh "$0" gnome >$logs/gnome.log 2>&1 & gnome=$!
  failed=0
  wait $simple || failed=1
  wait $gnome || failed=1
  for l in simple gnome; do echo "$l: $(grep -c '^ok' $logs/$l.log) passed"; grep '^WRONG' $logs/$l.log || true; done
  [ $failed = 0 ] || echo "see $logs/simple.log and $logs/gnome.log"
  exit $failed
fi

app=; home=$(mktemp -d); trap 'kill $app 2>/dev/null; rm -rf "$home"' EXIT
export HOME=$home; unset XDG_CONFIG_HOME
wrong=0
is() { if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "WRONG $1: $2 instead of $3"; wrong=1; fi; }
x() { docker exec "$BOX" xdotool "$@"; }
# The simple desktop also gives pictures, to look at afterwards.
shot() { [ "$1" != gnome ] || return 0; if [ "$look" = simple ]; then ffmpeg -v error -y -f x11grab -video_size 1920x1080 -i "$DISPLAY" -frames:v 1 "target/editor/$1.png"; fi; }
look=$1

target/release/swoomo record --fake --system --seconds 12 --name demo --folder "$home" >"$home/log" 2>&1
p=$home/demo.swoomo
target/release/swoomo-app --edit "$p" >>"$home/log" 2>&1 & app=$!
sleep 3; w=$(x search --onlyvisible --name Swoomo | tail -1)
x windowfocus --sync "$w" 2>/dev/null || true

# Everything is counted from the window's corner. The row of segments goes from
# 28 to 1252, and is 777 down.
at() { x mousemove --window "$w" "$1" "$2"; sleep .1; }
click() { at "$1" "$2"; x click 1; sleep "${3:-.2}"; }
pull() { # from x, from y, to x, to y
  at "$1" "$2"; x mousedown 1; sleep .06
  for i in 1 2 3 4 5 6 7 8; do x mousemove --window "$w" $(($1 + ($3 - $1) * i / 8)) $(($2 + ($4 - $2) * i / 8)); sleep .03; done
  sleep .1; x mouseup 1; sleep .3
}
key() { x key "$@"; sleep .18; }
# Prints something from project.json, once it is saved. Times are in seconds.
get() { sleep .42; python3 - "$p" "$1" <<'P'
import json, sys, os
f = sys.argv[1] + "/project.json"
e = json.load(open(f)) if os.path.exists(f) else {"clips": [], "markers": [], "crop": None}
c = [(round(c["start"] / 1e9, 1), round(c["end"] / 1e9, 1), c["speed"]) for c in e["clips"]]
m = [(round(m["t"] / 1e9, 1), m["name"]) for m in e["markers"]]
print(eval(sys.argv[2]))
P
}
row=777
# Where a second of a video of this length stands.
s() { python3 -c "print(round(28 + $1 / $2 * 1224))"; }

click "$(s 4 12.02)" $row; key c
click "$(s 8 12.02)" $row; key c
is "two cuts give three segments" "$(get 'len(c), [round(i[1]) for i in c]')" "(3, [4, 8, 12])"
click "$(s 6 12.02)" $row; key Delete
is "Delete takes out the middle one" "$(get '[(round(i[0]), round(i[1])) for i in c]')" "[(0, 4), (8, 12)]"
shot 1-deleted
key ctrl+z; is "undo" "$(get 'len(c)')" 3
key ctrl+shift+z; is "redo" "$(get 'len(c)')" 2
click "$(s 4 8.02)" 809; is "a click on what was cut brings it back" "$(get 'len(c)')" 3
key ctrl+z; is "and undo takes it out again" "$(get 'len(c)')" 2

key s; at "$(s 2 8.02)" $row; sleep .2; shot 2-scissors; click "$(s 2 8.02)" $row; key Escape
is "the scissors cut where they click" "$(get 'len(c), round(c[0][1])')" "(3, 2)"
key ctrl+z

# The end of the first segment, one second to the left. The rest moves up.
pull $(($(s 4 8.02) - 5)) $row $(($(s 3 8.02) - 5)) $row
is "an end can be pulled" "$(get 'round(c[0][1]), round(c[1][0])')" "(3, 8)"
key ctrl+z; is "one pull is one step" "$(get 'round(c[0][1])')" 4
pull $(($(s 4 8.02) + 6)) $row $(($(s 2 8.02) + 6)) $row
is "a start can be pulled back out" "$(get 'round(c[0][1]), round(c[1][0])')" "(4, 6)"
key ctrl+z

click "$(s 6 8.02)" $row; key bracketright bracketright bracketright
is "keys change the speed of the chosen segment" "$(get '[i[2] for i in c]')" "[1.0, 2.0]"
shot 3-speed
key ctrl+z ctrl+z ctrl+z

key Home; key Right Right; key m
is "a marker at the white line" "$(get 'm')" "[(2.0, '')]"
pull $(($(s 2 8.02) + 5)) 746 $(($(s 3 8.02) + 5)) 746
is "a marker can be moved" "$(get '[round(i[0]) for i in m]')" "[3]"
click 1120 117 .3; x type --delay 40 intro; sleep .2; shot 4-marker
is "a marker can be named" "$(get 'm[0][1]')" "intro"
click "$(s 7 8.02)" 700; key Down
key Home Down c; is "the arrow keys go to the marker, and C cuts there" "$(get 'c[0][1] == m[0][0]')" True
key ctrl+z
click $(($(s 3 8.02) + 8)) 746; key x; is "a marker can be deleted" "$(get 'm')" "[]"

click 665 695 .6; shot 5-crop
# The picture is 938 wide and 528 high, starting at 14, 110 or so.
pull 952 624 500 370; shot 6-crop; key Return
is "a corner crops the picture" "$(get '[round(e["crop"][k], 1) for k in ("x", "y", "width", "height")]')" "[0.0, 0.0, 0.5, 0.5]"
shot 7-cropped
key ctrl+z; is "undo the crop" "$(get 'e["crop"]')" None
click 665 695 .4; pull 952 624 500 370; key Escape; is "Esc leaves the crop as it was" "$(get 'e["crop"]')" None

# A long pull on a slider is one step.
before=$(get 'e["frame"]["padding"]'); key Escape; pull 1102 210 1190 210
is "a slider changes" "$([ "$(get 'e["frame"]["padding"]')" != "$before" ] && echo yes)" yes
key ctrl+z; is "one pull on a slider is one step" "$(get 'e["frame"]["padding"]')" "$before"

key plus plus plus plus; key End; shot 8-close
click 640 $row; key c; is "cutting works when the timeline is close" "$(get 'len(c)')" 3
key ctrl+z; key f

# Undo everything that is left: back to the untouched recording.
for _ in $(seq 40); do x key ctrl+z; done; sleep .3
is "all of it can be undone" "$(get 'c, m, e["crop"]')" "([], [], None)"
for _ in $(seq 60); do x key ctrl+shift+z; done; sleep .3
is "and done again, with the last cut" "$(get 'len(c)')" 3
key Home space; sleep 1; key space

# The wheel moves along the timeline, and with Ctrl it comes closer there.
click "$(s 7 8.02)" 700; key Home; at 640 $row
x keydown ctrl; for _ in 1 2 3 4 5; do x click 4; sleep .05; done; x keyup ctrl; sleep .4; shot 9-wheel
x click 5; x click 5; sleep .4; key f

# Click effects are lower down in the settings.
at 1120 500; for _ in $(seq 25); do x click 5; done; sleep .5; shot 10-clicks
# A narrow window shows the tools without their names, and all still works.
x windowsize "$w" 860 560; sleep .8; shot 11-narrow
key Home Right; key m; is "a narrow window works too" "$(get '1.0 in [i[0] for i in m]')" True
kill -0 $app && is "it still runs" yes yes
target/release/swoomo export --size 720 --fps 30 "$p" "$home/out.mp4" >>"$home/log" 2>&1
is "the video is as long as the segments" "$(ffmpeg -i "$home/out.mp4" 2>&1 | grep -o 'Duration: [0-9:.]*' | python3 -c "
t = input().split()[1].split(':'); print(round(float(t[1]) * 60 + float(t[2])))")" "$(get 'round(sum((i[1] - i[0]) / i[2] for i in c))')"
grep -i "panic\|error" "$home/log" && wrong=1
exit $wrong

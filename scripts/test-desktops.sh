#!/usr/bin/env bash
# R9, C1. Uses the recording bar on KDE, Sway and Hyprland like a person does, and
# records there, with a made-up pointer on invisible desktops. Needs
# `cargo build --release --workspace` first. All at once, it takes about a minute.
# Pictures and logs are in target/desktops/. With names, such as sway, it does only
# those.
set -euo pipefail
cd "$(dirname "$0")/.."
logs=target/desktops
if [ -z "${BOX:-}" ]; then
  mkdir -p $logs; failed=0; jobs=(); all=("$@"); [ $# != 0 ] || all=(kde sway hyprland)
  for d in "${all[@]}"; do LOG=$logs/$d scripts/desktops-box.sh "$d" "$0" "$d" >$logs/"$d".log 2>&1 & jobs+=($!); done
  for j in "${jobs[@]}"; do wait "$j" || failed=1; done
  for d in "${all[@]}"; do echo "$d: $(grep -c '^ok' $logs/"$d".log) passed"; grep '^WRONG' $logs/"$d".log || true; done
  [ $failed = 0 ] || echo "see $logs/"
  exit $failed
fi

desktop=$1; home=${LOGS%/logs}/home; settings=$home/.config/swoomo/settings.json; videos=$home/Videos/Swoomo
export SWOOMO_PLACES=$home/places SWOOMO_STATS=1
mkdir -p "$videos" "${settings%/*}"
wrong=0
is() { if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "WRONG $1: $2 instead of $3"; wrong=1; fi; }
x() { docker exec "$BOX" xdotool "$@"; }
swoomo() { "$IN" target/release/swoomo "$@"; }
shot() { ffmpeg -nostdin -loglevel error -y -f x11grab -video_size 1920x1080 -i "$PICTURE" -frames:v 1 "$logs/$desktop-$1.png" || true; }
# How bright a spot of the screen is.
bright() { ffmpeg -nostdin -loglevel error -f x11grab -video_size 2x2 -i "$PICTURE+$1,$2" -frames:v 1 -f rawvideo -pix_fmt gray - | od -An -tu1 -N1 | tr -d ' '; }
start() { rm -f "$home"/places*; "$IN" target/release/swoomo-app "$@" >>"$LOGS/app" 2>&1 & appears; }
# Opens it again. A hidden one needs a new process, as on every Wayland.
again() { rm -f "$home/places.bar"; "$IN" target/release/swoomo-app >/dev/null 2>&1; appears; }
appears() { for _ in $(seq 60); do [ ! -s "$home/places.bar" ] || break; sleep .1; done; sleep 1.2; }
place() { python3 scripts/places.py "$home/places.bar" "$@"; }
spot() { place spot "$1" | cut -d' ' -f1,2; }
press() { x mousemove $(spot "$1") sleep .15 click 1; sleep "${2:-.7}"; }
has() { if grep -qF -- "	$1" "$home/places.bar"; then echo yes; else echo no; fi; }
# U3. Where the open settings are: above or below the bar, and at their button.
beside() {
  read -r b _ < <(spot Settings); read -r _ r _ h < <(place area Record); read -r l t _ _ < <(place area Theme); read -r a u w v < <(place area "Automatic zooms in new recordings")
  echo "$([ $((u + v)) -ge "$r" ] || echo above)$([ "$t" -le $((r + h)) ] || echo below) $((l <= b && b <= a + w))"
}
key() { python3 -c "import json; print(json.load(open('$settings')).get('$1'))"; }
# Something from the newest recording.
last() { python3 - "$(ls -td "$videos"/*.swoomo | head -1)" "$1" <<'P'
import json, sys
r = json.load(open(sys.argv[1] + "/recording.json"))
e = [json.loads(l) for l in open(sys.argv[1] + "/events.jsonl")]
at = [(e["x"], e["y"]) for e in e if e["e"] == "cursor"]
images = [e for e in e if e["e"] == "cursor_image"]
print(eval(sys.argv[2]))
P
}
# KDE asks which screen. The others are told by their settings.
allow() { if [ "$desktop" = kde ] && [ ! -e "$home/.config/swoomo/screen-token" ]; then sleep 2; shot asks; x mousemove 960 390 sleep .2 click 1; fi; }

# A window that always changes, and writes down what is typed into it.
"$IN" foot -T under sh -c "(while :; do date +%N; sleep .1; done) & read -r word; echo \$word >$home/typed; wait" >/dev/null 2>&1 & sleep 1
echo '{"setup_seen":true,"countdown":0,"theme":"light","microphone":false}' >"$settings"
start; shot bar
read -r a b w h < <(place area Record)
is "the bar is at the bottom middle" "$((a + w)) $((b + h))" "1485 1046"
ground="$((a - 6)) $((b + h + 4))"
# shellcheck disable=SC2086
is "it can be seen" "$(($(bright $ground) > 200))" 1
"$IN" foot -F -T newer >/dev/null 2>&1 & sleep 1.2; shot newer
# shellcheck disable=SC2086
is "not even a newer window over the whole screen covers it" "$(($(bright $ground) > 200))" 1
"$IN" pkill -f -- "-T newer" || true; sleep .5
x mousemove 700 400 sleep .1 click 1 sleep .3 type "hello"; x key Return; sleep .4
is "beside the bar, clicks and keys reach the window below" "$(cat "$home/typed" 2>/dev/null)" hello
press Settings; is "the settings open" "$(has Theme)" yes; is "above the bar, at their button" "$(beside)" "above 1"; press Dark; is "and work" "$(key theme)" dark; shot settings
press "Like the system"; x key Escape; sleep .6; is "Escape closes them" "$(has Theme)" no
press Camera 1.5; is "the camera shows itself" "$(grep '^camera' "$LOGS/app" | tail -1)" "camera on"; shot camera; press Camera
read -r a b < <(spot "Move the bar")
x mousemove "$a" "$b" sleep .1 mousedown 1 sleep .1 mousemove $((a - 80)) $((b - 200)) sleep .1 mousemove $((a - 150)) $((b - 400)) sleep .2 mouseup 1; sleep .5; shot pulled
read -r c d < <(spot "Move the bar"); is "the bar goes where it is pulled" "$((c - a)) $((d - b))" "-150 -400"
read -r a b < <(spot "Move the bar")
x mousemove "$a" "$b" sleep .1 mousedown 1 sleep .1 mousemove "$a" $((b - 50)) sleep .1 mousemove "$a" 60 sleep .2 mouseup 1; sleep .5
press Settings; is "pulled to the top, the settings open below it, at their button" "$(beside)" "below 1"; shot below; x key Escape; sleep .6
x mousemove "$a" 60 sleep .1 mousedown 1 sleep .1 mousemove "$a" 200 sleep .1 mousemove "$a" "$b" sleep .2 mouseup 1; sleep .5

# R3. On a still picture, which is the whole screen, without KDE's own question.
press Area 0; allow; sleep 2.5; shot area
x mousemove 300 200 sleep .2 mousedown 1 sleep .1 mousemove 600 400 sleep .1 mousemove 900 600 sleep .2 mouseup 1; sleep .5; shot area-chosen
x key Return; sleep 1.2; is "an area can be chosen" "$(python3 -c "import json; a = json.load(open('$settings'))['area']; print(a['rect'], a['screen'])" 2>&1 | tail -1)" "{'x': 300, 'y': 200, 'width': 600, 'height': 400} [1920, 1080]"
press Screen

press Record 0; allow; sleep 3
for i in 0 1 2 3 4; do x mousemove $((400 + 100 * i)) $((300 + 20 * i)); sleep .15; done
again; shot recording; press Stop 3; shot editor
is "a recording of the screen" "$(last "r['state'], r['sections'][0]['width'], r['sections'][0]['height']")" "('finished', 1920, 1080)"
is "the editor opens" "$("$IN" pgrep -fc -- "swoomo-app --edit")" 1
is "with the pointer beside the picture, at its places" "$(last "r['cursor'], all((400.0 + 100 * i, 300.0 + 20 * i) in at for i in range(5))")" "('separate', True)"
"$IN" pkill -f -- "--edit" || true; sleep .5

# A still picture, and in it the pointer, or not.
sees() {
  local dir; dir=$(ls -td "$videos"/*.swoomo | head -1)
  ffmpeg -nostdin -loglevel error -y -sseof -0.2 -i "$dir/media/screen-0001.mkv" -frames:v 1 -vf crop=40:40:1490:690 -f rawvideo -pix_fmt gray - | python3 -c "import sys; d = sys.stdin.buffer.read(); print('pointer' if max(d) - min(d) > 40 else 'nothing')"
}
x mousemove 1500 700
swoomo record --seconds 2 --name still >"$LOGS/still" 2>&1; is "the picture itself has no pointer" "$(sees)" nothing
if [ "$desktop" != kde ]; then
  SWOOMO_FAKE_POINTER=none swoomo record --seconds 2 --name old >"$LOGS/old" 2>&1
  is "an older desktop records it in the picture" "$(sees) $(last "r['cursor'], len(at), r['clicks']")" "pointer ('in_picture', 0, 'none')"
  is "and Swoomo says what is missing" "$(grep -c "the pointer is part of the picture here, so there are no automatic zooms" "$LOGS/old")" 1
  SWOOMO_FAKE_POINTER=lost swoomo record --seconds 2 --name lost >"$LOGS/lost" 2>&1
  is "if the pointer cannot be followed, it records nevertheless" "$(sees) $(last "r['state'], r['cursor']")" "pointer ('finished', 'in_picture')"
fi

# Nothing on the screen moves any more. Sway then loses its first picture.
"$IN" pkill foot || true; x mousemove 1500 700; again
press Area; press Area 2.5; x mousemove 100 100 sleep .2 mousedown 1 sleep .1 mousemove 300 300 sleep .1 mousemove 500 500 sleep .2 mouseup 1 sleep .5 key Return; sleep 1.2
is "an area of a still screen can be chosen" "$(python3 -c "import json; print(json.load(open('$settings'))['area']['rect'])")" "{'x': 100, 'y': 100, 'width': 400, 'height': 400}"
press Screen; press Record 4; again; press Stop 3; is "and recorded" "$(last "r['state'], len(r['sections'])")" "('finished', 1)"
"$IN" pkill -f -- "--edit" || true; sleep .5

if [ "$desktop" = sway ]; then
  # Its screen goes, and another one comes.
  again; sway() { "$IN" sh -c "SWAYSOCK=\$(ls -t \$XDG_RUNTIME_DIR/sway-ipc.*.sock | head -1) swaymsg $*" >/dev/null; }
  sway create_output; sleep .7
  # Two screens. The portal says only where the chosen one lies. The new one is in front.
  sway focus output X11-2; "$IN" foot sh -c "while :; do date +%N; sleep .1; done" >/dev/null 2>&1 & sleep 1
  rm -f "$home/.config/swoomo/screen-token"; echo "Monitor: X11-2" >"$home/screen"
  (sleep 1.2; for i in 0 1 2 3 4; do x mousemove $((400 + 100 * i)) $((300 + 20 * i)); sleep .15; done) &
  timeout 20 "$IN" target/release/swoomo record --seconds 3 --name second >"$LOGS/second" 2>&1 || true
  is "of two screens, it follows the pointer on the recorded one" "$(last "r['cursor'], all((400.0 + 100 * i, 300.0 + 20 * i) in at for i in range(5))")" "('separate', True)"
  "$IN" pkill foot || true; sleep .5
  sway output X11-1 disable; sleep 1.5
  "$IN" grim -o X11-2 "$home/other.png"; cp "$home/other.png" $logs/sway-other.png
  is "without its screen, the bar goes to another one" "$(($(ffmpeg -nostdin -loglevel error -i "$home/other.png" -vf crop=iw/2:60:iw/4:ih-90 -frames:v 1 -f rawvideo -pix_fmt gray - | od -An -v -tu1 -w1 | sort -n | tail -1) > 150))" 1
  sway output X11-1 enable; sway output X11-2 disable; sleep 1.5; shot moved
  read -r a b w h < <(place area Record)
  # shellcheck disable=SC2086
  is "and comes back" "$(($(bright $((a - 6)) $((b + h + 4))) > 20))" 1
fi
is "the app never fell over" "$(grep -c panicked "$LOGS/app")" 0
exit $wrong

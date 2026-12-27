#!/usr/bin/env bash
# Uses the recording bar like a person does, with a made-up pointer on invisible
# desktops: a simple one, GNOME's window manager with the graphics card, and the
# same on Wayland. The first two also try the settings, and there is a small
# screen. Needs `cargo build --release --workspace` first. All at once, it takes
# about a minute and a half. Pictures are in target/bar/. With names of parts,
# such as x11-settings, it does only those.
# With SWOOMO_PLACES the bar writes down where every control is, so `press`
# finds them by name.
set -euo pipefail
cd "$(dirname "$0")/.."
logs=target/bar
if [ -z "${BOX:-}" ]; then
  mkdir -p $logs
  failed=0; jobs=(); all=("$@"); [ $# != 0 ] || all=({x11,gnome,wayland}-bar {x11,gnome}-settings x11-small {x11,gnome}-nofile)
  for l in "${all[@]}"; do
    size=1920x1080; [ "$l" != x11-small ] || size=720x480
    no=; [ "${l#*-}" != nofile ] || no=1
    NO_FILE=$no SCREEN=$size scripts/"${l%-*}"-box.sh "$0" "$l" >$logs/"$l".log 2>&1 & jobs+=($!)
  done
  for j in "${jobs[@]}"; do wait "$j" || failed=1; done
  for l in "${all[@]}"; do echo "$l: $(grep -c '^ok' $logs/"$l".log) passed"; grep '^WRONG' $logs/"$l".log || true; done
  [ $failed = 0 ] || echo "see $logs/"
  exit $failed
fi

box=${1%-*} part=${1#*-}
app=; home=$(mktemp -d); trap 'kill $app 2>/dev/null || true; pkill -f -- "--edit $home" || true; chmod -R u+w "$home"; rm -rf "$home"' EXIT
export HOME=$home SWOOMO_PLACES=$home/places; unset XDG_CONFIG_HOME XDG_CACHE_HOME XDG_DATA_HOME
settings=$home/.config/swoomo/settings.json videos=$home/Videos/Swoomo
mkdir -p "$videos" "${settings%/*}"
wrong=0
is() { if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "WRONG $1: $2 instead of $3"; wrong=1; fi; }
x() { docker exec "$BOX" xdotool "$@"; }
start() {
  rm -f "$home"/places*
  SWOOMO_STATS=1 target/release/swoomo-app "$@" >>"$home/log" 2>&1 & app=$!
  for _ in $(seq 60); do [ ! -s "$home/places.bar" ] || break; sleep .1; done
  sleep 1.2
}
stop() { kill $app; wait $app 2>/dev/null || true; pkill -f -- "--edit $home" || true; }
shot() { ffmpeg -nostdin -loglevel error -y -f x11grab -video_size "$SCREEN" -i "${PICTURE:-$DISPLAY}" -frames:v 1 "$logs/$box-$part-$1.png" 2>/dev/null || true; }
# What the app says about the camera, because its light would be on.
light() { grep '^camera' "$home/log" | tail -1; }
editors() { pgrep -fc -- "--edit $home" || true; }
# R17. A film of another program: file, seconds, its picture, its sound.
film() {
  .deps/sw/bin/ffmpeg -nostdin -loglevel error -y -filter_complex "${3:-testsrc2=s=640x360:r=30}:d=$2[v];sine=440:r=8000:d=$2[a]" -map "[v]" -map "[a]" \
    -c:v libx264 -preset ultrafast -c:a "${4:-aac}" "$1"
}
# What became of one, from its project.
opened() { python3 -c "import json; p = '$videos/$1.swoomo/'; e, r = json.load(open(p + 'project.json')), json.load(open(p + 'recording.json')); print(r['source']['name'], len(r['sections']), e['auto_zoom'])" 2>&1 | tail -1; }
# Something from the settings.
key() { python3 -c "import json; print(json.load(open('$settings')).get('$1'))"; }

# Left, top, width and height on the screen of the control with this name, or
# whose name starts like this. Waits a little for it. A second word is the title
# of its window.
area() {
  python3 - "$home/places.bar.screen" "$@" <<'P'
import sys, time
file, name, *window = sys.argv[1:]
for _ in range(20):
    try:
        all = [l.rstrip("\n").split("\t") for l in open(file)]
    except OSError:
        all = []
    all = [l for l in all if len(l) == 9 and (not window or l[8] == window[0])]
    # Words that only stand there come last.
    all.sort(key=lambda l: l[7] == "Label")
    good = [l for l in all if l[6] == name] or [l for l in all if l[6].startswith(name)]
    if good:
        break
    time.sleep(.1)
else:
    print(f"nothing here is called {name}", file=sys.stderr)
print(*(good[0][:4] if good else [0, 0, 0, 0]))
P
}
# Its middle.
spot() { area "$@" | (read -r a b w h; echo $((a + w / 2)) $((b + h / 2))); }
# Clicks it: name, seconds to wait, title of the window.
press() { x mousemove $(spot "$1" ${3:+"$3"}) sleep .15 click 1; sleep "${2:-.7}"; }
# Texts in the popup that stand on top of each other. There should be none.
piled() {
  python3 - "$home/places.bar.screen" <<'P'
import sys
all = [l.rstrip("\n").split("\t") for l in open(sys.argv[1])]
all = [(*map(int, l[:4]), l[6]) for l in all if len(l) == 9 and l[7] == "Label" and l[8] != "root"]
for i, (x, y, w, h, one) in enumerate(all):
    for a, b, c, d, two in all[:i]:
        if min(x + w, a + c) - max(x, a) > 2 and min(y + h, b + d) - max(y, b) > 2:
            print(f" {one} on {two}", end="")
P
}
# yes if there is something with a name that starts like this.
has() { if grep -qF -- "	$1" "$home/places.bar.screen"; then echo yes; else echo no; fi; }

# U3. Where the open settings are: above or below the bar, and at their button.
beside() {
  read -r b _ < <(spot Settings); read -r _ r _ h < <(area Record); read -r l t _ _ < <(area Theme); read -r a u w v < <(area "Automatic zooms in new recordings")
  echo "$([ $((u + v)) -ge "$r" ] || echo above)$([ "$t" -le $((r + h)) ] || echo below) $((l <= b && b <= a + w))"
}

if [ "$box" = wayland ]; then
  # The bar's window covers the whole screen here. A minimised bar needs a new
  # process to come back.
  again() { rm -f "$home/places.bar"; target/release/swoomo-app --fake >/dev/null; for _ in $(seq 60); do [ ! -s "$home/places.bar" ] || break; sleep .1; done; sleep 1.5; }
  echo '{"setup_seen":true,"countdown":0}' >"$settings"
  export SWOOMO_KEYS=$home/swoomo-keys
  start --fake; is "no camera at first" "$(light)" ""
  press Settings; press Light; is "the settings open in the bar's own window" "$(key theme)" light
  is "above it, at their button" "$(beside)" "above 1"
  press Recording; is "and have their pages" "$(has 'Time to get ready before recording starts.')" yes; shot settings
  # C10. The keyboard needs a permission here. The made-up helper is there later.
  is "without shortcuts, nobody asks for a permission" "$(has 'This desktop needs your permission')" no
  press "Save the shortcuts that I press" 1; is "shortcuts need one on this desktop" "$(key keys) $(has 'This desktop needs your permission') $(has Copy)" "True yes yes"; shot permission
  printf '#!/bin/sh\necho ready 1\ncat >/dev/null\n' >"$SWOOMO_KEYS.new"; chmod +x "$SWOOMO_KEYS.new"; mv "$SWOOMO_KEYS.new" "$SWOOMO_KEYS"; sleep 3
  is "the question goes away by itself once somebody has allowed it" "$(has 'This desktop needs your permission')" no; shot permitted
  press General; press "Like the system"; x key Escape; sleep .5
  is "Escape closes them" "$(has 'Time to get ready before recording starts.')$(key theme)" nosystem
  read -r a b < <(spot "Move the bar")
  x mousemove "$a" "$b" sleep .1 mousedown 1 sleep .1 mousemove "$a" $((b - 50)) sleep .1 mousemove "$a" 60 sleep .2 mouseup 1; sleep .5
  press Settings; is "pulled to the top, the settings open below it, at their button" "$(beside)" "below 1"; shot below; x key Escape; sleep .6
  press Camera 2; is "camera on" "$(light)" "camera on"
  x key super+h; sleep 3.5; is "a minimised bar films nobody" "$(light)" "camera off"
  again; is "opening Swoomo again brings it back" "$(light)" "camera on"
  press Record 3; is "it closes before the recording" "$(light)" "camera off"
  again; press Stop 3; is "opening Swoomo again also shows the small bar, with Stop" "$(target/release/swoomo status 2>&1 | grep -c seconds) $(editors)" "0 1"
  is "nobody is filmed while the editor is open" "$(light)" "camera off"
  again; film "$home/Videos/My film.mp4" 3; press "Open a video"; press "My film.mp4" 3
  is "a video of this computer opens in the editor instead" "$(opened "My film") $(editors)" "My film.mp4 1 False 2"
  stop; export SWOOMO_FAKE_CAMERA=unplug:120
  start --fake; press Record 6; target/release/swoomo stop >/dev/null; sleep 3
  is "the bar says that the camera was unplugged" "$(ps -o args= -p $app | grep -o 'The camera was unplugged') $(editors)" "The camera was unplugged 0"
  x key super+h; sleep 1; again
  is "and still says so when it was minimised" "$(ps -o args= -p $app | grep -c -- "--done .* --note The camera was unplugged")" 1
  exit $wrong
fi

docker exec -d "$BOX" xcompmgr 2>/dev/null || true   # GNOME needs none
# Every visible window with this name: left, top, width, height. In one call,
# because each takes a while, and the countdown does not wait.
windows() {
  docker exec "$BOX" sh -c 'for w in $(xdotool search --onlyvisible --name "$0" 2>/dev/null); do xdotool getwindowgeometry --shell $w; done' "$1" |
    awk -F= '/^(X|Y|WIDTH)=/ { printf "%s ", $2 } /^HEIGHT=/ { print $2 " " }'
}
# The bar has three sizes: with names, only icons, and while it records.
bar() { windows '^Swoomo$' | grep -E ' (1118|684|482) 122 $' | head -1; }
panel() { windows '^Swoomo$' | grep -vE ' (1118|684|482) 122 $' || true; }
# Pulls something on the bar like a hand does, and says how far the bar moved:
# name, to the right, down, steps.
pull() {
  read -r a b < <(spot "$1"); read -r X Y _ < <(bar)
  # shellcheck disable=SC2046
  x $(python3 - "$a" "$b" "$2" "$3" "$4" <<'P'
import sys
x, y, dx, dy, n = map(int, sys.argv[1:])
c = [f"mousemove {x} {y} sleep .08 mousedown 1 sleep .05"]
for i in range(1, n + 1):
    t = i / n
    e = t * t * (3 - 2 * t)
    c.append(f"mousemove {max(0, round(x + dx * e))} {round(y + dy * e)} sleep .007")
print(" ".join(c), "sleep .1 mouseup 1 sleep .5")
P
  )
  read -r a b _ < <(bar); moved="$((a - X)),$((b - Y))"
}
# Light or dark: the bar's ground beside the button that closes it.
ground() {
  read -r X Y _ < <(bar)
  ffmpeg -nostdin -loglevel quiet -f x11grab -video_size 2x2 -i "$DISPLAY+$((X + 30)),$((Y + 70))" -frames:v 1 -f rawvideo -pix_fmt gray - |
    od -An -tu1 -N1 | awk '{ print ($1 < 60 ? "dark" : $1 > 190 ? "light" : $1) }'
}
recording() { target/release/swoomo status 2>&1 | grep -c seconds || true; }

if [ "$part" = bar ]; then
usual="401 958 1118 122 "
# Someone new, who uses the bar and never presses "Get started".
ears() { pactl list short source-outputs | wc -l; }
echo '{}' >"$settings"; start; shot welcome
is "nothing listens before the welcome page was seen" "$([ -n "$(panel)" ] && echo welcome) $(ears)" "welcome 0"
press Mic; is "using the bar closes it for good" "$(panel)$(key setup_seen)" True; press Mic 1
is "the microphone and the computer sound have live levels" "$(key microphone) $(ears)" "True 2"
# R7. With PulseAudio, muted speakers also mute what is recorded.
muted="The computer’s sound is muted"
pactl set-sink-mute silent 1; sleep 1.8; is "a muted computer is said" "$(has "$muted")" yes; shot muted
sleep 6; is "but not for ever" "$(has "$muted")" no
# shellcheck disable=SC2046
x mousemove $(spot Sound); sleep 1; is "its button can still tell" "$(has "$muted")" yes
press Sound; x mousemove 100 500; sleep 1; press Sound 2; is "and who switches it on hears it again" "$(has "$muted")" yes
pactl set-sink-mute silent 0; x mousemove 100 500; sleep 1.8; is "nothing is said about a computer that can be heard" "$(has "$muted")" no
stop; echo '{"setup_seen":true,"countdown":3}' >"$settings"

start
is "the bar is at the bottom middle" "$(bar)" "$usual"
for name in Screen Window Mic Camera Sound Countdown Record; do pull "$name" 60 -200 15; is "a pull at $name leaves it there" "$moved" 0,0; x key Escape; sleep .2; done
for by in "-250 -300 40" "300 -200 25" "180 -260 15" "-60 90 40"; do
  # shellcheck disable=SC2086
  pull "Move the bar" $by; is "the dots pulled by $by" "$moved" "$(echo "$by" | cut -d' ' -f1,2 | tr ' ' ,)"
done
pull "Move the bar" -2000 2000 40; is "past the corner it stays on the screen" "$(bar)" "-26 984 1118 122 "
stop; start; is "after a restart it is at the bottom again" "$(bar)" "$usual"
pull "Move the bar" -200 -300 20; is "it is somewhere else" "$moved" -200,-300
# shellcheck disable=SC2046
x mousemove $(spot "Move the bar") sleep .2 click --repeat 2 --delay 90 1; sleep .7
is "a double click brings it back" "$(bar)" "$usual"

for name in Settings Countdown "Choose a camera" Settings "Choose a microphone"; do
  press "$name"; read -r _ y _ h < <(panel); is "$name ends above the bar" $((y + h)) 1002; is "the bar stays" "$(bar)" "$usual"
done
press "Choose a microphone"; is "the same button closes it" "$(panel)" ""
press Settings; x mousemove 100 500 click 1; sleep .6; is "a click elsewhere closes it" "$(panel)" ""
press Settings; x key Escape; sleep .6; is "Escape closes it" "$(panel)" ""
press Projects 1; is "a button opens the window with all projects" "$(pgrep -c -P $app -f -- --projects)" 1; pkill -P $app -f -- --projects || true; sleep .5
press Mic; is "microphone off" "$(key microphone)" False; press Mic; is "microphone on" "$(key microphone)" True

mirror() { windows '^Swoomo camera$' | tr -d '\n'; }
is "no camera at first" "$(mirror)$(light)" ""
press Camera 1.5; is "camera on" "$(key camera)" True; is "it shows at the corner" "$(mirror)" "1658 916 252 154 "
shot camera
press Camera; is "camera off" "$(key camera) $(light)" "False camera off"; is "and gone" "$(mirror)" ""
press Camera 1.2
x windowminimize "$(x search --onlyvisible --name '^Swoomo$' | head -1)"; sleep 1
is "a minimised bar films nobody" "$(light)$(mirror)" "camera off"
target/release/swoomo-app >/dev/null; sleep 1.5; is "opening Swoomo again brings both back" "$(light) $(mirror)" "camera on 1658 916 252 154 "
press Record 1.5; is "it closes before the recording" "$(light)$(mirror)" "camera off"; is "the countdown is a small bar" "$(bar)" "719 958 482 122 "
press Cancel 1.2; is "Cancel brings the bar back" "$(bar)" "$usual"; is "nothing is recorded" "$(ls "$videos")" ""
pull "Move the bar" -200 -300 20; is "it goes where it is pulled" "$moved" -200,-300
press Record 4; target/release/swoomo-app >/dev/null; pactl set-sink-mute silent 1; sleep 1.8; is "also while it records" "$(has "$muted")" yes; shot muted-recording; pactl set-sink-mute silent 0
x key ctrl+alt+r; sleep 3; is "Record, and the shortcut stops it" "$(find "$videos" -name recording.json | wc -l)" 1
is "with the camera" "$(find "$videos" -name 'camera-0001.mkv' -size +100k | wc -l)" 1
is "it stays off while the editor is open" "$(editors) $(light)" "1 camera off"
read -r a b w h < <(windows ' - Swoomo$'); is "the editor opens as large as the screen ($a $b $w $h)" "$((w >= 1900 && h >= 1000))" 1; shot editor
target/release/swoomo-app >/dev/null; sleep 1.5; is "back from the editor, the bar is at the bottom" "$(bar)" "$usual"
stop

# Pulls the camera's plug about three seconds into a recording of about six.
export SWOOMO_FAKE_CAMERA=unplug:200
start; press Record 9; x key ctrl+alt+r; sleep 2.5
last=$(ls -td "$videos"/*.swoomo | head -1)
report() { python3 -c "import json; r = json.load(open('$XDG_RUNTIME_DIR/swoomo/last.json')); print($1)"; }
is "an unplugged camera does not end the recording" "$(report "r['ended'], 4.5 < r['seconds'] < 8")" "stopped True"
n=$(ffprobe -v error -count_packets -show_entries stream=nb_read_packets -of csv=p=0 "$last/media/camera-0001.mkv" | tr -d ,)
is "its $n pictures until then are kept" "$((n > 50 && n < 150))" 1
is "one message says so" "$(report "len(r['warnings']), 'unplugged' in r['warnings'][0]")" "1 True"
is "above the bar, and not in the editor" "$([ -n "$(panel)" ] && echo yes) $(editors)" "yes 0"
shot unplugged
fi

if [ "$part" = settings ]; then
# Programs of the desktop: one that opens folders, and the one that knows the
# theme and lets the user choose a folder.
mkdir -p "$home/bin" "$home/My videos" "$home/locked"; chmod 500 "$home/locked"
printf '#!/bin/sh\necho "$1" >>"%s/opened"\n' "$home" >"$home/bin/xdg-open"; chmod +x "$home/bin/xdg-open"; export PATH=$home/bin:$PATH
portal() { target/release/test-portal "$@"; }
portal dark >"$home/portal" 2>&1 & sleep .4
echo '{"setup_seen":true,"countdown":0}' >"$settings"
start; is "the bar is dark like the desktop" "$(ground)" dark
portal light; sleep .5; is "a lighter desktop makes it light at once" "$(ground)" light; shot light

press Settings; at=$(panel); is "the settings have their full size" "$(echo "$at" | cut -d' ' -f3-)" "730 530 "
press Dark .5; is "dark, whatever the desktop says" "$(ground) $(key theme)" "dark dark"
press "Like the system" .5; is "like the desktop again" "$(ground) $(key theme)" "light system"
portal dark; sleep .5; is "also while the settings are open" "$(ground)" dark
for p in "Recording:Time to get ready before recording starts." "Editor:Side panel and timeline" "Shortcuts:In the editor" "Storage:No recordings" "About:Version" "General:Theme"; do
  press "${p%%:*}" .6 Swoomo; is "the page ${p%%:*}, and nothing jumps" "$(has "${p#*:}")$(piled) $(panel)" "yes $at"; shot "${p%%:*}"
done

# U5. By hand, and everything changes at once.
press "Language: "; press Deutsch 1; shot german
is "German is chosen" "$(key language) $(has Allgemein) $(has Aufnehmen) $(portal menu)" "german yes yes [Aufnahme starten] [Swoomo öffnen] [Beenden]"
press "Sprache: "; press English 1; is "and English again" "$(key language) $(has Record) $(portal menu)" "english yes [Start recording] [Open Swoomo] [Quit]"

portal folder "$home/My videos"; press Change 1.5
is "the desktop's own window chooses a folder" "$(grep -c 'a folder$' "$home/portal") $(key folder)" "1 $home/My videos"
is "and the settings stay open" "$(panel)" "$at"
portal folder "$home/locked"; press Change 1.5
is "a folder that cannot be written is not taken" "$(has "Swoomo cannot save anything in locked") $(key folder)" "yes $home/My videos"
portal folder; press Change 1.5; is "choosing nothing changes nothing" "$(grep -c cancelled "$home/portal") $(key folder)" "1 $home/My videos"
press "Automatic zooms in new recordings"; is "automatic zooms off" "$(key auto_zoom)" False

# C10. Off at first. X11 needs no permission. The keys of the recorder itself are
# not saved, and no letter ever is.
press Recording .6 Swoomo; is "nobody saves shortcuts at first" "$(key keys) $(key keys_alone)" "False False"
press "Save the shortcuts that I press"; press "Also keys that are pressed alone" 1; is "both can be switched on" "$(key keys) $(key keys_alone) $(has 'This desktop needs your permission') $(panel)" "True True no $at"; shot keys

press Shortcuts .6 Swoomo
press Ctrl+Alt+R; x key ctrl+alt+r; sleep .8
is "someone who presses new keys can press the old ones too" "$(key toggle_key) $(recording)" "Ctrl+Alt+R 0"
press Ctrl+Alt+R; x key ctrl+shift+j; sleep .8; is "new keys" "$(key toggle_key)" Ctrl+Shift+J
press Ctrl+Alt+P; x key ctrl+shift+j; sleep .8; is "but not the same ones for both" "$(key pause_key) $(has "Ctrl+Shift+J cannot be")" "Ctrl+Alt+P yes"
press Ctrl+Alt+P; x key Escape; sleep .5; is "Escape keeps the keys, and the settings open" "$(key pause_key) $(panel)" "Ctrl+Alt+P $at"
x key Escape; sleep .5; is "the next Escape closes them" "$(panel)" ""
x key ctrl+alt+r; sleep 1; is "the old keys do nothing" "$(recording)" 0
x key ctrl+shift+j; sleep 3; x key ctrl+s; x type --delay 40 "My secret word"; x key Escape; sleep .6; is "the new ones record" "$(recording)" 1; x key ctrl+shift+j; sleep 2.5
is "into the new folder" "$(find "$home/My videos" -name recording.json | wc -l) $(ls "$videos")" "1 "
is "with the shortcuts only" "$(cat "$home/My videos/"*.swoomo/events.jsonl | python3 -c "import json, sys; print(['+'.join(e['keys']) for e in map(json.loads, sys.stdin) if e.get('keys')])")" "['Ctrl+S', 'Esc']"
is "without automatic zooms" "$(python3 -c "import glob, json; print(json.load(open(glob.glob('$home/My videos/*.swoomo/project.json')[0]))['auto_zoom'])")" False
target/release/swoomo-app >/dev/null; sleep 1.5; press Settings; press Storage .8 Swoomo
is "Storage counts it" "$(has "1 recording, ")" yes; press "Open folder"; is "and opens its folder" "$(cat "$home/opened" 2>/dev/null)" "$home/My videos"

# What the settings in the editor's window do, which is another program.
tell() { python3 -c 'import socket, sys; s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall(sys.argv[2].encode() + b"\n"); print(s.makefile().readline().strip())' "$XDG_RUNTIME_DIR/swoomo/app.sock" "$1"; }
x key Escape; tell free-keys >/dev/null; x key ctrl+shift+j; sleep 1; is "another window can borrow the keys" "$(recording)" 0
is "and gives them back" "$(tell take-keys)" '{"way":"working"}'
python3 - "$settings" <<'P'
import json, os, sys
s = json.load(open(sys.argv[1]))
s.update(theme="light", toggle_key="Ctrl+Alt+K")
json.dump(s, open(sys.argv[1] + ".new", "w"))
os.rename(sys.argv[1] + ".new", sys.argv[1])
P
sleep .7; is "what it changes shows here at once" "$(ground)" light
tell free-keys >/dev/null; sleep 4; mv "$home/My videos" "$home/gone"
x key ctrl+alt+k; sleep 1; is "a folder that is gone is said" "$(has "Your folder for recordings is not there")" yes
sleep 2; is "its new keys work, after it borrowed them for too long" "$(recording)" 1; x key ctrl+alt+k; sleep 2.5
is "and the usual folder is used" "$(find "$videos" -name recording.json | wc -l)" 1
target/release/swoomo-app >/dev/null; sleep 1.5; press Settings; press General .6 Swoomo
is "the settings say so too" "$(has "This folder is not there")" yes; shot gone
press "Usual folder"; is "back to the usual folder" "$(key folder) $(has "This folder is not there")" "None no"

# R17. Videos of this computer.
x key Escape; sleep .5; film "$home/My film.mp4" 4; n=$(editors)
portal folder; press "Open a video" 1.5; is "the desktop's own window asks for a video, and choosing nothing changes nothing" "$(tail -2 "$home/portal" | tr '\n' ' ')$([ -n "$(bar)" ] && echo shown)" "asked: Open a video, a file answered: cancelled shown"
printf 'This is no video.\n' >"$home/notes.mp4"; portal folder "$home/notes.mp4"; press "Open a video" 1.8
is "what is no video says so" "$(has "This is not a video, or it is damaged")$([ -n "$(bar)" ] && echo shown) $(ls "$videos" | grep -c notes)" "yesshown 0"; shot no-video
# U10. The report has the error, and nothing that says whose computer this is.
press "Report a problem" 3; is "the message leads to a report" "$(has "Swoomo sends nothing.") $(has "Swoomo $(target/release/swoomo --version | cut -d' ' -f2), ")" "yes yes"; shot report
report=$(target/release/swoomo report)
is "with this error" "$(grep -c "  bar: this is not a video, or it is damaged" <<<"$report")" 1
is "without any names" "$(grep -icF -e "$home" -e "${home##*/}" -e notes -e "$(id -un)" -e "$(uname -n)" -e "$HOME" -e "My film" <<<"$report" "$home/.config/swoomo/errors.json" - || true)" "$home/.config/swoomo/errors.json:0
(standard input):0"
press "With the last errors"; is "the errors can be left out" "$(has "Swoomo sends nothing.") $(grep -c "Last errors" "$home/places.bar.screen")" "yes 0"
press Copy; is "it is copied" "$(has "Copied. Now paste it at GitHub")" yes; shot report-copied
press "Open GitHub"; is "GitHub opens where problems are told" "$(tail -1 "$home/opened")" "https://github.com/abxDEV111/swoomo/issues/new?template=problem.yml"
press About; is "and the way back" "$(has "Something does not work?")" yes; x key Escape; sleep .5
portal folder "$home/My film.mp4"; press "Open a video" 3.5
is "a video opens in the editor, without zooms" "$(opened "My film") $(($(editors) - n))" "My film.mp4 1 False 1"; shot film
is "it is not copied" "$(stat -c %h "$home/My film.mp4")" 2
[ "$box" = gnome ] || is "and the bar makes room" "$(bar)" ""
# A long one takes a while. Its helpers stand still here, so nothing depends on
# how fast this computer is.
film "$home/long.mkv" 3000 color=s=64x64:r=1 pcm_s16le
target/release/swoomo-app >/dev/null; sleep 1.5; portal folder "$home/long.mkv"; press "Open a video" 0
for _ in $(seq 100); do ! pkill -STOP -P $app -f ffmpeg || break; sleep .01; done; sleep .5
is "a long one takes a while, and the bar says so" "$(has "Opening the video") $(portal menu)" "yes [Cancel] [Open Swoomo] [Quit]"; shot opening
press Cancel 1; is "Cancel leaves nothing of it" "$(ls "$videos" | grep -c long) $([ -n "$(bar)" ] && echo shown)" "0 shown"

# The menu of its icon in the desktop's top bar.
is "the icon's menu has only the usual things" "$(portal menu)" "[Start recording] [Open Swoomo] [Quit]"
state() { target/release/swoomo status 2>/dev/null | python3 -c 'import json, sys; print(json.load(sys.stdin)["state"])' || echo none; }
portal press "Start recording"; sleep 3; is "it starts a recording" "$(state) $(portal menu)" "recording [Stop recording] [Pause] [Open Swoomo]"
portal press Pause; sleep .7; is "Pause pauses it" "$(state) $(portal menu)" "paused [Stop recording] [Resume] [Open Swoomo]"
portal press Resume; sleep .7; is "Resume goes on" "$(state) $(portal menu)" "recording [Stop recording] [Pause] [Open Swoomo]"
portal press "Stop recording"; sleep 2.5; is "Stop recording saves it" "$(find "$videos" -name recording.json | wc -l) $(portal menu)" "3 [Start recording] [Open Swoomo] [Quit]"
# GNOME also counts minimised windows as visible.
[ "$box" = gnome ] || is "and the bar stays away" "$(bar)" ""
portal press "Open Swoomo"; sleep 1.5; is "Open Swoomo does" "$([ -n "$(bar)" ] && echo shown)" shown
portal press Quit; sleep 1; is "Quit ends it" "$(kill -0 $app 2>/dev/null && echo runs)" ""
fi

# R9. The file of this screen in /tmp is missing. The bar once believed then that
# this is Wayland, and stood at the top left.
if [ "$part" = nofile ]; then
usual="401 958 1118 122 "
is "there is no file for this screen" "$([ -e "/tmp/.X11-unix/X${DISPLAY#:}" ] && echo there)" ""
is "it is found nevertheless" "$(target/release/swoomo sources | grep -c '^screen .*(1920x1080')" 1
echo '{"setup_seen":true,"countdown":0}' >"$settings"; start; shot bar
is "the bar is at the bottom middle" "$(bar)" "$usual"
press Settings; read -r a y w h < <(panel); shot above; is "the settings end above the bar" $((y + h)) 1002
read -r b _ < <(spot Settings); is "with its middle at the button" "$((a + w / 2))" "$b"; x key Escape; sleep .5
pull "Move the bar" 0 -900 30; read -r X Y W H < <(bar); is "the bar can go to the top" "$((Y < 60))" 1
press Settings; read -r a y w h < <(panel); shot below; is "the settings are below the bar then" "$y" $((Y + 96)); read -r b _ < <(spot Settings); is "with its middle at the button there too" "$((a + w / 2))" "$b"; x key Escape; sleep .5
x key ctrl+alt+r; sleep 3; is "the shortcut records" "$(recording)" 1; x key ctrl+alt+r; sleep 2.5
is "as on every X11" "$(python3 -c "import glob, json; r = json.load(open(glob.glob('$videos/*.swoomo/recording.json')[0])); print(r['state'], r['backend'], r['cursor'])")" "finished x11 separate"
fi

if [ "$part" = small ]; then
usual="18 358 684 122 "
echo '{"setup_seen":true,"countdown":5,"theme":"light"}' >"$settings"
start; shot bar; is "the bar fits, with icons only" "$(bar)" "$usual"; is "and is light" "$(ground)" light
# shellcheck disable=SC2046
x mousemove $(spot Camera); sleep 1.2; is "an icon says what it is" "$(grep -c "	Camera	Label	root" "$home/places.bar.screen")" 1
for name in "Choose a microphone" "Choose a camera" Countdown Settings; do
  press "$name"; read -r a b w h < <(panel); is "$name fits above it" "$((a >= 0 && b >= 0 && a + w <= 720 && b + h <= 402))$(piled)" 1
done
shot settings
for p in "Recording:Time to get ready before recording starts." "Editor:Side panel and timeline" "Shortcuts:In the editor" "Storage:No recordings" "About:Version" "General:Theme"; do
  press "${p%%:*}" .5 Swoomo; is "the page ${p%%:*}" "$(has "${p#*:}")$(piled)" yes; shot "${p%%:*}"
done
x mousemove 450 260 click --repeat 12 --delay 30 5; sleep .6; shot scrolled
press "Automatic zooms in new recordings"; is "the end of a page can be reached" "$(key auto_zoom)" False
mkdir -p "$home/Big disk"
press Change 1; is "without the desktop's own window for folders, there is a list" "$(has "Choose a folder for recordings")" yes
press "One folder up"; shot folders; press "Big disk"; press "Use this folder"; is "a folder can be chosen there" "$(key folder)" "$home/Big disk"
x key Escape; sleep .5
mkdir -p "$home/films"; film "$home/films/My film.mp4" 3; press "Open a video" 1; shot videos
press films; press "My film.mp4" 3; is "a video can be chosen in a list, too" "$(find "$home/Big disk" -name 'My film.swoomo' | wc -l) $(editors)" "1 1"
pkill -f -- "--edit $home" || true; target/release/swoomo-app >/dev/null; sleep 1.5
pull "Move the bar" 5 -180 20; is "it can be pulled" "$moved" 5,-180
press Settings; read -r a b w h < <(panel); is "with little room, the settings cover the bar" "$((a >= 0 && b >= 0 && a + w <= 720 && b + h <= 480 && h > 400))" 1; shot covered
x key Escape; sleep .5
# shellcheck disable=SC2046
x mousemove $(spot "Move the bar") sleep .2 click --repeat 2 --delay 90 1; sleep .7; is "a double click brings it back" "$(bar)" "$usual"
press Record 1.5; is "the countdown fits" "$(bar)" "119 358 482 122 "; shot countdown
press Cancel 1.2; is "Cancel brings the bar back" "$(bar)" "$usual"
fi
exit $wrong

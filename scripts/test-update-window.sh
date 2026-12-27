#!/usr/bin/env bash
# U9. The part of scripts/test-update.sh with windows: the first start of a file that
# somebody has downloaded, the card above the bar, Settings › About, and the window
# with all projects. It uses the real AppImage, and a home folder of its own.
# Pictures are in target/update/.
set -euo pipefail
box=$1 logs=$PWD/target/update at=${SWOOMO_UPDATE_FROM%/good/latest.json}
home=$(mktemp -d); trap 'pkill -f -- "$home" || true; pkill -P $$ || true; sleep .5; rm -rf "$home"' EXIT
export HOME=$home SWOOMO_PLACES=$home/places SWOOMO_UPDATE_FROM=$at/slow/latest.json; unset XDG_CONFIG_HOME XDG_CACHE_HOME XDG_DATA_HOME
place=$home/.local/lib/swoomo known=$home/.config/swoomo/versions.json
mkdir -p "$home/Downloads" "$home/Videos/Swoomo"
file=$home/Downloads/Swoomo-x86_64.AppImage; cp "${PACKAGES:-target/package}"/Swoomo-*.AppImage "$file"
now=$("$file" --version); now=${now#swoomo }
[ "$box" = gnome ] || docker exec -d "$BOX" xcompmgr 2>/dev/null || true
is() { if [ "$2" = "$3" ]; then echo "ok      $1"; else echo "not ok  $1: $2 instead of $3"; shot wrong; tail -5 "$home/log"; exit 1; fi; }
x() { docker exec "$BOX" xdotool "$@"; }
shot() { ffmpeg -nostdin -loglevel error -y -f x11grab -video_size "${SCREEN:-1920x1080}" -i "${PICTURE:-$DISPLAY}" -frames:v 1 "$logs/$box-$1.png" 2>/dev/null || true; }
screen=$home/places.bar.screen
has() { cut -f7 "$screen" 2>/dev/null | grep -qF -- "$1" && echo yes || echo no; }
# Waits until it shows, or no longer: text, seconds, yes or no.
soon() { for _ in $(seq $(($2 * 10))); do [ "$(has "$1")" != "${3:-yes}" ] || break; sleep .1; done; has "$1"; }
press() {
  read -r a b _ < <(python3 - "$screen" "$1" <<'P'
import sys
all = [l.rstrip("\n").split("\t") for l in open(sys.argv[1])]
all = sorted((l for l in all if len(l) == 9), key=lambda l: l[7] == "Label")
good = [l for l in all if l[6] == sys.argv[2]] or [l for l in all if l[6].startswith(sys.argv[2])]
print(*((int(good[0][0]) + int(good[0][2]) // 2, int(good[0][1]) + int(good[0][3]) // 2) if good else (0, 0)))
P
)
  x mousemove "$a" "$b" sleep .15 click 1; sleep "${2:-.6}"
}
start() { rm -f "$home"/places*; "$@" >>"$home/log" 2>&1 & for _ in $(seq 100); do [ ! -s "$screen" ] || break; sleep .1; done; sleep 1; }
get() { python3 -c "import json; v = json.load(open('$known')); print(eval('v$1'))"; }
set_() { python3 -c "import json; v = json.load(open('$known')); v.update($1); open('$known.new', 'w').write(json.dumps(v)); import os; os.rename('$known.new', '$known')"; sleep .5; }
version() { "$home/.local/bin/swoomo" --version; }
# Files of ours that still run: none may stay behind after a new start.
running() { for p in /proc/[0-9]*; do readlink "$p/exe" 2>/dev/null; done | grep "^$home" | sort -u | sed 's|.*/||' | tr '
' ' '; }

start "$file"
is "a file that somebody has downloaded offers to add itself" "$(has 'Add Swoomo to the menu')$(has 'Look for new versions')" yesyes; shot first
sleep 6; is "nobody asks GitHub before the first page was read" "$([ -e "$known" ] && echo yes || echo no)" no
press "Get started" 2
is "it is in the menu then" "$(version) $(grep -c "Exec=\"$place/swoomo-app\"" "$home/.local/share/applications/swoomo.desktop")" "swoomo $now 2"
front=$(x getactivewindow 2>/dev/null || true)
is "a new version shows by itself" "$(soon 'Swoomo 0.99.0 is here' 12)" yes; sleep .5; shot found
is "with what is new" "$(has 'The magnifying glass can be moved')$(has "You have $now. The download is 3")" yesyes
# The simple desktop gives it to every new window, whatever that one says.
[ "$box" != gnome ] || is "and leaves the keyboard where it was" "$(x getactivewindow 2>/dev/null || true)" "$front"
press "Later"; is "Later closes it" "$(has 'Swoomo 0.99.0 is here')$(get '["later"] > 0')" noTrue; shot later
press "Settings"; press "About"; is "Settings › About still shows it" "$(has 'Swoomo 0.99.0 is here')$(has 'Skip this version')" yesno; shot about-found
x key Escape; sleep .4
set_ '{"later": 1}'; is "the next day it asks again" "$(soon 'Swoomo 0.99.0 is here' 3)" yes
press "Update" 1; is "it loads" "$(has 'Getting Swoomo 0.99.0')$(has 'You can go on recording meanwhile.')" yesyes; sleep 1; shot loading
press "Cancel" 1; is "somebody can stop that" "$(has 'Getting Swoomo')$(has 'Swoomo 0.99.0 is here')$(find "$place" -name '*.new' | wc -l)" noyes0
press "Update" 1; press "Record" 6; is "it makes room for a recording, and goes on" "$(has 'Getting Swoomo')$(has 'Stop')$([ -e "$place/Swoomo.AppImage.new" ] && echo yes)" noyesyes
"$place/swoomo" discard >/dev/null; is "afterwards it is ready" "$(soon 'Swoomo 0.99.0 is ready' 15)" yes; sleep .4; shot ready
is "and in its place" "$(version)" "swoomo 0.99.0"
# The new program writes its places anew.
again() { press "Start again now" .1; rm "$screen"; soon Record 10 >/dev/null; sleep 1.5; }
again
is "it starts again with one click, without the old file" "$(has 'Swoomo 0.99.0 is') $(running)" "no Swoomo.AppImage "
press "Settings"; press "About"; is "now it is the newest" "$(has 'This is the newest version')$(has 'Version 0.99.0')$(has 'Last looked: Today')$(has "Go back to $now")" yesyesyesyes; shot about
press "Look now" 1.5; is "somebody can look at any time" "$(has 'This is the newest version')" yes
press "Go back" 2; is "one click goes back" "$(has "Swoomo $now is ready") $(version)" "yes swoomo $now"; shot back
again
is "that one is quiet about the other" "$(has '0.99.0') $(get '["skipped"]')" "no 0.99.0"
press "Settings"; press "About"; press "Look for new versions"; is "the switch is in the settings" "$(python3 -c "import json; print(json.load(open('$home/.config/swoomo/settings.json'))['look_for_versions'])")" False
x key Escape; sleep .3; press "Quit Swoomo" 1.5

# U8. The window with all projects.
set_ '{"skipped": "", "later": 0, "looked": 1}'; export SWOOMO_UPDATE_FROM=$at/half/latest.json
rm -f "$home"/places*; "$place/swoomo-app" --projects >>"$home/log" 2>&1 & screen=$home/places.projects
for _ in $(seq 60); do [ ! -s "$screen" ] || break; sleep .1; done; sleep 1.5
is "the window with all projects says it, too" "$(has 'Swoomo 0.99.0 is here')$(has 'What is new')" yesyes; shot projects
window=$(x search --name 'Projects - Swoomo' | tail -1)
# Its places are those in the window.
press_in() { python3 scripts/places.py "$screen" spot "$1" | { read -r a b _; x mousemove --window "$window" "$a" "$b" sleep .15 click 1; }; sleep "${2:-.6}"; }
press_in "What is new"; is "and what is new" "$(has 'Everything is a little faster.')$(has 'Skip this version')" yesyes; shot projects-news
press_in "Update" 3; is "half a download says so" "$(has 'The update did not work')$(has 'The download has stopped before the end.')" yesyes; shot failed
press_in "Close"; is "and can be closed" "$(has 'The update did not work')$(has 'Swoomo 0.99.0 is here') $(version)" "nono swoomo $now"

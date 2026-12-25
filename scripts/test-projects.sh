#!/usr/bin/env bash
# U8. Uses the window with all projects like a person does, on invisible desktops:
# a simple one, and GNOME's window manager with the graphics card. What counts is
# what lies in the folders afterwards. The simple one has the usual window and dark
# colours, GNOME the smallest window and light ones. SWAP=1 is the other way round.
# Needs `cargo build --release --workspace` first. Takes about a minute.
# scripts/test-projects.sh x11-trash runs only this part.
# AT_ONCE=2 in front runs fewer parts at once, which keeps a laptop cooler.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${BOX:-}" ]; then
  logs=target/projects; mkdir -p $logs
  jobs=("$@"); failed=0
  if [ $# = 0 ]; then for part in mouse keyboard trash notrash editor many; do jobs+=(x11-$part gnome-$part); done; fi
  for j in "${jobs[@]}"; do
    while [ "$(jobs -rp | wc -l)" -ge "${AT_ONCE:-4}" ]; do wait -n || true; done
    scripts/"${j%-*}"-box.sh "$0" "${j%-*}" "${j#*-}" >"$logs/$j.log" 2>&1 &
  done
  wait
  for j in "${jobs[@]}"; do
    echo "$j: $(grep -c '^ok' "$logs/$j.log") passed"
    ! grep '^WRONG' "$logs/$j.log" || failed=1
    grep -h '^time' "$logs/$j.log" || true
    tail -1 "$logs/$j.log" | grep -q '^finished$' || { echo "$j has failed, see $logs/$j.log"; failed=1; }
  done
  exit $failed
fi

look=$1 part=$2
[ $part != many ] || export SWOOMO_STATS=1
small=0; [ "$look" != gnome ] || small=1; [ -z "${SWAP:-}" ] || small=$((1 - small))
if [ $small = 1 ]; then W=720 H=480 theme=light; else W=1120 H=720 theme=dark; fi
# Nothing of this may reach the real settings, small copies or trash.
app='' home=$(mktemp -d); trap 'kill $app 2>/dev/null; pkill -f -- "--edit $home" 2>/dev/null; chmod -R u+w "$home"; rm -rf "$home"' EXIT
export HOME=$home SWOOMO_PLACES=$home/places SWOOMO_WINDOW=usual; unset XDG_CONFIG_HOME XDG_CACHE_HOME XDG_DATA_HOME
settings=$home/.config/swoomo/settings.json videos=$home/Videos/Swoomo trash=$home/.local/share/Trash
mkdir -p "${settings%/*}" "$videos" "$home/.local/share"; echo "{\"theme\":\"$theme\"}" >"$settings"

wrong=0
is() { if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "WRONG $1: $2 instead of $3"; wrong=1; fi; }
# Waits until a command says so: what, the value, the command.
soon() {
  local v what=$1 right=$2; shift 2
  for _ in $(seq 40); do v=$("$@") || true; [ "$v" != "$right" ] || break; sleep .1; done
  is "$what" "$v" "$right"
}
x() { docker exec "$BOX" xdotool "$@"; }
shot() { if [ "$look" = x11 ]; then ffmpeg -nostdin -v error -y -f x11grab -video_size 1920x1080 -i "$DISPLAY" -frames:v 1 "target/projects/$1.png" 2>/dev/null || true; fi; }
places() { python3 scripts/places.py "$home/places$end" "$@"; }
count() { places count "$1"; }
state() { places state "$@"; }
focus() { cat "$home/places$end.focus"; }
there() { [ -e "$1" ] && echo yes || echo no; }
setting() { python3 -c "import json; print(json.load(open('$settings')).get('$1'))"; }
# The names of all cards or lines that are drawn, from the top left.
cards() { python3 - "$home/places.projects" <<'P'
import re, sys
all = []
for l in open(sys.argv[1]):
    f = l.rstrip("\n").split("\t")
    if re.search(r"(kB|MB|\d:\d\d), \d+:\d\d$", f[6]):
        all.append((int(f[1]), int(f[0]), f[6].split(", Today")[0].split(", Yesterday")[0]))
print(" | ".join(re.sub(r", \d+ [A-Z][a-z]+.*", "", n) for _, _, n in sorted(all)))
P
}
first() { cards | sed 's/ | .*//'; }
spot() {
  local X Y turns n
  for n in $(seq 25); do
    read -r X Y turns < <(places spot "$@")
    # Only what can be seen is drawn, so it may be further down.
    [ "$X $Y" != "0 0" ] || { sleep .1; [ "$n" -lt 8 ] || x mousemove --window "$w" $((W / 2)) $((H / 2)) sleep .05 click --repeat 2 --delay 20 5 sleep .2; continue; }
    [ "$turns" != 0 ] || break
    x mousemove --window "$w" "$X" "$Y" sleep .05 click --repeat "${turns#-}" --delay 20 "$([ "$turns" -gt 0 ] && echo 5 || echo 4)" sleep .3
  done
  [ "$X $Y" != "0 0" ] || echo "WRONG there is no \"$1\" now" >&2
  echo "$X" "$Y"
}
press() { x mousemove --window "$w" $(spot "$1") sleep .1 click "${2:-1}" sleep .3; }
double() { x mousemove --window "$w" $(spot "$1") sleep .1 click --repeat 2 --delay 80 1 sleep .3; }
key() { x key --delay 120 "$@"; sleep .25; }
type() { x type --delay 15 -- "$1"; sleep .2; }
find_window() { x search --onlyvisible --name "$1" 2>/dev/null | tail -1; }

target/release/swoomo record --fake --system --seconds 6 --name demo --folder "$home" >"$home/log" 2>&1
end=.projects
start() { # until all of them are there
  rm -f "$home"/places.projects*; begun=$(date +%s%N)
  target/release/swoomo-app --projects >>"$home/log" 2>&1 & app=$!
  for _ in $(seq 100); do
    [ ! -s "$home/places.projects" ] || [ "$(count '^[0-9]+ projects?$')" = 0 ] || break
    sleep .03
  done
  took=$((($(date +%s%N) - begun) / 1000000))
  for _ in $(seq 30); do w=$(find_window '^Projects') || true; [ -z "$w" ] || break; sleep .1; done
  x windowsize "$w" $W $H; sleep .6; x windowfocus --sync "$w" 2>/dev/null || true
}
[ $part = many ] || { scripts/many-projects.py "$home/demo.swoomo" "$videos"; start; }

if [ $part = mouse ]; then
soon "all of them are counted" 1 count '^12 projects$'
is "the newest one is first" "$(first)" "Spring launch"
shot "10-cards"
press "Sort: "; press "Name"; soon "sorted by name" "Checkout, second try" first; is "and it stays that way" "$(setting projects_order)" name
press "Sort: "; press "Longest"; is "sorted by length" "$(setting projects_order)" longest
press "Sort: "; press "Largest"; soon "the largest one is first" "Short for phones" first
press "Sort: "; press "Newest"
press "Search"; type "sign in"; soon "a search needs all words" "How to sign in | New sign-in page" cards
shot "11-search"
press "Clear the search"; soon "all are back" 1 count '^12 projects$'
press "Search"; type "zzz"; soon "nothing is found" 1 count '^No project has a name like this'; key Escape; soon "Escape clears it" 1 count '^12 projects$'
press "List"; is "the list is remembered" "$(setting projects_list)" True; shot "12-list"
is "with its columns" "$(first)" "Spring launch"
press "More: How to sign in"; shot "13-menu"; press "Rename"; type "A menu name"; key Return
soon "renamed in the list" yes there "$videos/A menu name.swoomo"
press "Cards"; is "back to the cards" "$(setting projects_list)" False
press "Welcome tour,"; is "a click chooses" "$(state 'Welcome tour,')" "on ready"
press "Welcome tour," 3; press "Rename"; type "By the right button"; x mousemove --window "$w" $((W / 2)) 12 click 1; sleep .4
soon "a click elsewhere takes the new name" yes there "$videos/By the right button.swoomo"
# The window sees what others do.
mv "$videos/Night build.swoomo" "$videos/From outside.swoomo"; press "Search"; type "outside"
soon "a change from outside shows" "From outside" cards
press "Clear the search"
double "Spring launch,"; soon "a double click opens the editor" 1 pgrep -fc -- "--edit $videos/Spring launch"
end=''; for _ in $(seq 40); do [ ! -s "$home/places" ] || break; sleep .1; done; sleep 1; end=.projects
x windowactivate "$w" 2>/dev/null || true; x windowraise "$w" windowfocus "$w"; sleep .4
sleep 3; double "Spring launch,"; soon "a second time it says that it is open" 1 count '.*is already open in another window'
is "and there is one editor" "$(pgrep -fc -- "--edit $videos/Spring launch")" 1
press "More: Spring launch"; press "Rename"; type "Not now"; key Return
soon "an open one keeps its name" 1 count '.*is open in another window of Swoomo'
is "also on the disk" "$(there "$videos/Spring launch.swoomo")$(there "$videos/Not now.swoomo")" yesno

elif [ $part = keyboard ]; then
key Right; is "an arrow chooses the first one" "$(focus | cut -d, -f1)" "Spring launch"
key Right; is "the next one" "$(focus | cut -d, -f1)" "How to sign in"
key Down; key Up; is "down and up" "$(focus | cut -d, -f1)" "How to sign in"
key End; is "the last one" "$(focus | cut -d, -f1)" "Für Köln"; key Home
is "it is scrolled to" "$(first)" "Spring launch"
key Right F2; shot "20-rename"; type "New name"; key Return
soon "F2 renames" yes there "$videos/New name.swoomo"; is "the old one is gone" "$(there "$videos/How to sign in.swoomo")" no
is "and it is still chosen" "$(focus | cut -d, -f1)" "New name"
key F2; type "Never"; key Escape; is "Escape leaves the name" "$(there "$videos/New name.swoomo")$(there "$videos/Never.swoomo")" yesno
key F2; type "Welcome tour"; key Return; soon "a name that is taken is said" 1 count 'There is already something called'; shot "21-taken"
is "and nothing has changed" "$(there "$videos/New name.swoomo") $(find "$videos" -name '*.swoomo' | wc -l)" "yes 12"
type "a/b"; key Return; soon "a bad name too" 1 count 'This name does not work'
type "Second try"; key Return; soon "another try works" yes there "$videos/Second try.swoomo"
is "and the message is gone" "$(count 'This name does not work')" 0
key ctrl+f; type "weekly"; soon "Ctrl+F searches" "Weekly numbers" cards
key Down; is "an arrow goes to what was found" "$(focus | cut -d, -f1)" "Weekly numbers"
key ctrl+f Escape; soon "Escape shows all" 1 count '^12 projects$'
for _ in $(seq 12); do key Tab; case $(focus) in Search*|"Clear the search"|Sort*|Cards|List|"Open a video"|"New recording"|"More: "*|*:??*|"Open the folder"*) ;; *) is "Tab goes to something with a name" "$(focus)" "a name" ;; esac; done
press "Weekly numbers,"; key Return; soon "Enter opens the editor" 1 pgrep -fc -- "--edit $videos/Weekly numbers"

elif [ $part = trash ]; then
press "Welcome tour,"; key Delete
soon "it is in the trash" yes there "$trash/files/Welcome tour.swoomo"; is "with its place" "$(grep -c '^Path=.*Welcome%20tour.swoomo$' "$trash/info/Welcome tour.swoomo.trashinfo")" 1
soon "it is said" 1 count '.*Welcome tour” is in the trash'; soon "and gone from the window" 1 count '^11 projects$'; shot "30-trash"
is "the next one is chosen" "$(focus | cut -d, -f1)" "Short for phones"
press "Undo"; soon "Undo brings it back" yes there "$videos/Welcome tour.swoomo"
is "and out of the trash" "$(find "$trash" -name 'Welcome*' | wc -l)" 0
is "it is chosen" "$(focus | cut -d, -f1)" "Welcome tour"
key Delete Delete; soon "two of them" 1 count '^10 projects$'
key ctrl+z; key ctrl+z; soon "Ctrl+Z brings back both" 1 count '^12 projects$'
press "More: Weekly numbers"; shot "32-menu"; press "Move to the trash"; soon "the menu does it too" yes there "$trash/files/Weekly numbers.swoomo"
cp -r "$videos/Spring launch.swoomo" "$videos/Weekly numbers.swoomo"; key ctrl+z
soon "it never replaces another one" 1 count 'There is already something called'
is "and stays in the trash" "$(there "$trash/files/Weekly numbers.swoomo")" yes

elif [ $part = notrash ]; then
chmod 555 "$home/.local/share"
press "Welcome tour,"; key Delete; soon "without a trash it asks" 1 count 'There is no trash here'; shot "31-no-trash"
is "nothing is gone yet" "$(there "$videos/Welcome tour.swoomo")" yes
press "Keep"; is "Keep keeps it" "$(there "$videos/Welcome tour.swoomo") $(count 'There is no trash here')" "yes 0"
press "Welcome tour,"; key Delete Escape; is "Escape too" "$(there "$videos/Welcome tour.swoomo") $(count 'There is no trash here')" "yes 0"
press "Welcome tour,"; key Delete; press "Delete for good"; soon "then it is deleted" no there "$videos/Welcome tour.swoomo"

elif [ $part = editor ]; then
kill $app; wait $app 2>/dev/null || true; end=''
target/release/swoomo-app --edit "$videos/Spring launch.swoomo" >>"$home/log" 2>&1 & app=$!
for _ in $(seq 60); do
  w=$(find_window Swoomo) || true
  [ -z "$w" ] || [ ! -s "$home/places" ] || [ "$(count 'Segment 1 of')" = 0 ] || break; sleep .1
done
x windowsize "$w" $W $H; sleep .8; x windowfocus --sync "$w" 2>/dev/null || true
shot "40-editor"
press "Rename “Spring launch”"; shot "41-editor-name"; type "From the editor"; key Return
soon "a click on the name renames" yes there "$videos/From the editor.swoomo"; is "the old one is gone" "$(there "$videos/Spring launch.swoomo")" no
soon "the title says it" 1 eval 'x getwindowname "$w" | grep -c "From the editor"'
key F2; type "Welcome tour"; key Return; soon "a taken name is said" 1 count 'There is already something called'; key Escape
is "and changes nothing" "$(there "$videos/From the editor.swoomo")" yes
key m; soon "it still saves, in the new place" 1 python3 -c "import json; print(len(json.load(open('$videos/From the editor.swoomo/project.json')).get('markers', [])))"
key F2; type "Twice"; key Return; soon "and once more" yes there "$videos/Twice.swoomo"
key ctrl+z; soon "undo still works" 0 python3 -c "import json; print(len(json.load(open('$videos/Twice.swoomo/project.json')).get('markers', [])))"
is "nothing was made at the old places" "$(there "$videos/Spring launch.swoomo")$(there "$videos/From the editor.swoomo")" nono
[ $small = 0 ] || press "Menu"
press "Projects"; soon "its button opens the window" 1 pgrep -c -P $app -f -- --projects; pkill -P $app -f -- --projects || true

else # many
mkdir -p "$videos"; scripts/many-projects.py "$home/demo.swoomo" "$videos" 200
start; echo "time  200 projects show after $took ms"; is "200 projects show within a second" "$((took < 1000))" 1
soon "all of them" 1 count '^200 projects$'
# How long until the pictures of what is seen are there.
t=$(date +%s%N); n=$(cards | grep -o ' | ' | wc -l)
covers() { local c; c=$(find "$home/.cache/swoomo" -name 'cover-*.png' 2>/dev/null | wc -l); [ "$c" -gt "$n" ] && echo yes || echo "$c"; }
soon "the first pictures" yes covers; echo "time  $((n + 1)) pictures after $((($(date +%s%N) - begun) / 1000000)) ms"
# Three seconds of scrolling. The seconds in the middle count.
lines=$(grep -c '^projects:' "$home/log" || true)
find "$home/.cache/swoomo" -name 'cover-*.png' -printf '%T@\n' | sort -n | awk 'NR == 1 { a = $1 } { b = $1 } END { printf "time  one picture takes %.0f ms\n", (b - a) * 1000 / (NR - 1) }'
x mousemove --window "$w" $((W / 2)) $((H / 2)) click --repeat 90 --delay 16 5 click --repeat 90 --delay 16 4 click --repeat 20 --delay 16 5; sleep .5; shot "50-scrolled"
tail -n +$((lines + 4)) "$home/log" | grep '^projects:' | head -2 | sed 's/^/time  scrolling 200 /'
is "it is scrolled" "$([ "$(first)" != "Spring launch" ] && echo yes)" yes
key End; is "End shows the last one" "$(focus | cut -d, -f1)" "Weekly numbers 17"
key Home; is "Home the first one" "$(first)" "Spring launch"
fi
# U4. Nothing sticks out, and nothing is cut off at the side.
if [ -s "$home/places$end.cut" ]; then is "all texts can be read" "$(grep -v '^dots' "$home/places$end.cut" | head -3)" ""; fi
if grep -i "panic\|error" "$home/log"; then wrong=1; fi
[ $wrong = 0 ] && echo finished

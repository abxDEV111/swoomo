#!/usr/bin/env bash
# Uses the recording bar like a person does, with a made-up pointer on invisible
# desktops: a simple one, and GNOME's window manager with the graphics card.
# Needs `cargo build --release --workspace` first. Takes about a minute.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${BOX:-}" ]; then
  logs=target/bar; mkdir -p $logs
  scripts/x11-box.sh "$0" >$logs/simple.log 2>&1 & simple=$!
  scripts/gnome-box.sh "$0" >$logs/gnome.log 2>&1 & gnome=$!
  failed=0
  wait $simple || failed=1
  wait $gnome || failed=1
  for l in simple gnome; do echo "$l: $(grep -c '^ok' $logs/$l.log) passed"; grep '^WRONG' $logs/$l.log || true; done
  [ $failed = 0 ] || echo "see $logs/simple.log and $logs/gnome.log"
  exit $failed
fi

app=; home=$(mktemp -d); trap 'kill $app 2>/dev/null; rm -rf "$home"' EXIT
export HOME=$home; unset XDG_CONFIG_HOME
settings=$home/.config/swoomo/settings.json
mkdir -p "$home/Videos/Swoomo" "${settings%/*}"; echo '{"setup_seen":true,"countdown":3}' >"$settings"
docker exec -d "$BOX" xcompmgr 2>/dev/null || true   # GNOME needs none
wrong=0
is() { if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "WRONG $1: $2 instead of $3"; wrong=1; fi; }
x() { docker exec "$BOX" xdotool "$@"; }
start() { target/release/swoomo-app >>"$home/log" 2>&1 & app=$!; sleep 2.5; }
# Every window of Swoomo: left, top, width, height.
windows() { x search --onlyvisible --name '^Swoomo$' 2>/dev/null | while read -r w; do x getwindowgeometry --shell "$w" | sed -n 's/^\(X\|Y\|WIDTH\|HEIGHT\)=//p' | tr '\n' ' '; echo; done; }
bar() { windows | grep -E ' (950|456) 122 $' | head -1; }
panel() { windows | grep -vE ' (950|456) 122 $' || true; }
key() { python3 -c "import json; print(json.load(open('$settings')).get('$1'))"; }
to() { read -r X Y _ < <(bar); x mousemove $((X + $1)) $((Y + 70)) sleep .15 click 1; sleep "${2:-.7}"; }
# Pulls the dots like a hand does, and says how far the bar has moved.
pull() {
  read -r X Y _ < <(bar)
  # shellcheck disable=SC2046
  x $(python3 - $((X + ${4:-69})) $((Y + 70)) "$1" "$2" "$3" <<'P'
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

start
is "the bar is at the bottom middle" "$(bar)" "485 958 950 122 "
for at in 100 134 415 550 770 840; do pull 60 -200 15 $at; is "a pull at $at leaves it there" "$moved" 0,0; x key Escape; sleep .2; done
for by in "-250 -300 40" "300 -200 25" "180 -260 15" "-60 90 40"; do
  # shellcheck disable=SC2086
  pull $by; is "the dots pulled by $by" "$moved" "$(echo "$by" | cut -d' ' -f1,2 | tr ' ' ,)"
done
pull -2000 2000 40; is "past the corner it stays on the screen" "$(bar)" "-26 984 950 122 "
kill $app; wait $app 2>/dev/null || true; start; is "the same place after a restart" "$(bar)" "-26 984 950 122 "
read -r X Y _ < <(bar); x mousemove $((X + 69)) $((Y + 70)) sleep .2 click --repeat 2 --delay 90 1; sleep .7
is "a double click brings it back" "$(bar)" "485 958 950 122 "

for at in 703 737 645 737 493; do
  to $at; read -r _ y _ h < <(panel); is "what opens at $at ends above the bar" $((y + h)) 1002; is "the bar stays" "$(bar)" "485 958 950 122 "
done
to 493; is "the same button closes it" "$(panel)" ""
to 737; x mousemove 100 500 click 1; sleep .6; is "a click elsewhere closes it" "$(panel)" ""
to 737; x key Escape; sleep .6; is "Escape closes it" "$(panel)" ""
to 415; is "microphone off" "$(key microphone)" False; to 415; is "microphone on" "$(key microphone)" True

to 840 1.5; is "the countdown is a small bar" "$(bar)" "732 958 456 122 "
to 391 1.2; is "Cancel brings the bar back" "$(bar)" "485 958 950 122 "; is "nothing is recorded" "$(ls "$home/Videos/Swoomo")" ""
to 840 5; x key ctrl+alt+r; sleep 3; is "Record, and the shortcut stops it" "$(find "$home/Videos/Swoomo" -name recording.json | wc -l)" 1
pkill -f -- "--edit $home" || true
exit $wrong

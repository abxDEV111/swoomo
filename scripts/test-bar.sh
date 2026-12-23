#!/usr/bin/env bash
# Uses the recording bar like a person does, with a made-up pointer on invisible
# desktops: a simple one, GNOME's window manager with the graphics card, and the
# same on Wayland. Needs `cargo build --release --workspace` first. Takes about
# a minute and a half.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${BOX:-}" ]; then
  logs=target/bar; mkdir -p $logs
  scripts/x11-box.sh "$0" >$logs/simple.log 2>&1 & simple=$!
  scripts/gnome-box.sh "$0" >$logs/gnome.log 2>&1 & gnome=$!
  scripts/wayland-box.sh "$0" >$logs/wayland.log 2>&1 & wayland=$!
  failed=0
  wait $simple || failed=1
  wait $gnome || failed=1
  wait $wayland || failed=1
  for l in simple gnome wayland; do echo "$l: $(grep -c '^ok' $logs/$l.log) passed"; grep '^WRONG' $logs/$l.log || true; done
  [ $failed = 0 ] || echo "see $logs/"
  exit $failed
fi

app=; home=$(mktemp -d); trap 'kill $app 2>/dev/null || true; rm -rf "$home"' EXIT
export HOME=$home; unset XDG_CONFIG_HOME
settings=$home/.config/swoomo/settings.json
mkdir -p "$home/Videos/Swoomo" "${settings%/*}"; echo '{"setup_seen":true,"countdown":3}' >"$settings"
wrong=0
is() { if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "WRONG $1: $2 instead of $3"; wrong=1; fi; }
x() { docker exec "$BOX" xdotool "$@"; }
start() { SWOOMO_STATS=1 target/release/swoomo-app "$@" >>"$home/log" 2>&1 & app=$!; sleep 2.5; }
stop() { kill $app; wait $app 2>/dev/null || true; pkill -f -- "--edit $home" || true; }
picture() { if [ -n "${PICTURE:-}" ]; then ffmpeg -nostdin -loglevel error -y -f x11grab -video_size 1920x1080 -i "$DISPLAY" -frames:v 1 "$PICTURE-$1-$(basename "$DISPLAY" | tr -d :).png" 2>/dev/null; fi; }
# What the app says about the camera, because its light would be on.
light() { grep '^camera' "$home/log" | tail -1; }
editors() { pgrep -fc -- "--edit $home" || true; }

if [ -n "${WAYLAND_DISPLAY:-}" ]; then
  # Nobody can ask here where windows are. But the camera is on only while the
  # bar is drawn. A minimised bar needs a new process to come back.
  at() { x mousemove $((432 + $1)) 1028 sleep .2 click 1; sleep "$2"; }
  again() { target/release/swoomo-app --fake >/dev/null; sleep 3; }
  sed -i 's/"countdown":3/"countdown":0/' "$settings"
  start --fake; is "no camera at first" "$(light)" ""
  at 540 2; is "camera on" "$(light)" "camera on"
  x key super+h; sleep 3.5; is "a minimised bar films nobody" "$(light)" "camera off"
  again; is "opening Swoomo again brings it back" "$(light)" "camera on"
  at 946 3; is "it closes before the recording" "$(light)" "camera off"
  again; at 704 3; is "opening Swoomo again also shows the small bar, with Stop" "$(target/release/swoomo status 2>&1 | grep -c seconds) $(editors)" "0 1"
  is "nobody is filmed while the editor is open" "$(light)" "camera off"
  stop; export SWOOMO_FAKE_CAMERA=unplug:120
  start --fake; at 946 6; target/release/swoomo stop >/dev/null; sleep 3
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
bar() { windows '^Swoomo$' | grep -E ' (1056|482) 122 $' | head -1; }
panel() { windows '^Swoomo$' | grep -vE ' (1056|482) 122 $' || true; }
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

# Someone new, who uses the bar and never presses "Get started".
ears() { pactl list short source-outputs | wc -l; }
echo '{}' >"$settings"; start
is "nothing listens before the welcome page was seen" "$([ -n "$(panel)" ] && echo welcome) $(ears)" "welcome 0"
to 415; is "using the bar closes it for good" "$(panel)$(key setup_seen)" True; to 415 1
is "the microphone and the computer sound have live levels" "$(key microphone) $(ears)" "True 2"
stop; echo '{"setup_seen":true,"countdown":3}' >"$settings"

start
is "the bar is at the bottom middle" "$(bar)" "432 958 1056 122 "
for at in 100 134 415 540 656 876 946; do pull 60 -200 15 $at; is "a pull at $at leaves it there" "$moved" 0,0; x key Escape; sleep .2; done
for by in "-250 -300 40" "300 -200 25" "180 -260 15" "-60 90 40"; do
  # shellcheck disable=SC2086
  pull $by; is "the dots pulled by $by" "$moved" "$(echo "$by" | cut -d' ' -f1,2 | tr ' ' ,)"
done
pull -2000 2000 40; is "past the corner it stays on the screen" "$(bar)" "-26 984 1056 122 "
stop; start; is "the same place after a restart" "$(bar)" "-26 984 1056 122 "
read -r X Y _ < <(bar); x mousemove $((X + 69)) $((Y + 70)) sleep .2 click --repeat 2 --delay 90 1; sleep .7
is "a double click brings it back" "$(bar)" "432 958 1056 122 "

for at in 809 843 751 598 843 493; do
  to $at; read -r _ y _ h < <(panel); is "what opens at $at ends above the bar" $((y + h)) 1002; is "the bar stays" "$(bar)" "432 958 1056 122 "
done
to 493; is "the same button closes it" "$(panel)" ""
to 843; x mousemove 100 500 click 1; sleep .6; is "a click elsewhere closes it" "$(panel)" ""
to 843; x key Escape; sleep .6; is "Escape closes it" "$(panel)" ""
to 415; is "microphone off" "$(key microphone)" False; to 415; is "microphone on" "$(key microphone)" True

mirror() { windows '^Swoomo camera$' | tr -d '\n'; }
is "no camera at first" "$(mirror)$(light)" ""
to 540 1.5; is "camera on" "$(key camera)" True; is "it shows at the corner" "$(mirror)" "1658 916 252 154 "
picture bar
to 540; is "camera off" "$(key camera) $(light)" "False camera off"; is "and gone" "$(mirror)" ""
to 540 1.2
x windowminimize "$(x search --onlyvisible --name '^Swoomo$' | head -1)"; sleep 1
is "a minimised bar films nobody" "$(light)$(mirror)" "camera off"
target/release/swoomo-app >/dev/null; sleep 1.5; is "opening Swoomo again brings both back" "$(light) $(mirror)" "camera on 1658 916 252 154 "
to 946 1.5; is "it closes before the recording" "$(light)$(mirror)" "camera off"; is "the countdown is a small bar" "$(bar)" "719 958 482 122 "
to 417 1.2; is "Cancel brings the bar back" "$(bar)" "432 958 1056 122 "; is "nothing is recorded" "$(ls "$home/Videos/Swoomo")" ""
to 946 5; x key ctrl+alt+r; sleep 3; is "Record, and the shortcut stops it" "$(find "$home/Videos/Swoomo" -name recording.json | wc -l)" 1
is "with the camera" "$(find "$home/Videos/Swoomo" -name 'camera-0001.mkv' -size +100k | wc -l)" 1
is "it stays off while the editor is open" "$(editors) $(light)" "1 camera off"
stop

# Pulls the camera's plug about three seconds into a recording of about six.
export SWOOMO_FAKE_CAMERA=unplug:200
start; to 946 9; x key ctrl+alt+r; sleep 2.5
last=$(ls -td "$home"/Videos/Swoomo/*.swoomo | head -1)
report() { python3 -c "import json; r = json.load(open('$XDG_RUNTIME_DIR/swoomo/last.json')); print($1)"; }
is "an unplugged camera does not end the recording" "$(report "r['ended'], 4.5 < r['seconds'] < 8")" "stopped True"
n=$(ffprobe -v error -count_packets -show_entries stream=nb_read_packets -of csv=p=0 "$last/media/camera-0001.mkv" | tr -d ,)
is "its $n pictures until then are kept" "$((n > 50 && n < 150))" 1
is "one message says so" "$(report "len(r['warnings']), 'unplugged' in r['warnings'][0]")" "1 True"
is "above the bar, and not in the editor" "$([ -n "$(panel)" ] && echo yes) $(editors)" "yes 0"
picture unplugged
exit $wrong

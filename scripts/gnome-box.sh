#!/usr/bin/env bash
# Like x11-box.sh, but close to a real GNOME desktop on X11: with GNOME's own
# window manager, and drawn by this computer's graphics card. Nothing shows on
# your screen, and your pointer and sound are left alone.
#
# Usage: scripts/gnome-box.sh <command> [arguments]
set -euo pipefail
# Programs in here still see this computer's own camera. Never use it.
export SWOOMO_FAKE_CAMERA=${SWOOMO_FAKE_CAMERA:-1}
export SWOOMO_FAKE_VOICE=${SWOOMO_FAKE_VOICE-$(realpath "$(dirname "$0")/../crates/audio/tests/voice.wav")}
# U9. And nothing in here asks GitHub for new versions.
export SWOOMO_UPDATE_FROM=${SWOOMO_UPDATE_FROM-}
# They speak English, whatever this computer speaks: the tests look for names.
export LC_ALL=C.UTF-8; unset LANGUAGE
card=/dev/dri/renderD128
[ -r $card ] || { echo "no graphics card at $card" >&2; exit 1; }
image=swoomo-test-gnome:1
docker image inspect $image >/dev/null 2>&1 || docker build -q -t $image - >/dev/null <<'D'
FROM debian:12
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends mutter weston xwayland xdotool dbus pulseaudio \
  libgl1-mesa-dri libegl-mesa0 libgles2 gsettings-desktop-schemas adwaita-icon-theme >/dev/null
D
# The lock keeps two boxes that start together off the same screen number.
n=277
while exec 9>"/tmp/swoomo-box-$n.lock"; [ -e /tmp/.X11-unix/X$n ] || ! flock -n 9; do n=$((n + 1)); done
dir=$(mktemp -d)
# A folder of its own for the screen: scripts/x11-box.sh says why.
mkdir -m 1777 "$dir/x11"; ln -sfn "$dir/x11/X$n" /tmp/.X11-unix/X$n
# Weston shows nothing. Its only window is a whole X11 screen. Programs in there
# look up the user's name.
box=$(docker run -d --rm --user "$(id -u):$(id -g)" --device $card --group-add "$(stat -c %g $card)" -v /etc/passwd:/etc/passwd:ro \
  -v "$dir/x11:/tmp/.X11-unix" -v "$dir:/box" ${NO_FILE:+--network host} -e HOME=/box -e DISPLAY=:$n $image \
  sh -c "mkdir -m 700 /tmp/run; export XDG_RUNTIME_DIR=/tmp/run
         pulseaudio -n --log-level=0 --exit-idle-time=-1 --use-pid-file=no --disable-shm=yes \
           -L 'module-null-sink sink_name=silent' -L 'module-native-protocol-unix auth-anonymous=1 socket=/box/pulse' &
         weston --backend=headless-backend.so --use-gl --width=1920 --height=1080 --no-config --socket=way --idle-time=0 \
           --shell=kiosk-shell.so >/dev/null 2>&1 & sleep 1.5
         WAYLAND_DISPLAY=way Xwayland :$n -nolisten tcp >/dev/null 2>&1 & sleep 1.5
         exec dbus-run-session mutter --x11 >/dev/null 2>&1")
cat >"$dir/bus.conf" <<X
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=$dir/bus</listen>
  <policy context="default"><allow send_destination="*" eavesdrop="true"/><allow own="*"/><allow eavesdrop="true"/></policy>
</busconfig>
X
dbus-daemon --config-file="$dir/bus.conf" --nofork --nopidfile & bus=$!
trap 'docker kill "$box" >/dev/null; kill $bus; rm -rf "$dir"; rm -f /tmp/.X11-unix/X$n /tmp/swoomo-box-$n.lock' EXIT
for _ in $(seq 80); do [ -S /tmp/.X11-unix/X$n ] && [ -S "$dir/pulse" ] && break; sleep 0.1; done
sleep 2.5
# Swoomo would see by its name that this screen belongs to Wayland.
DISPLAY=:$n xrandr --setmonitor '*CARD' auto XWAYLAND0 >/dev/null
# NO_FILE=1: scripts/x11-box.sh says why.
[ -z "${NO_FILE:-}" ] || rm /tmp/.X11-unix/X$n
# BOX: `docker exec $BOX xdotool ...` clicks and types in there.
env -u WAYLAND_DISPLAY DISPLAY=:$n XDG_SESSION_TYPE=x11 XDG_RUNTIME_DIR="$dir" PULSE_SERVER="unix:$dir/pulse" \
  DBUS_SESSION_BUS_ADDRESS="unix:path=$dir/bus" BOX="$box" "$@"

#!/usr/bin/env bash
# Runs a command on an invisible Wayland desktop inside a container, with
# GNOME's own window manager (mutter). It has no recording portal, so this is
# for the look and behaviour of windows. Add `--fake` to swoomo-app to try the
# recording bar. Nothing shows on your screen.
#
# Usage: scripts/wayland-box.sh <command> [arguments]
# PICTURE: an X11 screen that shows the desktop, for ffmpeg's x11grab.
# BOX: `docker exec $BOX xdotool ...` clicks and types in there.
set -euo pipefail
# Programs in here still see this computer's own camera. Never use it.
export SWOOMO_FAKE_CAMERA=${SWOOMO_FAKE_CAMERA:-1}
export SWOOMO_FAKE_VOICE=${SWOOMO_FAKE_VOICE-$(realpath "$(dirname "$0")/../crates/audio/tests/voice.wav")}
# U9. And nothing in here asks GitHub for new versions.
export SWOOMO_UPDATE_FROM=${SWOOMO_UPDATE_FROM-}
# They speak English, whatever this computer speaks: the tests look for names.
export LC_ALL=C.UTF-8; unset LANGUAGE
image=swoomo-test-wayland:1
docker image inspect $image >/dev/null 2>&1 || docker build -q -t $image - >/dev/null <<'D'
FROM debian:12
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends mutter xvfb xdotool dbus pulseaudio \
  libgl1-mesa-dri libegl-mesa0 libgles2 gsettings-desktop-schemas adwaita-icon-theme >/dev/null
D
# The lock keeps two boxes that start together off the same screen number.
n=177
while exec 9>"/tmp/swoomo-box-$n.lock"; [ -e /tmp/.X11-unix/X$n ] || ! flock -n 9; do n=$((n + 1)); done
dir=$(mktemp -d)
# A folder of its own for the screen: scripts/x11-box.sh says why.
mkdir -m 1777 "$dir/x11"; ln -sfn "$dir/x11/X$n" /tmp/.X11-unix/X$n
# Programs in there look up the user's name.
box=$(docker run -d --rm --user "$(id -u):$(id -g)" -v /etc/passwd:/etc/passwd:ro -v "$dir/x11:/tmp/.X11-unix" -v "$dir:/box" \
  -e HOME=/box -e XDG_RUNTIME_DIR=/box -e DISPLAY=:$n -e MUTTER_DEBUG_DUMMY_MODE_SPECS=1920x1080 -e LIBGL_ALWAYS_SOFTWARE=1 $image \
  sh -c "pulseaudio -n --log-level=0 --exit-idle-time=-1 --use-pid-file=no --disable-shm=yes \
           -L 'module-null-sink sink_name=silent' -L 'module-native-protocol-unix auth-anonymous=1 socket=/box/pulse' &
         Xvfb :$n -screen 0 1920x1080x24 -nolisten tcp & sleep 1
         exec dbus-run-session mutter --wayland --nested --no-x11 --wayland-display wayland-test >/dev/null 2>&1")
trap 'docker kill "$box" >/dev/null; rm -rf "$dir"; rm -f /tmp/.X11-unix/X$n /tmp/swoomo-box-$n.lock' EXIT
for _ in $(seq 100); do [ -S "$dir/wayland-test" ] && [ -S "$dir/pulse" ] && break; sleep 0.1; done
sleep 1
# No session bus: Swoomo must not reach the one of your real desktop.
env -u DISPLAY WAYLAND_DISPLAY=wayland-test XDG_SESSION_TYPE=wayland XDG_RUNTIME_DIR="$dir" PULSE_SERVER="unix:$dir/pulse" \
  DBUS_SESSION_BUS_ADDRESS="unix:path=$dir/none" PICTURE=:$n BOX="$box" "$@"

#!/usr/bin/env bash
# Runs a command on an invisible 1080p X11 desktop inside a container, with its
# own silent sound server and message bus. Nothing shows on your screen, your
# pointer stays where it is, and your own sound is neither played nor recorded.
# A recorder in here does not get in the way of one on your real desktop.
#
# Usage: scripts/x11-box.sh <command> [arguments]
set -euo pipefail
docker image inspect swoomo-test-x:3 >/dev/null 2>&1 || docker build -q -t swoomo-test-x:3 - >/dev/null <<'D'
FROM debian:10
RUN sed -i 's|deb.debian.org|archive.debian.org|; s|security.debian.org|archive.debian.org|; /-updates/d' /etc/apt/sources.list \
 && apt-get update -qq && apt-get install -y -qq --no-install-recommends xvfb openbox xcompmgr pulseaudio xdotool >/dev/null
D
# The lock keeps two boxes that start together off the same screen number.
n=77
while exec 9>"/tmp/swoomo-box-$n.lock"; [ -e /tmp/.X11-unix/X$n ] || ! flock -n 9; do n=$((n + 1)); done
sound=$(mktemp -d)
box=$(docker run -d --rm --user "$(id -u):$(id -g)" -v /tmp/.X11-unix:/tmp/.X11-unix -v "$sound:/sound" -e HOME=/sound -e DISPLAY=:$n swoomo-test-x:3 \
  sh -c "pulseaudio -n --log-level=0 --exit-idle-time=-1 --use-pid-file=no --disable-shm=yes \
           -L 'module-null-sink sink_name=silent' -L 'module-native-protocol-unix auth-anonymous=1 socket=/sound/pulse' &
         Xvfb :$n -screen 0 1920x1080x24 -nolisten tcp & sleep 1; DISPLAY=:$n exec openbox")
cat >"$sound/bus.conf" <<X
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=$sound/bus</listen>
  <policy context="default"><allow send_destination="*" eavesdrop="true"/><allow own="*"/><allow eavesdrop="true"/></policy>
</busconfig>
X
dbus-daemon --config-file="$sound/bus.conf" --nofork --nopidfile & bus=$!
trap 'docker kill "$box" >/dev/null; kill $bus; rm -rf "$sound"; rm -f /tmp/.X11-unix/X$n /tmp/swoomo-box-$n.lock' EXIT
for _ in $(seq 50); do [ -S /tmp/.X11-unix/X$n ] && [ -S "$sound/pulse" ] && break; sleep 0.1; done
sleep 1.5
# BOX: `docker exec $BOX xdotool ...` clicks and types in there.
env -u WAYLAND_DISPLAY DISPLAY=:$n XDG_SESSION_TYPE=x11 XDG_RUNTIME_DIR="$sound" PULSE_SERVER="unix:$sound/pulse" \
  DBUS_SESSION_BUS_ADDRESS="unix:path=$sound/bus" BOX="$box" "$@"

#!/usr/bin/env bash
# Runs a command on an invisible 1080p X11 desktop inside a container, with its
# own silent sound server and message bus. Nothing shows on your screen, your
# pointer stays where it is, and your own sound is neither played nor recorded.
# A recorder in here does not get in the way of one on your real desktop.
#
# Usage: scripts/x11-box.sh <command> [arguments]
# With SCREENS=2 there are two of them, side by side. SCREEN=1024x600 is one of
# another size.
set -euo pipefail
# Programs in here still see this computer's own camera. Never use it.
export SWOOMO_FAKE_CAMERA=${SWOOMO_FAKE_CAMERA:-1}
export SWOOMO_FAKE_VOICE=${SWOOMO_FAKE_VOICE-$(realpath "$(dirname "$0")/../crates/audio/tests/voice.wav")}
# U9. And nothing in here asks GitHub for new versions.
export SWOOMO_UPDATE_FROM=${SWOOMO_UPDATE_FROM-}
# They speak English, whatever this computer speaks: the tests look for names.
export LC_ALL=C.UTF-8; unset LANGUAGE
if [ "${SCREENS:-1}" = 2 ]; then
  image=swoomo-test-two:2
  docker image inspect $image >/dev/null 2>&1 || docker build -q -t $image - >/dev/null <<'D'
FROM debian:12
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends xserver-xorg-core xserver-xorg-video-dummy x11-xserver-utils openbox xcompmgr pulseaudio xdotool >/dev/null
RUN printf '%s\n' 'Section "Device"' ' Identifier "d"' ' Driver "dummy"' ' VideoRam 256000' 'EndSection' \
 'Section "Monitor"' ' Identifier "m"' ' HorizSync 5-1000' ' VertRefresh 5-200' 'EndSection' \
 'Section "Screen"' ' Identifier "s"' ' Device "d"' ' Monitor "m"' ' DefaultDepth 24' ' SubSection "Display"' '  Depth 24' '  Modes "1920x1080"' ' EndSubSection' 'EndSection' \
 'Section "ServerFlags"' ' Option "AutoAddDevices" "false"' ' Option "AutoEnableDevices" "false"' 'EndSection' > /etc/X11/two.conf
D
  screen='Xorg :$n -config /etc/X11/two.conf -novtswitch -sharevts -nolisten tcp -noreset & sleep 1.5
    xrandr --addmode DUMMY1 1920x1080; xrandr --output DUMMY1 --mode 1920x1080 --right-of DUMMY0'
else
  image=swoomo-test-x:3
  screen='Xvfb :$n -screen 0 ${SCREEN}x24 -nolisten tcp & sleep 1'
  docker image inspect $image >/dev/null 2>&1 || docker build -q -t $image - >/dev/null <<'D'
FROM debian:10
RUN sed -i 's|deb.debian.org|archive.debian.org|; s|security.debian.org|archive.debian.org|; /-updates/d' /etc/apt/sources.list \
 && apt-get update -qq && apt-get install -y -qq --no-install-recommends xvfb openbox xcompmgr pulseaudio xdotool >/dev/null
D
fi
# The lock keeps two boxes that start together off the same screen number.
n=77
while exec 9>"/tmp/swoomo-box-$n.lock"; [ -e /tmp/.X11-unix/X$n ] || ! flock -n 9; do n=$((n + 1)); done
sound=$(mktemp -d)
# The screen lies in a folder of its own, and only a link beside the real ones leads
# there. KDE and others take the first number that seems free, which is 0: with the
# real folder in there, they once replaced the file of the owner's own screen.
mkdir -m 1777 "$sound/x11"; ln -sfn "$sound/x11/X$n" /tmp/.X11-unix/X$n
box=$(docker run -d --rm --user "$(id -u):$(id -g)" -v "$sound/x11:/tmp/.X11-unix" -v "$sound:/sound" ${NO_FILE:+--network host} -e HOME=/sound -e DISPLAY=:$n -e n=$n -e SCREEN="${SCREEN:-1920x1080}" $image \
  sh -c "pulseaudio -n --log-level=0 --exit-idle-time=-1 --use-pid-file=no --disable-shm=yes \
           -L 'module-null-sink sink_name=silent' -L 'module-native-protocol-unix auth-anonymous=1 socket=/sound/pulse' &
         $screen; exec openbox")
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
# With NO_FILE=1, programs find no file for this screen, as after a cleaning of /tmp.
[ -z "${NO_FILE:-}" ] || rm /tmp/.X11-unix/X$n
# BOX: `docker exec $BOX xdotool ...` clicks and types in there.
env -u WAYLAND_DISPLAY DISPLAY=:$n XDG_SESSION_TYPE=x11 XDG_RUNTIME_DIR="$sound" PULSE_SERVER="unix:$sound/pulse" \
  DBUS_SESSION_BUS_ADDRESS="unix:path=$sound/bus" BOX="$box" "$@"

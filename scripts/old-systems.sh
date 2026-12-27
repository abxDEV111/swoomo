#!/usr/bin/env bash
# Installs the packages inside old distributions, opens the app there, records
# the screen, sound and a made-up camera, saves an MP4, plays the recording in
# the editor, and opens videos of other programs. Each has its own invisible
# screen and silent sound server. Run scripts/package.sh first.
#
# Usage: scripts/old-systems.sh [image...]     results: target/old-systems/
#        scripts/old-systems.sh new            the newest ones, with the AppImage
# PACKAGES=/FOLDER in front takes the packages from there.
set -eu
if [ "${1:-}" != --inside ]; then
  cd "$(dirname "$0")/.."
  out=$PWD/target/old-systems; mkdir -p "$out"
  [ $# -gt 0 ] || set -- centos:7 ubuntu:16.04 ubuntu:18.04 debian:10
  [ "$1" != new ] || set -- ubuntu:26.04 fedora:44 archlinux:latest opensuse/tumbleweed:latest
  jobs=()
  for image in "$@"; do
    docker run --rm --cpus 3 -m 3g --shm-size 512m -v "${PACKAGES:-$PWD/target/package}:/package:ro" -v "$PWD/scripts/old-systems.sh:/run.sh:ro" -v "$PWD/crates/audio/tests/voice.wav:/voice.wav:ro" \
      -v "$PWD/crates/export/tests/videos:/videos:ro" -v "$PWD/crates/export/tests/music:/music:ro" -v "$out:/out" -e OWNER="$(id -u):$(id -g)" -e NAME="${image//[:\/]/-}" "$image" bash /run.sh --inside & jobs+=($!)
  done
  failed=0
  for j in "${jobs[@]}"; do wait "$j" || failed=1; done
  # How loud a voice is. Only the left channel, because the file has only one: the
  # same in both would count as 3 LUFS more.
  loudness() { ffmpeg -nostdin -hide_banner "$@" -af "pan=mono|c0=c0,ebur128" -vn -f null - 2>&1 | awk '$1 == "I:" { v = $2 } END { print v }'; }
  same() { awk -v a="${1:-0}" -v b="${2:-99}" 'BEGIN { d = a - b; exit !(d > -.5 && d < .5) }'; }
  five=$(loudness -t 5 -i crates/audio/tests/voice.wav) four=$(loudness -t 4 -i crates/audio/tests/voice.wav)
  for image in "$@"; do
    name=${image//[:\/]/-}; f=$out/$name.mp4
    [ -s "$f" ] || { echo "FAIL  $name: no MP4"; failed=1; continue; }
    .deps/sw/bin/ffmpeg -v error -y -ss 2 -i "$f" -frames:v 1 "$out/$name.png"
    .deps/sw/bin/ffmpeg -v error -y -ss 2 -i "${f%.mp4}-editor.mp4" -frames:v 1 "$out/$name-editor.png"
    streams=$(.deps/sw/bin/ffprobe -v error -show_entries stream=codec_name,width,height,duration -of csv=p=0 "$f" | tr '\n' ' ')
    volume=$(ffmpeg -hide_banner -i "$f" -af volumedetect -vn -f null - 2>&1 | sed -n 's/.*mean_volume: //p')
    # A1, X2. The voice is as loud as its file. The GIF lasts 5 s.
    loud=$(loudness -i "${f%.mp4}-voice.mp4")
    gif=$(ffprobe -v error -count_frames -show_entries stream=codec_name,width,height,nb_read_frames -of csv=p=0 "${f%.mp4}.gif" || true)
    # R17. Its pictures have their numbers as 16 bars. This one is at 1.5 s.
    number=$(.deps/sw/bin/ffmpeg -v error -ss 1.5 -i "${f%.mp4}-film.mp4" -frames:v 1 -vf scale=16:2:flags=neighbor -pix_fmt gray -f rawvideo - |
      python3 -c "import sys; print(sum((v > 128) << n for n, v in enumerate(sys.stdin.buffer.read()[:16])))")
    # A3. Only the music is heard in this one, a steady tone.
    music=$(ffmpeg -hide_banner -i "${f%.mp4}-music.mp4" -af volumedetect -vn -f null - 2>&1 | sed -n 's/.*mean_volume: \(.*\) dB/\1/p')
    # A8. A silent recording with a voice that was spoken afterwards. It is the same one.
    spoken=$(loudness -i "${f%.mp4}-spoken.mp4")
    result=PASS
    same "$spoken" "$four" || result=FAIL failed=1
    awk -v m="${music:--99}" 'BEGIN { exit !(m > -40) }' || result=FAIL failed=1
    same "$loud" "$five" && [[ $gif =~ ^gif,854,480,(49|50|51)$ ]] && [ "$number" = 45 ] || result=FAIL failed=1
    echo "$result  $name: $streams sound $volume, voice $loud LUFS (file $five), a later one $spoken (file $four), music $music dB, $gif, picture $number of a film"
  done
  exit $failed
fi

name=$NAME
trap 'chown -R "$OWNER" /out' EXIT
say() { sed "s/^/[$name] /"; }
fail() { echo "failed: $1" | say; tail -15 "$2" | say; exit 1; }
appimage() {
  cd /opt && /package/Swoomo-*.AppImage --appimage-extract >/tmp/i.log 2>&1 || fail AppImage /tmp/i.log
  swoomo() { /opt/squashfs-root/AppRun "$@"; }; app() { /opt/squashfs-root/AppRun "$@"; }; helper=/opt/squashfs-root/usr/lib/swoomo/swoomo-input
}
export DEBIAN_FRONTEND=noninteractive
if [ "$name" = ubuntu-16.04 ]; then
  { apt-get update -qq && apt-get install -y -qq --no-install-recommends xvfb libgl1-mesa-dri libgl1-mesa-glx libegl1-mesa libxkbcommon-x11-0 \
    libxcursor1 libxi6 libxrandr2 libx11-xcb1 fontconfig fonts-dejavu-core pulseaudio libinput10 dbus; } >/tmp/i.log 2>&1 || fail install /tmp/i.log
  appimage
elif [ "$name" = ubuntu-26.04 ]; then
  { apt-get update -qq && apt-get install -y -qq --no-install-recommends xvfb libgl1-mesa-dri libgl1 libegl1 libgles2 libxkbcommon-x11-0 \
    libxcursor1 libxi6 libxrandr2 libx11-xcb1 fontconfig fonts-dejavu-core pulseaudio libinput10 dbus; } >/tmp/i.log 2>&1 || fail install /tmp/i.log
  appimage
elif [ "${name%-*}" = fedora ]; then
  dnf -y -q install --setopt=install_weak_deps=False xorg-x11-server-Xvfb mesa-dri-drivers mesa-libEGL libglvnd-gles libglvnd-egl libxkbcommon-x11 libXcursor libXi libXrandr \
    libX11-xcb fontconfig dejavu-sans-fonts pulseaudio libinput dbus-daemon findutils procps-ng >/tmp/i.log 2>&1 || fail install /tmp/i.log
  appimage
elif [ "$name" = archlinux-latest ]; then
  pacman -Syu --noconfirm --needed xorg-server-xvfb mesa libxkbcommon-x11 libxcursor libxi libxrandr fontconfig ttf-dejavu pulseaudio libinput dbus >/tmp/i.log 2>&1 || fail install /tmp/i.log
  appimage
elif [ "$name" = opensuse-tumbleweed-latest ]; then
  { zypper -n -q refresh && zypper -n -q install --no-recommends xorg-x11-server-Xvfb Mesa-dri Mesa-libEGL1 Mesa-libGL1 'libGLESv2.so.2()(64bit)' libxkbcommon-x11-0 libXcursor1 libXi6 libXrandr2 libX11-xcb1 \
    fontconfig dejavu-fonts pulseaudio libinput10 dbus-1-daemon findutils; } >/tmp/i.log 2>&1 || fail install /tmp/i.log
  appimage
elif command -v yum >/dev/null; then
  sed -i 's/^mirrorlist/#&/; s|^#baseurl=http://mirror.centos.org|baseurl=http://vault.centos.org|' /etc/yum.repos.d/*.repo
  yum -y -q install xorg-x11-server-Xvfb mesa-dri-drivers mesa-libEGL mesa-libGLES libxkbcommon-x11 libXcursor libXi libXrandr \
    fontconfig dejavu-sans-fonts pulseaudio libinput dbus >/tmp/i.log 2>&1 || fail install /tmp/i.log
  appimage
else
  [ "$name" != debian-10 ] || sed -i 's|deb.debian.org|archive.debian.org|; s|security.debian.org|archive.debian.org|; /-updates/d' /etc/apt/sources.list
  # The package itself must name every library it needs.
  { apt-get update -qq && apt-get install -y -qq --no-install-recommends /package/swoomo_*.deb; } >/tmp/i.log 2>&1 || fail "installing the .deb" /tmp/i.log
  apt-get install -y -qq --no-install-recommends xvfb libgl1-mesa-dri fonts-dejavu-core pulseaudio libinput10 dbus >/tmp/i.log 2>&1 || fail install /tmp/i.log
  swoomo() { command swoomo "$@"; }; app() { swoomo-app "$@"; }; helper=/usr/lib/swoomo/swoomo-input
fi
# A made-up camera. Never the real one.
export SWOOMO_FAKE_CAMERA=1
# U9. And nobody here asks GitHub for new versions.
export SWOOMO_UPDATE_FROM=
export HOME=/root/home XDG_RUNTIME_DIR=/run/user/0 DISPLAY=:9 PULSE_SERVER=unix:/run/user/0/pulse.sock
mkdir -p $HOME $XDG_RUNTIME_DIR; chmod 700 $XDG_RUNTIME_DIR; mkdir -p /tmp/.X11-unix
Xvfb :9 -screen 0 1920x1080x24 >/dev/null 2>&1 &
# A quiet tone, so there is something to record.
pulseaudio -n --exit-idle-time=-1 --use-pid-file=no --disable-shm=yes -L 'module-null-sink sink_name=silent' \
  -L "module-native-protocol-unix auth-anonymous=1 socket=$XDG_RUNTIME_DIR/pulse.sock" -L 'module-sine frequency=440' >/tmp/pulse.log 2>&1 &
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
dbus-daemon --session --address=$DBUS_SESSION_BUS_ADDRESS --nofork --nopidfile >/dev/null 2>&1 &
sleep 2
{ timeout 2 $helper </dev/null 2>&1 | head -2 || true; } | sed 's/^/click helper: /' | say
app >/tmp/app.log 2>&1 & sleep 6
kill -0 $! || fail "opening the app" /tmp/app.log
echo "the app is open" | say
swoomo record --name "$name" --mic --system --camera --seconds 6 >/tmp/r.log 2>&1 || fail recording /tmp/r.log
say </tmp/r.log
swoomo info "$HOME/Videos/Swoomo/$name.swoomo" | say
[ -s "$HOME/Videos/Swoomo/$name.swoomo/media/camera-0001.mkv" ] || fail "recording the camera" /tmp/r.log
# E18. Texts in our own font, in one of this system, in one that is missing, and in letters that no font has here.
text() { echo "{\"kind\":\"text\",\"start\":500000000,\"end\":5500000000,\"moves\":false,\"size\":70,\"x\":0.5,\"y\":$1,\"words\":\"$2\",\"font\":\"$3\"}"; }
echo "{\"schema_version\":9,\"notes\":[$(text 0.2 'Inter, Привет' ''),$(text 0.4 'DejaVu Sans, Привет' 'DejaVu Sans'),$(text 0.6 'Replaced' 'Font of Nobody'),$(text 0.8 '你好' '')]}" >"$HOME/Videos/Swoomo/$name.swoomo/project.json"
swoomo export "$HOME/Videos/Swoomo/$name.swoomo" "/out/$name.mp4" --force >/tmp/e.log 2>&1 || fail export /tmp/e.log
said=$(grep -c 'font "Font of Nobody" is not on this computer\|no font on this computer has all letters of "你好"' /tmp/e.log)
[ "$said" = 2 ] && [ "$(grep -c 'on this computer' /tmp/e.log)" = 2 ] || fail "saying what is missing for the texts" /tmp/e.log
echo "texts: a missing font and missing letters are named" | say
# A1, X2. Somebody reads something, and it becomes a GIF, too.
{ SWOOMO_FAKE_VOICE=/voice.wav swoomo record --fake --mic --name voice --seconds 5 \
  && swoomo export "$HOME/Videos/Swoomo/voice.swoomo" "/out/$name-voice.mp4" --size 720 --fps 30 --force \
  && swoomo export "$HOME/Videos/Swoomo/voice.swoomo" "/out/$name.gif" --size 480 --fps 10 --force; } >/tmp/v.log 2>&1 || fail "a voice and a GIF" /tmp/v.log
# A3, C9. Every kind of music can be read here, as the editor does it, and comes into the video.
music=$HOME/Videos/Swoomo/voice.swoomo/music; mkdir -p "$music"
for f in /music/*.*; do
  [ "${f##*.}" != sh ] || continue
  "$(dirname "$helper")/swoomo-ffmpeg" -v error -nostdin -y -i "$f" -map 0:a:0 -map_metadata -1 -af aresample=48000 -c:a pcm_s16le -bitexact -f wav "$music/1.wav" >>/tmp/m.log 2>&1 && [ -s "$music/1.wav" ] || fail "reading $f" /tmp/m.log
done
echo '{"schema_version":16,"music":{"file":"1.wav","volume":1.0},"click":{"sound":"soft"},"rows":{"microphone":{"hidden":true}}}' >"$music/../project.json"
swoomo export "$music/.." "/out/$name-music.mp4" --size 720 --fps 30 --force >>/tmp/m.log 2>&1 || fail "a video with music" /tmp/m.log
grep -i "music is not heard" /tmp/m.log | say || true
# A8. A voice that was spoken afterwards, in a recording without any sound.
{ swoomo record --fake --name spoken --seconds 5 && p=$HOME/Videos/Swoomo/spoken.swoomo && mkdir -p "$p/voice" && cp /voice.wav "$p/voice/1.wav" \
  && echo '{"schema_version":17,"takes":[{"file":"1.wav","from":0,"to":4000000000,"pieces":[{"start":500000000,"end":4500000000,"from":0,"to":4000000000}]}]}' >"$p/project.json" \
  && swoomo export "$p" "/out/$name-spoken.mp4" --size 720 --fps 30 --force; } >/tmp/s.log 2>&1 || fail "a voice that was spoken afterwards" /tmp/s.log
# R17. Videos of other programs: VP8, VP9, AV1, HEVC and MPEG-4.
for f in /videos/*.webm /videos/*.mp4; do swoomo import "$f" >>/tmp/f.log 2>&1 || fail "opening $f" /tmp/f.log; done
swoomo export "$HOME/Videos/Swoomo/av1-opus.swoomo" "/out/$name-film.mp4" --plain --force >>/tmp/f.log 2>&1 || fail "a film" /tmp/f.log
echo "opened $(ls -d "$HOME"/Videos/Swoomo/*-*.swoomo | grep -cE '(opus|vorbis|aac|mp3).swoomo') videos of other programs" | say
# The editor, filmed by the recorder.
SWOOMO_STATS=play app --edit "$HOME/Videos/Swoomo/$name.swoomo" >/tmp/ed.log 2>&1 & sleep 3
swoomo record --name editor --seconds 4 >/tmp/r2.log 2>&1 || fail "recording the editor" /tmp/r2.log
grep -q preview /tmp/ed.log && echo "the editor plays: $(grep preview /tmp/ed.log | sed 's/preview: //; s/,.*//' | tr '\n' ',')" | say || fail "opening the editor" /tmp/ed.log
swoomo export "$HOME/Videos/Swoomo/editor.swoomo" "/out/$name-editor.mp4" --plain --force >/tmp/e.log 2>&1 || fail export /tmp/e.log
# The same, started from the app itself: it hides, records and shows the result.
swoomo record toggle >/dev/null; sleep 8; swoomo status | grep -E 'state|seconds' | tr -d '\n' | say; echo
swoomo record toggle >/dev/null; sleep 3; ls "$HOME/Videos/Swoomo" | say
if [ -e /usr/bin/swoomo ]; then dpkg -r swoomo >/dev/null 2>&1; echo "left after removal: $(find / -xdev -name '*swoomo*' -not -path '/proc/*' -not -path '/root/home/*' -not -path '/run/*' -not -path '/out/*' -not -path '/package/*' 2>/dev/null | tr '\n' ' ')" | say; fi

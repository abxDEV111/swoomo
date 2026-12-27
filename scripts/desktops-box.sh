#!/usr/bin/env bash
# Runs a command on an invisible KDE, Sway or Hyprland, as they are in the newest
# Arch Linux: with their own window manager, their recording portal and PipeWire.
# This computer's graphics card draws them. Nothing shows on your screen, and your
# pointer, sound and settings are left alone.
#
# Usage: scripts/desktops-box.sh kde|sway|hyprland <command> [arguments]
# IN: a program that starts others in there, such as `$IN target/release/swoomo-app`.
# The command itself runs outside.
# PICTURE: an X11 screen that shows the desktop, for ffmpeg's x11grab.
# BOX: `docker exec $BOX xdotool ...` clicks and types in there.
# LOGS: a folder with what the desktop itself says. LOG=FOLDER keeps it. Beside it is
# `home`, the home of the programs in there.
set -euo pipefail
desktop=$1; shift
export SWOOMO_FAKE_CAMERA=${SWOOMO_FAKE_CAMERA:-1}
export SWOOMO_FAKE_VOICE=${SWOOMO_FAKE_VOICE-$(realpath "$(dirname "$0")/../crates/audio/tests/voice.wav")}
export SWOOMO_UPDATE_FROM=${SWOOMO_UPDATE_FROM-}
export LC_ALL=C.UTF-8; unset LANGUAGE
card=/dev/dri/renderD128
[ -r $card ] || { echo "no graphics card at $card" >&2; exit 1; }
image=swoomo-test-desktops:1
docker image inspect $image >/dev/null 2>&1 || docker build -q -t $image - >/dev/null <<'D'
FROM archlinux:latest
RUN pacman -Syu --noconfirm --needed kwin xdg-desktop-portal-kde sway swaybg xdg-desktop-portal-wlr hyprland xdg-desktop-portal-hyprland \
  xdg-desktop-portal pipewire wireplumber pipewire-pulse mesa xorg-server-xvfb xorg-xwayland xdotool wtype grim dbus foot ttf-dejavu wayland-utils procps-ng >/dev/null 2>&1 \
  && rm -rf /var/cache/pacman/pkg/*
# With special rights, they do not start in here.
RUN for f in $(getcap -r /usr/bin | cut -d' ' -f1); do setcap -r $f; done
D
# The driver in there wants a newer Linux than many computers have. So they get this
# computer's own, with what it needs and Arch has not.
repo=$(realpath "$(dirname "$0")/.."); driver=$repo/target/driver; libs=/usr/lib/x86_64-linux-gnu
if [ ! -d "$driver" ]; then
  mkdir -p "$driver.new/dri"
  name=$(sed -n 's/^DRIVER=//p' /sys/class/drm/card*/device/uevent | head -1)
  case $name in amdgpu) name=radeonsi ;; i915 | xe) name=iris ;; esac
  cp -L $libs/dri/${name}_dri.so "$driver.new/dri/"
  cp -L $libs/libEGL_mesa.so.0 $libs/libgbm.so.1 $libs/libglapi.so.0 "$driver.new/"
  docker run --rm --network none $image ls /usr/lib >"$driver.new/there"
  ldd $libs/libEGL_mesa.so.0 "$driver.new/dri/${name}_dri.so" | awk '/=> \//{print $3}' | sort -u | while read -r f; do
    grep -qx "$(basename "$f")" "$driver.new/there" || cp -L "$f" "$driver.new/"
  done
  mv "$driver.new" "$driver"
fi
n=377
while exec 9>"/tmp/swoomo-box-$n.lock"; [ -e /tmp/.X11-unix/X$n ] || ! flock -n 9; do n=$((n + 1)); done
dir=$(mktemp -d)
# A folder of its own for the screen: scripts/x11-box.sh says why.
mkdir -m 1777 "$dir/x11"; ln -sfn "$dir/x11/X$n" /tmp/.X11-unix/X$n
mkdir -p "$dir"/{home,logs} "$dir/home/.config"/{sway,hypr,xdg-desktop-portal-wlr,pipewire/pipewire.conf.d}
conf=$dir/home/.config
cat >"$conf/pipewire/pipewire.conf.d/silent.conf" <<'X'
context.objects = [ { factory = adapter args = { factory.name = support.null-audio-sink node.name = silent media.class = Audio/Sink audio.position = [ FL FR ] } } ]
X
# Whoever records chooses the screen that is named here.
echo "Monitor: X11-1" >"$dir/home/screen"
printf '[screencast]\nchooser_type=simple\nchooser_cmd=cat %s\nmax_fps=60\n' "$dir/home/screen" >"$conf/xdg-desktop-portal-wlr/config"
printf 'output * mode 1920x1080 bg #335577 solid_color\nfocus_follows_mouse no\ndefault_border none\nxwayland disable\n' >"$conf/sway/config"
printf '#!/bin/sh\necho "[SELECTION]/screen:$(hyprctl monitors | sed -n "s/^Monitor \\([^ ]*\\) .*/\\1/p" | head -1)"\n' >"$dir/pick"; chmod +x "$dir/pick"
printf 'screencopy {\n  custom_picker_binary = %s\n  max_fps = 60\n}\n' "$dir/pick" >"$conf/hypr/xdph.conf"
cat >"$conf/hypr/hyprland.lua" <<'X'
hl.monitor({ output = "", mode = "1920x1080@60", position = "0x0", scale = "1" })
hl.config({ general = { gaps_in = 0, gaps_out = 0, border_size = 0 }, animations = { enabled = false },
  decoration = { shadow = { enabled = false }, blur = { enabled = false } },
  misc = { force_default_wallpaper = 0, disable_hyprland_logo = true, disable_splash_rendering = true, background_color = 0xff335577 },
  ecosystem = { no_update_news = true, no_donation_nag = true } })
X
[ "$desktop" != hyprland ] || cat >"$conf/kwinrulesrc" <<'X'
[General]
count=1
rules=1
[1]
Description=All
fullscreen=true
fullscreenrule=2
noborder=true
noborderrule=2
X
# A plain Sway shows nothing. Its only window is an X11 screen, and on that lies the
# desktop. Hyprland cannot lie on X11, so KDE is between them, and shows it without a frame.
cat >"$dir/start" <<X
cd $dir; export HOME=$dir/home XDG_RUNTIME_DIR=$dir XDG_CACHE_HOME=$dir/cache
run() { local log=\$1; shift; "\$@" >>$dir/logs/\$log 2>&1 & }
printf 'output * mode 1920x1080\ndefault_border none\nxwayland disable\n' >$dir/outer
echo 'exec Xwayland :$n -nolisten tcp -fullscreen >$dir/logs/xwayland 2>&1' >>$dir/outer
WLR_BACKENDS=headless run outer sway -c $dir/outer
while ! xdotool getmouselocation >/dev/null 2>&1; do sleep 0.1; done
run pipewire pipewire; while [ ! -S $dir/pipewire-0 ]; do sleep 0.1; done; run wireplumber wireplumber; run pipewire-pulse pipewire-pulse
case $desktop in
kde)
  export XDG_CURRENT_DESKTOP=KDE KDE_FULL_SESSION=true KDE_SESSION_VERSION=6
  run desktop kwin_wayland --x11-display :$n --width 1920 --height 1080 --no-lockscreen --no-global-shortcuts --socket wayland-test ;;
sway)
  export XDG_CURRENT_DESKTOP=sway
  WLR_BACKENDS=x11 run desktop sway -c $conf/sway/config ;;
hyprland)
  export XDG_CURRENT_DESKTOP=Hyprland
  run between kwin_wayland --x11-display :$n --width 1920 --height 1080 --no-lockscreen --no-global-shortcuts --socket wayland-between
  while [ ! -S $dir/wayland-between ]; do sleep 0.1; done
  WAYLAND_DISPLAY=wayland-between run desktop Hyprland -c $conf/hypr/hyprland.lua ;;
esac
# The last socket is the desktop's.
want=$([ $desktop = hyprland ] && echo 3 || echo 2)
until [ "\$(ls $dir | grep -c '^wayland-[a-z0-9]*\$')" -ge \$want ]; do sleep 0.1; done
export WAYLAND_DISPLAY=\$(ls -t $dir | grep '^wayland-[a-z0-9]*\$' | head -1)
export HYPRLAND_INSTANCE_SIGNATURE=\$(ls $dir/hypr 2>/dev/null | head -1)
dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_RUNTIME_DIR HYPRLAND_INSTANCE_SIGNATURE KDE_FULL_SESSION KDE_SESSION_VERSION HOME DISPLAY
[ $desktop = sway ] && run portal /usr/lib/xdg-desktop-portal-wlr -l ${WLR_SAYS:-INFO}
[ $desktop = kde ] && run portal /usr/lib/xdg-desktop-portal-kde
[ $desktop = hyprland ] && run portal /usr/lib/xdg-desktop-portal-hyprland -v
sleep 1; run portals /usr/lib/xdg-desktop-portal -v
sleep 1; env | grep -vE '^(DISPLAY|PWD|OLDPWD|SHLVL|_)=' >$dir/env; echo "\$WAYLAND_DISPLAY" >$dir/ready
wait
X
box=$(docker run -d --rm --network none --user "$(id -u):$(id -g)" --device $card --group-add "$(stat -c %g $card)" -v /etc/passwd:/etc/passwd:ro \
  -v "$dir/x11:/tmp/.X11-unix" -v "$dir:$dir" -v "$repo:$repo:ro" -v "$repo/target:$repo/target" --ipc=host \
  -v "$driver:/driver:ro" -e LD_LIBRARY_PATH=/driver -e LIBGL_DRIVERS_PATH=/driver/dri -e GBM_BACKENDS_PATH=/driver -e DISPLAY=:$n -e DBUS_SESSION_BUS_ADDRESS="unix:path=$dir/bus" $image bash -c "dbus-daemon --session --nofork --address=unix:path=$dir/bus & exec bash $dir/start >$dir/logs/start 2>&1")
trap '[ -z "${LOG-}" ] || { mkdir -p "$LOG"; cp -r "$dir/logs/." "$LOG"; }; docker kill "$box" >/dev/null 2>&1 || true; rm -rf "$dir"; rm -f /tmp/.X11-unix/X$n /tmp/swoomo-box-$n.lock' EXIT
for _ in $(seq 150); do [ -s "$dir/ready" ] && break; sleep 0.1; done
[ -s "$dir/ready" ] || { echo "$desktop did not start" >&2; tail -n 20 "$dir"/logs/* >&2; exit 1; }
cat >"$dir/in" <<X
#!/usr/bin/env bash
more=(); for v in \${!SWOOMO_*}; do more+=(-e "\$v"); done
exec docker exec --env-file $dir/env -e XDG_SESSION_TYPE=wayland -e PULSE_SERVER=unix:$dir/pulse/native -e LC_ALL "\${more[@]}" -w "\$PWD" $box "\$@"
X
chmod +x "$dir/in"
IN="$dir/in" PICTURE=:$n BOX="$box" LOGS="$dir/logs" BUS="unix:path=$dir/bus" "$@"

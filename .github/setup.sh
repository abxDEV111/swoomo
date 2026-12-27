#!/usr/bin/env bash
# Prepares a computer of GitHub for our scripts. Every tool has a fixed version, so
# that a build of tomorrow is like that of today. `check` also gets what the tests need.
set -euo pipefail
cd "$(dirname "$0")/.."
RUST=1.99.0 DENY=0.22.3
DENY_SUM=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c

packages=(libpipewire-0.3-dev squashfs-tools)
[ "${1:-}" != check ] || packages+=(libinput-dev libudev-dev dbus pulseaudio-utils ffmpeg libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 libegl1 libgl1
  fonts-noto-core fonts-noto-cjk) # For Arabic and Chinese texts in a video.
sudo apt-get update -qq
sudo apt-get install -y -qq --no-install-recommends "${packages[@]}" >/dev/null

rustup toolchain install $RUST --profile minimal --component clippy --no-self-update
rustup default $RUST
if [ "${1:-}" = check ]; then
  dir=$(mktemp -d)
  curl -fsSL -o "$dir/deny.tar.gz" https://github.com/EmbarkStudios/cargo-deny/releases/download/$DENY/cargo-deny-$DENY-x86_64-unknown-linux-musl.tar.gz
  echo "$DENY_SUM  $dir/deny.tar.gz" | sha256sum -c --quiet
  tar xf "$dir/deny.tar.gz" -C "$dir" --strip-components=1
  sudo install "$dir/cargo-deny" /usr/local/bin/
  # The invisible desktops put their sockets there.
  sudo mkdir -p /tmp/.X11-unix && sudo chmod 1777 /tmp/.X11-unix
  # Sometimes the server of Docker does not answer. Later, nothing asks it again.
  for wait in 10 30 60 0; do docker pull -q debian:10 && break; [ $wait != 0 ] || exit 1; sleep $wait; done
  scripts/x11-box.sh true
fi
[ -x .deps/sw/bin/ffmpeg ] || scripts/build-ffmpeg.sh

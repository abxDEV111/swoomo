#!/usr/bin/env bash
# Starts a native-ui binary inside old distributions, each on its own virtual
# screen with software graphics. Build it for glibc 2.17 first:
#   cargo zigbuild --release -p native-ui --target x86_64-unknown-linux-gnu.2.17
#
# Usage: old-distros.sh <native-ui binary> <picture folder> [image...]
set -eu
if [ "${1:-}" != --inside ]; then
  bin=$(realpath "$1") out=$(realpath "$2") me=$(realpath "$0"); shift 2
  [ $# -gt 0 ] || set -- centos:7 ubuntu:16.04 ubuntu:18.04 debian:10
  for image in "$@"; do
    docker run --rm --cpus 2 -m 2g -v "$bin:/native-ui:ro" -v "$me:/run.sh:ro" -v "$out:/out" "$image" bash /run.sh --inside &
  done
  wait
  exit
fi
. /etc/os-release; name=$ID-$VERSION_ID
if command -v yum >/dev/null; then
  sed -i 's/^mirrorlist/#&/; s|^#baseurl=http://mirror.centos.org|baseurl=http://vault.centos.org|' /etc/yum.repos.d/*.repo
  yum -y -q install xorg-x11-server-Xvfb mesa-dri-drivers mesa-libEGL mesa-libGLES libxkbcommon-x11 libXcursor libXi libXrandr >/tmp/i.log 2>&1 || { tail -5 /tmp/i.log; exit 1; }
else
  if [ "$name" = debian-10 ]; then
    sed -i 's|deb.debian.org|archive.debian.org|; s|security.debian.org|archive.debian.org|; /-updates/d' /etc/apt/sources.list
  fi
  gl="libegl1 libgles2"; [ "$name" != ubuntu-16.04 ] || gl="libegl1-mesa libgles2-mesa"
  export DEBIAN_FRONTEND=noninteractive
  { apt-get update -qq && apt-get install -y -qq --no-install-recommends xvfb libgl1-mesa-dri $gl libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 libx11-xcb1; } >/tmp/i.log 2>&1 || { tail -5 /tmp/i.log; exit 1; }
fi
Xvfb :9 -screen 0 1600x960x24 >/dev/null 2>&1 & sleep 2
cd /tmp; export DISPLAY=:9 XDG_RUNTIME_DIR=/tmp RUST_BACKTRACE=0
timeout 40 /native-ui 2 "/out/$name.png" 2>&1 | grep -vE '^ +([0-9]+: |at )' | sed "s/^/[$name] /" | head -12

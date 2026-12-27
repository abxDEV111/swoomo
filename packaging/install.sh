#!/bin/sh
# Installs Swoomo, a screen recorder with smooth zooms, for the user who runs this.
# It needs no password. All of it lies in the home folder:
#
#   ~/.local/lib/swoomo/                    the program
#   ~/.local/bin/swoomo, swoomo-app         the commands
#   ~/.local/share/applications, icons      the entry in the menu
#
# Usage: curl -fsSL https://github.com/abxDEV111/swoomo/releases/latest/download/install.sh | sh
# To remove it:                                                      ... | sh -s -- --remove
# Recordings and settings always stay.
#
# It uses only what every Linux has. scripts/test-install.sh tries it in many
# awkward situations.
set -eu

# All of it is in a function, so nothing runs if only half of this file arrives.
main() {
  latest=${SWOOMO_UPDATE_FROM:-https://github.com/abxDEV111/swoomo/releases/latest/download/latest.json}
  case "${1:-}" in
    "" | --remove) ;;
    *) stop "Unknown option $1. There is only --remove." ;;
  esac
  [ "$(id -u)" != 0 ] || stop "Run this as yourself, without sudo. Swoomo belongs into your own home folder."
  case "${HOME:-}" in
    /*) [ -d "$HOME" ] || stop "Your home folder $HOME does not exist." ;;
    *) stop "It is not known where your home folder is: the variable HOME does not say it." ;;
  esac
  place=$HOME/.local/lib/swoomo
  data=$(own "${XDG_DATA_HOME:-}" "$HOME/.local/share")
  [ "${1:-}" != --remove ] || { remove; return; }

  [ "$(uname -s) $(uname -m)" = "Linux x86_64" ] || stop "Swoomo runs only on Linux computers with an Intel or AMD processor (x86_64)."
  if ls /lib/ld-musl-* >/dev/null 2>&1 && ! ls /lib64/ld-linux-x86-64* >/dev/null 2>&1; then
    stop "Swoomo needs glibc, and this system has musl."
  fi
  have curl || have wget || stop "This needs the program curl or wget."
  have sha256sum || have shasum || have openssl || stop "This needs the program sha256sum."
  for folder in "$place" "$HOME/.local/bin" "$data/applications" "$data/icons/hicolor/scalable/apps" "$(own "${XDG_CONFIG_HOME:-}" "$HOME/.config")/swoomo"; do
    may_write "$folder"
  done

  dir='' try=''
  trap 'rm -rf ${dir:+"$dir"} ${try:+"$try"}' EXIT
  trap 'exit 1' HUP INT TERM
  near=$(there "$place")
  can_start "$near" || stop "No program may start in the folder $near, and Swoomo has to lie there. Its disk is probably mounted with \"noexec\", or it is a disk of Windows."
  # Rather not in the home folder, but in /tmp often nothing may start, or it is small.
  for folder in "${TMPDIR:-/tmp}" /var/tmp "$near"; do
    if can_start "$folder" && has_room "$folder"; then break; fi
    folder=
  done
  if [ -z "$folder" ] || ! has_room "$near"; then no_room; fi
  dir=$(mktemp -d "$folder/swoomo.XXXXXX")

  get "$latest" "$dir/latest.json" || stop "The newest version cannot be found. Is this computer online?"
  file=$(field file) sum=$(field sha256) version=$(field version)
  [ -n "$file" ] && [ -n "$sum" ] || stop "The answer about the newest version cannot be read. In some networks, one has to log in with a browser first."
  echo "Getting Swoomo $version ..."
  app=$dir/Swoomo.AppImage
  get "$file" "$app" show || { has_room "$dir" || no_room; stop "The download has stopped before the end. Please try again."; }
  [ "$(sum_of "$app")" = "$sum" ] || stop "The download is damaged. Please try again."
  chmod +x "$app"

  # The file starts by itself where FUSE is there. Elsewhere it is unpacked, and
  # Swoomo keeps it like that.
  if "$app" --version >/dev/null 2>"$dir/why"; then
    "$app" install || failed
  else
    (cd "$dir" && "$app" --appimage-extract >/dev/null 2>>"$dir/why") || does_not_start
    "$dir/squashfs-root/AppRun" --version >/dev/null 2>"$dir/why" || does_not_start
    APPDIR=$dir/squashfs-root APPIMAGE=$app "$dir/squashfs-root/AppRun" install || failed
  fi
  case ":$PATH:" in
    *":$HOME/.local/bin:"*) echo "In a terminal, it is called swoomo." ;;
    *) echo "In a terminal, it is called ~/.local/bin/swoomo. After the next login, swoomo may be enough." ;;
  esac
}

stop() { echo "$1" >&2; exit 1; }

have() { command -v "$1" >/dev/null 2>&1; }

# The first one if it is a whole path, or else the second. That is the rule for the
# variables with the folders.
own() { case "$1" in /*) echo "$1" ;; *) echo "$2" ;; esac; }

# The nearest folder on the way to this one that is there already.
there() {
  at=$1
  while [ ! -e "$at" ] && [ ! -L "$at" ]; do at=$(dirname "$at"); done
  echo "$at"
}

may_write() {
  at=$(there "$1")
  [ -d "$at" ] || stop "$at has to be a folder, and it is none. Please move it away, and try again."
  [ ! -w "$at" ] || [ ! -x "$at" ] || return 0
  if [ -O "$at" ] 2>/dev/null; then stop "Swoomo may not write into the folder $at."; fi
  stop "Swoomo may not write into the folder $at, because it belongs to somebody else. This makes it yours: sudo chown -R $(id -un) \"$at\""
}

# Whether a program can start there, and whether there can be links.
can_start() {
  try=$(mktemp -d "$1/swoomo.XXXXXX" 2>/dev/null) || { try=''; return 1; }
  can=no
  if printf '#!/bin/sh\nexit 0\n' >"$try/a" && chmod +x "$try/a" && ln -s a "$try/b" && "$try/b"; then can=yes; fi 2>/dev/null
  rm -rf "$try"; try=''
  [ $can = yes ]
}

# The file has 31 MB, and what is unpacked has 78.
has_room() {
  free=$(df -Pk "$1" 2>/dev/null | awk 'NR == 2 { print $(NF - 2) }' 2>/dev/null) || return 0
  case "$free" in "" | *[!0-9]*) return 0 ;; esac
  [ "$free" -ge 120000 ]
}

no_room() { stop "There is not enough room on the disk. Swoomo needs 120 MB in your home folder, and for a moment as much again."; }

# It has said itself why.
failed() { has_room "$near" || no_room; exit 1; }

does_not_start() {
  has_room "$dir" || no_room
  [ ! -e /etc/NIXOS ] || stop "NixOS starts programs of others only with a tool. Download the AppImage from https://github.com/abxDEV111/swoomo/releases/latest, and start it with: appimage-run Swoomo-x86_64.AppImage"
  tail -n 3 "$dir/why" >&2
  stop "Swoomo does not start on this computer. It needs a 64-bit Linux with glibc 2.17 or newer."
}

# What stands behind this name in latest.json. Every name has a line of its own.
field() { sed -n "s/^ *\"$1\": *\"\([^\"]*\)\".*/\1/p" "$dir/latest.json" | head -n 1; }

sum_of() {
  # They say the sum first, and only openssl says it last.
  if have sha256sum; then sha256sum <"$1" | cut -d ' ' -f 1
  elif have shasum; then shasum -a 256 <"$1" | cut -d ' ' -f 1
  else openssl dgst -sha256 <"$1" | sed 's/.* //'; fi
}

# Address, file, and `show` for a bar. If one program cannot do it, the other may.
get() {
  : >"$dir/why"
  if have curl && with_curl "$@"; then return 0; fi
  if have wget && with_wget "$@"; then return 0; fi
  tail -n 2 "$dir/why" >&2
  return 1
}

# A curl from a snap may not write into these folders, so the shell does it.
with_curl() {
  for turn in 1 2 3 4; do
    code=0
    if [ "${3:-}" = show ] && [ -t 2 ]; then
      curl -fL --progress-bar --connect-timeout 20 --speed-limit 1 --speed-time 60 "$1" >"$2" || code=$?
    else
      curl -fsSL --connect-timeout 20 --speed-limit 1 --speed-time 60 "$1" >"$2" 2>"$dir/why" || code=$?
    fi
    case $code in
      0) return 0 ;;
      # Too slow, or the connection broke. Again is worth it.
      16 | 18 | 28 | 35 | 52 | 55 | 56 | 92) [ "$turn" = 4 ] || sleep "$turn" ;;
      *) return 1 ;;
    esac
  done
  return 1
}

with_wget() { wget -nv -T 60 -t 4 -O - "$1" >"$2" 2>>"$dir/why"; }

remove() {
  # Swoomo knows best what belongs to it. This is for one that does not start.
  if [ ! -e "$place" ] && [ ! -L "$place" ]; then echo "Swoomo is not installed here."; return 0; fi
  [ ! -x "$place/swoomo" ] || "$place/swoomo" install --undo || true
  [ -e "$place" ] || return 0
  for name in swoomo swoomo-app; do
    case "$(readlink "$HOME/.local/bin/$name" || true)" in "$place"/*) rm -f "$HOME/.local/bin/$name" ;; esac
  done
  rm -f "$data/applications/swoomo.desktop" "$data/icons/hicolor/scalable/apps/swoomo.svg"
  rm -rf "$place"
  echo "Swoomo is removed. Your recordings and settings stay."
}

main "$@"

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
set -eu

# All of it is in a function, so nothing runs if only half of this file arrives.
main() {
  latest=${SWOOMO_UPDATE_FROM:-https://github.com/abxDEV111/swoomo/releases/latest/download/latest.json}
  place=$HOME/.local/lib/swoomo
  case "${1:-}" in
    "") ;;
    --remove) remove; return ;;
    *) stop "Unknown option $1. There is only --remove." ;;
  esac
  [ "$(id -u)" != 0 ] || stop "Run this as yourself, without sudo. Swoomo belongs into your own home folder."
  [ "$(uname -s) $(uname -m)" = "Linux x86_64" ] || stop "Swoomo runs only on Linux computers with an Intel or AMD processor (x86_64)."
  if ls /lib/ld-musl-* >/dev/null 2>&1 && ! ls /lib64/ld-linux-x86-64* >/dev/null 2>&1; then
    stop "Swoomo needs glibc, and this system has musl."
  fi
  command -v sha256sum >/dev/null || stop "This needs the program sha256sum."

  dir=$(mktemp -d "${TMPDIR:-/tmp}/swoomo.XXXXXX")
  trap 'rm -rf "$dir"' EXIT
  trap 'exit 1' INT TERM
  get "$latest" "$dir/latest.json" || stop "The newest version cannot be found. Is this computer online?"
  file=$(field file) sum=$(field sha256) version=$(field version)
  [ -n "$file" ] && [ -n "$sum" ] || stop "The answer about the newest version cannot be read."
  echo "Getting Swoomo $version ..."
  app=$dir/Swoomo.AppImage
  get "$file" "$app" || stop "The download has stopped before the end."
  echo "$sum  $app" | sha256sum -c >/dev/null 2>&1 || stop "The download is damaged. Please try again."
  chmod +x "$app"

  # The file starts by itself where FUSE is there. Elsewhere it is unpacked, and
  # Swoomo keeps it like that.
  if "$app" --version >/dev/null 2>&1; then
    "$app" install
  else
    (cd "$dir" && "$app" --appimage-extract >/dev/null 2>&1) || stop "Swoomo cannot be unpacked on this computer."
    "$dir/squashfs-root/AppRun" --version >/dev/null 2>&1 || stop "Swoomo does not start on this computer."
    APPDIR=$dir/squashfs-root APPIMAGE=$app "$dir/squashfs-root/AppRun" install
  fi
  case ":$PATH:" in
    *":$HOME/.local/bin:"*) echo "In a terminal, it is called swoomo." ;;
    *) echo "In a terminal, it is called ~/.local/bin/swoomo. After the next login, swoomo may be enough." ;;
  esac
}

stop() { echo "$1" >&2; exit 1; }

# What stands behind this name in latest.json. Every name has a line of its own.
field() { sed -n "s/^ *\"$1\": *\"\([^\"]*\)\".*/\1/p" "$dir/latest.json" | head -n 1; }

get() { # address, file
  if command -v curl >/dev/null; then
    if [ -t 2 ]; then curl -fL --progress-bar -o "$2" "$1"; else curl -fsSL -o "$2" "$1"; fi
  elif command -v wget >/dev/null; then
    wget -q -O "$2" "$1"
  else
    stop "This needs the program curl or wget."
  fi
}

remove() {
  # Swoomo knows best what belongs to it. This is for one that does not start.
  [ ! -x "$place/swoomo" ] || "$place/swoomo" install --undo || true
  [ -e "$place" ] || return 0
  for name in swoomo swoomo-app; do
    case "$(readlink "$HOME/.local/bin/$name" || true)" in "$place"/*) rm -f "$HOME/.local/bin/$name" ;; esac
  done
  data=${XDG_DATA_HOME:-$HOME/.local/share}
  rm -f "$data/applications/swoomo.desktop" "$data/icons/hicolor/scalable/apps/swoomo.svg"
  rm -rf "$place"
  echo "Swoomo is removed. Your recordings and settings stay."
}

main "$@"

#!/usr/bin/env bash
# U9. Installs Swoomo as a new user would, updates it to a made-up version, goes
# back, and removes it, all without a password. Also tries everything that must be
# refused. Once on this computer, where the AppImage starts as a file, and in old
# distributions without FUSE, where it has to be unpacked. Each has a home folder of
# its own, so your Swoomo stays as it is. `x11` and `gnome` do it with the windows,
# on invisible desktops: see scripts/test-update-window.sh. Run scripts/package.sh
# first, or name another folder with PACKAGES=/FOLDER. All at once, it takes about a
# minute.
#
# Usage: scripts/test-update.sh [here | x11 | gnome | IMAGE]...  logs: target/update/
set -eu
if [ "${1:-}" != --inside ]; then
  cd "$(dirname "$0")/.."
  out=$PWD/target/update; rm -rf "$out"; mkdir -p "$out"
  [ $# -gt 0 ] || set -- here x11 gnome centos:7 ubuntu:18.04
  python3 scripts/made-up-release.py >"$out/release" & server=$!
  trap 'kill $server' EXIT
  for _ in $(seq 300); do [ "$(wc -l <"$out/release")" = 2 ] && break; sleep 0.1; done
  . "$out/release"
  jobs=()
  for where in "$@"; do
    name=${where/:/-}
    if [ "$where" = x11 ] || [ "$where" = gnome ]; then
      "scripts/$where-box.sh" scripts/test-update-window.sh "$where"
    elif [ "$where" = here ]; then
      mkdir "$out/home"
      env -i PATH=/usr/local/bin:/usr/bin:/bin HOME="$out/home" SWOOMO_UPDATE_FROM="$SWOOMO_UPDATE_FROM" SWOOMO_UPDATE_KEY="$SWOOMO_UPDATE_KEY" bash scripts/test-update.sh --inside
    else
      # Its home folder has room for one Swoomo, but not for two unpacked ones.
      docker run --rm --cpus 2 -m 2g --network host --tmpfs /small:size=130m,mode=777,exec --tmpfs /home:size=1200m,mode=777,exec -v "$PWD/scripts/test-update.sh:/run.sh:ro" \
        -e SWOOMO_UPDATE_FROM="$SWOOMO_UPDATE_FROM" -e SWOOMO_UPDATE_KEY="$SWOOMO_UPDATE_KEY" -e TOOLS=1 "$where" bash /run.sh --inside
    fi >"$out/$name.log" 2>&1 & jobs+=("$name:$!")
  done
  failed=0
  for j in "${jobs[@]}"; do
    name=${j%:*}
    wait "${j#*:}" && end=PASS || { end=FAIL; failed=1; }
    echo "$end  $name: $(grep -c '^ok' "$out/$name.log") checks"
    [ $end = PASS ] || grep -A8 '^not ok' "$out/$name.log" || tail -5 "$out/$name.log"
  done
  exit $failed
fi

if [ -n "${TOOLS:-}" ]; then
  # A new user, who may not become root.
  { command -v curl || command -v wget || { apt-get update -qq && apt-get install -y -qq --no-install-recommends wget ca-certificates; }; } >/dev/null 2>&1
  useradd -d /home/new -m new
  exec su new -c "TOOLS= IN_BOX=yes HOME=/home/new SWOOMO_UPDATE_FROM=$SWOOMO_UPDATE_FROM SWOOMO_UPDATE_KEY=$SWOOMO_UPDATE_KEY bash /run.sh --inside"
fi
cd "$HOME"
at=${SWOOMO_UPDATE_FROM%/good/latest.json}
place=$HOME/.local/lib/swoomo
say=$(mktemp)
# What it is, what it should end with (0 or 1), what it should say, and the command.
check() {
  local name=$1 end=$2 text=$3 got=0; shift 3
  "$@" >"$say" 2>&1 || got=1
  if [ $got = "$end" ] && grep -qF -- "$text" "$say"; then echo "ok      $name"; else echo "not ok  $name: ended with $got, wanted \"$text\""; cat "$say"; exit 1; fi
}
load() { if command -v curl >/dev/null; then curl -fsSL "$1"; else wget -qO- "$1"; fi; }
from() { local kind=$1; shift; SWOOMO_UPDATE_FROM=$at/$kind/latest.json "$@"; }
run_installer() { load "$at/now/install.sh" | from now sh -s -- "$@"; }
swoomo() { "$HOME/.local/bin/swoomo" "$@"; }
version() { swoomo --version; }
# Every file, with its size and time, to see that nothing has changed.
all() { find "$place" -mindepth 1 -maxdepth 1 -printf '%f %s %T@ %l\n' | sort; }

now=$(load "$at/now/latest.json" | sed -n 's/^ *"version": *"\(.*\)".*/\1/p')
check "it installs with one line" 0 "is in the menu now" run_installer
check "the command works" 0 "swoomo $now" version
unpacked=; [ ! -d "$place/unpacked" ] || unpacked=yes
[ "$unpacked" = "${IN_BOX:-}" ] || { echo "not ok  it is unpacked only where that is needed"; exit 1; }
echo "ok      it is unpacked only where that is needed (${unpacked:-no} here)"
check "the second command is the window" 0 "swoomo-app $now" "$HOME/.local/bin/swoomo-app" --version
entry=$HOME/.local/share/applications/swoomo.desktop
check "the entry in the menu leads to it" 0 "Exec=\"$place/swoomo-app\"" cat "$entry"
check "its icon is there" 0 "<svg" cat "$(sed -n 's/^Icon=//p' "$entry")"
check "a second installation changes nothing" 0 "is in the menu now" run_installer
[ ! -e "$place/Swoomo.AppImage.previous" ] || { echo "not ok  the same version is no version before"; exit 1; }
check "there is nothing to go back to" 1 "there is no version to go back to" swoomo update --back

before=$(all)
check "it is the newest" 0 "Swoomo $now is the newest version." from now swoomo update
check "a changed byte is refused" 1 "the download is not the file that was announced" from changed swoomo update
check "a changed answer is refused" 1 "not from the makers of Swoomo" from forged swoomo update
check "the key of somebody else is refused" 1 "not from the makers of Swoomo" from foreign swoomo update
check "an older version is not taken" 0 "Swoomo $now is the newest version." from old swoomo update
check "half a download is refused" 1 "the download has stopped before the end" from half swoomo update
check "without a release" 1 "no version of Swoomo has been published there yet" from nothing swoomo update
SWOOMO_UPDATE_FROM=http://127.0.0.1:9/ check "without a network" 1 "the server cannot be reached" swoomo update
[ "$(all)" = "$before" ] || { echo "not ok  nothing has changed"; diff <(echo "$before") <(all); exit 1; }
echo "ok      after all of these, the installed files are the same"
# Without the made-up key, it believes the owner's signature on the real release.
check "GitHub answers over a safe connection, with the owner's signature" 0 "Swoomo $now is the newest version." env -u SWOOMO_UPDATE_FROM -u SWOOMO_UPDATE_KEY "$HOME/.local/bin/swoomo" update --look

chmod a-w "$place"
check "a folder where it may not write is named" 1 "Swoomo cannot write into the folder $place" swoomo update
chmod u+w "$place"
check "it only looks" 0 "Swoomo 0.99.0 is here. You have $now." swoomo update --look
[ "$(version)" = "swoomo $now" ]
# What runs goes on, with its own files.
swoomo record --fake --seconds 6 --name during >"$HOME/record.log" 2>&1 & recording=$!
sleep 1.5
check "it updates while something is recorded" 0 "Swoomo 0.99.0 is checked and in its place" swoomo update
kill -0 $recording 2>/dev/null || { echo "not ok  the recording went on"; cat "$HOME/record.log"; exit 1; }
wait $recording && check "the recording is whole" 0 "section 1: 6.0" swoomo info "$HOME/Videos/Swoomo/during.swoomo"
check "the new one runs" 0 "swoomo 0.99.0" version
check "and is the newest" 0 "Swoomo 0.99.0 is the newest version." swoomo update
check "it goes back" 0 "Swoomo $now is back" swoomo update --back
check "the old one runs" 0 "swoomo $now" version
check "it stays quiet about the other one" 0 '"skipped": "0.99.0"' cat "$HOME/.config/swoomo/versions.json"
check "the file can lie elsewhere" 0 "Swoomo 0.99.0 is checked" from moved swoomo update
[ "$(find "$place" -maxdepth 1 -name '*.new' | wc -l)" = 0 ]
check "an older file does not replace it" 1 "a newer Swoomo is installed already (0.99.0)" run_installer

# Shortcuts that somebody has added to GNOME, in a file of this home folder.
export XDG_CURRENT_DESKTOP=GNOME GSETTINGS_BACKEND=keyfile
keys=org.gnome.settings-daemon.plugins.media-keys
list=/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings
if gsettings set $keys custom-keybindings "['$list/custom0/', '$list/swoomo-toggle/', '$list/swoomo-pause/']" 2>/dev/null; then
  gsettings set "$keys.custom-keybinding:$list/swoomo-toggle/" command "'\"swoomo\" record toggle'"
  shortcuts=yes
fi
check "it can be removed" 0 "Your recordings and settings stay." run_installer --remove
if [ -n "${shortcuts:-}" ]; then
  check "with its shortcuts, and no others" 0 "['$list/custom0/']" gsettings get $keys custom-keybindings
  check "and what they did" 0 "''" gsettings get "$keys.custom-keybinding:$list/swoomo-toggle/" command
fi
left=$(find "$HOME/.local" ! -type d); [ -z "$left" ] && [ ! -e "$place" ] || { echo "not ok  something is left: $left"; exit 1; }
[ -d "$HOME/Videos/Swoomo/during.swoomo" ] || { echo "not ok  the recording stays"; exit 1; }
echo "ok      nothing is left, and the recording stays"
if [ -n "${IN_BOX:-}" ]; then
  export HOME=/small; cd; place=$HOME/.local/lib/swoomo
  check "it installs into the last free room" 0 "is in the menu now" run_installer
  before=$(all)
  check "a full disk is named" 1 "the download cannot be saved" swoomo update
  [ "$(all)" = "$before" ] && [ "$(version)" = "swoomo $now" ] && echo "ok      and the old one still runs" || { echo "not ok  the old one still runs"; all; exit 1; }
  # One that is so damaged that it does not start.
  : >"$place/unpacked/AppRun"; chmod +x "$place/unpacked/AppRun"
  check "a damaged one can be removed" 0 "Swoomo is removed" run_installer --remove
fi

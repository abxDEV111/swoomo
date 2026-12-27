#!/usr/bin/env bash
# U9. packaging/install.sh in every awkward situation that we could think of: homes
# behind links, folders where nothing may start, full disks, missing programs, broken
# connections, and systems that Swoomo cannot run on. And once as usual on all old and
# new distributions. Each has a home folder of its own in a container. Run
# scripts/package.sh first. All at once, it takes about a minute.
#
# Usage: scripts/test-install.sh [homes | odd | IMAGE]...  logs: target/install/
set -eu
if [ "${1:-}" != --inside ]; then
  cd "$(dirname "$0")/.."
  out=$PWD/target/install; rm -rf "$out"; mkdir -p "$out"
  [ $# -gt 0 ] || set -- homes odd centos:7 ubuntu:16.04 ubuntu:18.04 debian:10 ubuntu:26.04 fedora:44 archlinux:latest opensuse/tumbleweed:latest
  python3 scripts/made-up-release.py >"$out/release" & server=$!
  trap 'kill $server' EXIT
  for _ in $(seq 300); do [ "$(wc -l <"$out/release")" = 2 ] && break; sleep 0.1; done
  . "$out/release"
  jobs=()
  for where in "$@"; do
    name=${where//[:\/]/-} image=$where
    [ "$where" != odd ] && [ "$where" != homes ] || image=fedora:44
    docker run --rm --cpus 3 -m 3g --network host --tmpfs /still:size=300m,mode=1777,noexec --tmpfs /tiny:size=20m,mode=1777,exec --tmpfs /little:size=60m,mode=1777,exec \
      -v "$PWD/scripts/test-install.sh:/run.sh:ro" -v "$PWD/${INSTALLER:-packaging/install.sh}:/install.sh:ro" \
      -e SWOOMO_UPDATE_FROM="${SWOOMO_UPDATE_FROM/good/now}" -e SWOOMO_UPDATE_KEY="$SWOOMO_UPDATE_KEY" "$image" bash /run.sh --inside "$where" >"$out/$name.log" 2>&1 & jobs+=("$name:$!")
  done
  failed=0
  for j in "${jobs[@]}"; do
    name=${j%:*}
    wait "${j#*:}" && end=PASS || { end=FAIL; failed=1; }
    echo "$end  $name: $(grep -c '^ok' "$out/$name.log") checks"
    [ $end = PASS ] || grep -A6 '^not ok' "$out/$name.log" || tail -5 "$out/$name.log"
  done
  exit $failed
fi

# Everything below runs as root in a container, and starts the installer as "new".
useradd -m new 2>/dev/null || true
at=${SWOOMO_UPDATE_FROM%/now/latest.json} wrong=0 n=0
say=/say; : >$say; chmod 666 $say
# As this user, in this home, with these variables, does the rest.
as_new() { env -i PATH="${P:-/usr/local/bin:/usr/bin:/bin}" HOME="$home" SWOOMO_UPDATE_FROM="${F:-$SWOOMO_UPDATE_FROM}" SWOOMO_UPDATE_KEY="$SWOOMO_UPDATE_KEY" $chroot --userspec=new:new / env "$@"; }
chroot=$(PATH=/usr/sbin:/usr/bin:/sbin:/bin command -v chroot)
# All files in there. Not every image has `find`.
shopt -s globstar dotglob nullglob
files() { local f; for f in "$1"/**; do if [ -L "$f" ] || [ ! -d "$f" ]; then echo "$f"; fi; done; }
# A new home folder for the next check.
fresh() { n=$((n + 1)); home=/home/new/${1:-home$n}; mkdir -p "$home"; chown -R new "$home"; }
ok() { echo "ok      $1"; }
no() { echo "not ok  $1: $2"; cat $say; wrong=1; }
# What it is, what it should end with, what it should say, and variables.
try() {
  local name=$1 end=$2 text=$3 got=0; shift 3
  (cd / && as_new "$@" sh -s -- ${O:-} </install.sh) >$say 2>&1 || got=1
  if [ $got != "$end" ]; then no "$name" "ended with $got"
  elif ! grep -qF -- "$text" $say; then no "$name" "wanted \"$text\""
  elif grep -qE "unbound|parameter not set|line [0-9]+:|sh: [0-9]+:" $say; then no "$name" "the shell complains"
  elif [ -n "$(left_over)" ]; then no "$name" "it leaves something behind"
  else ok "$name"; fi
}
left_over() { echo {/tmp,/var/tmp,/still,/tiny,/little,"$home","$home"/.local{,/lib,/lib/swoomo}}/swoomo.??????; }
starts() { local s; s=$(as_new "$home/.local/bin/swoomo" --version 2>&1) && [ "${s%% *}" = swoomo ] && ok "  and it starts" || no "  and it starts" "$s"; }
# Nothing of it may be there after a refusal.
nothing() { [ ! -e "$home/.local/lib/swoomo/Swoomo.AppImage" ] && [ ! -L "$home/.local/bin/swoomo" ] && ok "  and nothing is half there" || no "  and nothing is half there" "$(files "$home/.local")"; }
# Only these programs, and the ones of the system without what is named.
without() { rm -rf /few; mkdir /few; local f b; for f in /usr/bin/* /bin/*; do b=${f##*/}; case " $* " in *" $b "*) ;; *) ln -sf "$f" "/few/$b" ;; esac; done; P=/few; }
instead() { printf '%s\n' '#!/bin/sh' "$2" >"/few/$1.new"; chmod 755 "/few/$1.new"; mv -f "/few/$1.new" "/few/$1"; }

# A wget made of curl.
wget='to=/dev/stdout; while [ $# -gt 0 ]; do case $1 in -O) to=$2; shift ;; http*) u=$1 ;; esac; shift; done; [ "$to" != - ] || exec /usr/bin/curl -fsSL "$u"; exec /usr/bin/curl -fsSL "$u" >"$to"'

if [ "$2" != odd ] && [ "$2" != homes ]; then
  # Without a program for downloads in the image, a tiny one of ours plays wget.
  fresh
  if ! command -v curl >/dev/null && ! command -v wget >/dev/null; then without; instead wget 'exec bash /get.sh "$@"'; P=/few:/usr/bin:/bin; fi
  if [ -n "${P:-}" ]; then
    # shellcheck disable=SC2016
    printf '%s\n' 'for a; do case $a in http*) u=${a#http://} ;; esac; done' 'h=${u%%/*}; exec 3<>"/dev/tcp/${h%:*}/${h#*:}"; printf "GET /%s HTTP/1.0\r\n\r\n" "${u#*/}" >&3' 'read -r _ code _ <&3; while read -r l <&3 && [ "$l" != $'"'\\r'"' ]; do :; done; [ "$code" = 200 ] || exit 8; cat <&3' >/get.sh
  fi
  try "it installs" 0 "is in the menu now"; starts
  try "again, over the same one" 0 "is in the menu now"; starts
  O=--remove try "it is removed" 0 "Swoomo is removed"
  left=$(files "$home/.local"); [ -z "$left" ] && ok "nothing is left" || no "nothing is left" "$left"
  exit $wrong
fi

if [ "$2" = homes ]; then
fresh "Jo \"x\" & \$HOME's ü 50%"; try "a home with odd letters" 0 "is in the menu now"; starts
O=--remove try "  and it is removed there" 0 "Swoomo is removed"; [ -z "$(files "$home/.local")" ] && ok "  and nothing is left" || no "  and nothing is left" "$(files "$home/.local")"
fresh; mv "$home" /var/real; ln -s /var/real "$home"; try "a home behind a link (Fedora Silverblue)" 0 "is in the menu now"; starts
F=$at/good/latest.json; s=$(as_new "$home/.local/bin/swoomo" update 2>&1) && ok "  and it updates" || no "  and it updates" "$s"; F=
O=--remove try "  and it is removed there" 0 "Swoomo is removed"; [ -z "$(files /var/real/.local)" ] && ok "  and nothing is left" || no "  and nothing is left" "$(files /var/real/.local)"
fresh; mkdir -p /srv/other; chown new /srv/other; ln -s /srv/other "$home/.local"; try "the folder .local lies on another disk" 0 "is in the menu now"; starts
home=/nowhere; try "a home that does not exist" 1 "/nowhere"
home=; try "no home at all" 1 "home folder"
fresh; chown root "$home"; chmod 755 "$home"; try "a home where one may not write" 1 "may not write"; nothing
fresh; mkdir -p "$home/.local/share"; chmod -R 755 "$home/.local"; try "folders that belong to root" 1 "chown"; nothing
fresh; mkdir -p "$home/.local/bin"; chown new "$home/.local"; try "only the folder for commands belongs to root" 1 "chown"; nothing
fresh; mkdir -p "$home/.local"; ln -s /gone "$home/.local/bin"; chown new "$home/.local"; try "a folder that is a broken link" 1 ".local/bin"; nothing
fresh; mkdir -p "$home/.local/bin"; echo mine >"$home/.local/bin/swoomo"; chown -R new "$home"; try "somebody else's program has the name" 0 "is another program"; [ "$(cat "$home/.local/bin/swoomo")" = mine ] && ok "  and it stays" || no "  and it stays" ""
home=/still/home; mkdir -p $home; chown new $home; try "a home where nothing may start" 1 "noexec"; nothing
home=/tiny/home; mkdir -p $home; chown new $home; try "a home without room" 1 "room"; nothing
home=/little/home; mkdir -p $home; chown new $home; try "a home with room for only one of both" 1 "room"; nothing
fresh; mkdir -p "$home/.local/lib/swoomo/unpacked"; : >"$home/.local/lib/swoomo/Swoomo.AppImage"; ln -s /gone "$home/.local/lib/swoomo/swoomo"; chown -R new "$home"; try "a broken one from before" 0 "is in the menu now"; starts

exit $wrong
fi

# The folder for the download.
fresh; try "nothing may start in /tmp" 0 "is in the menu now" TMPDIR=/still; starts
fresh; try "/tmp has no room" 0 "is in the menu now" TMPDIR=/tiny; starts
fresh; try "/tmp is not there" 0 "is in the menu now" TMPDIR=/nowhere; starts
fresh; try "variables of another AppImage" 0 "is in the menu now" APPDIR=/x APPIMAGE=/x/y.AppImage ARGV0=y; starts

# Programs.
without wget; fresh; try "only curl" 0 "is in the menu now"
without curl; instead wget "$wget"; fresh; try "only wget" 0 "is in the menu now"
without curl wget; fresh; try "neither curl nor wget" 1 "curl or wget"
without; instead curl 'for a; do case $a in -*o) echo "curl: (23) Failure writing output to destination" >&2; exit 23 ;; esac; done; exec /usr/bin/curl "$@"'; fresh; try "a curl from a snap, which writes no files in there" 0 "is in the menu now"
instead curl 'echo "curl: error while loading shared libraries" >&2; exit 127'; instead wget "$wget"; fresh; try "a broken curl beside a good wget" 0 "is in the menu now"
without sha256sum; instead shasum '[ "$*" = "-a 256" ] && exec /usr/bin/sha256sum'; fresh; try "without sha256sum" 0 "is in the menu now"
without sha256sum shasum openssl; fresh; try "without any program for checksums" 1 "sha256sum"
P=

# The connection.
fresh; F=http://127.0.0.1:9/latest.json; try "no network" 1 "online"; nothing
F=http://nowhere.invalid/latest.json; try "no name server" 1 "online"
F=$at/nothing/latest.json; try "nothing is published there" 1 "404"
F=$at/half/latest.json; try "half a download" 1 "stopped before the end"; nothing
F=$at/changed/latest.json; try "a changed byte" 1 "damaged"; nothing
F=$at/now/install.sh; try "a page of the hotel network instead" 1 "cannot be read"; F=
without; instead curl 'c=$(cat /count 2>/dev/null || echo 0); echo $((c + 1)) >/count; [ $((c % 2)) = 1 ] || { echo "curl: (56) Recv failure: Connection reset by peer" >&2; exit 56; }; exec /usr/bin/curl "$@"'; : >/count; chmod 666 /count; echo 0 >/count
fresh; try "a connection that breaks each first time" 0 "is in the menu now"; P=
fresh; (cd /; exec setsid env -i PATH=/usr/bin:/bin HOME="$home" SWOOMO_UPDATE_FROM="$at/slow/latest.json" "$chroot" --userspec=new:new / sh -s </install.sh >$say 2>&1) & sleep 2.5
[ -n "$(left_over)" ] && ok "in the middle of a download" || no "in the middle of a download" ""
kill -TERM -- -$! || true; wait $! || true
[ -z "$(left_over)" ] && ok "  stopped there, it cleans up" || no "  stopped there, it cleans up" "$(left_over)"; nothing

# Systems where it cannot run.
fresh; without; for f in "aarch64 for ARM" "i686 for old ones" "riscv64 for others"; do instead uname "[ \"\$1\" = -m ] && echo ${f%% *} || exec /usr/bin/uname \"\$@\""; try "a processor called ${f%% *}" 1 "x86_64"; done
instead uname '[ "$1" = -s ] && echo FreeBSD || exec /usr/bin/uname "$@"'; try "another system" 1 "Linux"; P=
if (cd / && env -i PATH=/usr/bin HOME=/root SWOOMO_UPDATE_FROM="$SWOOMO_UPDATE_FROM" sh -s </install.sh) >$say 2>&1; then no "as root" "it went on"; else grep -qF "without sudo" $say && ok "as root" || no "as root" ""; fi
O=--all try "an unknown option" 1 "--all"; O=
fresh; O=--remove try "removed where it never was" 0 "not installed"; O=
fresh; F=$at/dead/latest.json; try "one that does not start says why" 1 "a library is missing"; nothing
: >/etc/NIXOS; try "NixOS" 1 "appimage-run"; rm /etc/NIXOS; F=
umask 077; fresh; try "with an umask that lets nobody else read" 0 "is in the menu now"; starts; umask 022
exit $wrong

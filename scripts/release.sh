#!/usr/bin/env bash
# U9. Everything for a release that only the owner can do. GitHub has built the files
# of a tag, and they wait in a draft that only the owner sees.
#
#   scripts/release.sh key            makes the key, once. It asks for a password
#   scripts/release.sh key FILE       looks whether a copy of the key is right
#   scripts/release.sh 0.24.0         loads the draft, tests it, signs it, and asks
#                                     before it publishes
#
# The key lies in ~/.config/swoomo-release/key.pem, and nowhere else but on your copy.
# Without it, no Swoomo out there takes an update ever again. Needs the program gh.
set -euo pipefail
cd "$(dirname "$0")/.."
repo=abxDEV111/swoomo
key=${RELEASE_KEY:-$HOME/.config/swoomo-release/key.pem}
source=crates/cli/src/update.rs
stop() { echo "$1" >&2; exit 1; }
# The half that Swoomo knows, as it stands in this text.
known() { sed -n 's/^const OWNERS_KEY: &str = "\(.*\)";/\1/p'; }

make_key() {
  [ ! -e "$key" ] || stop "There is a key already: $key. A new one would shut out every Swoomo that knows the old one."
  mkdir -p "$(dirname "$key")"; chmod 700 "$(dirname "$key")"
  echo "Choose a long password, for example five words. Nobody can bring it back, so write it down. The letters do not show while you type."
  # The open key goes only from one program to the other, and never onto the disk.
  # The many turns make it slow to guess the password.
  (umask 077 && openssl genpkey -algorithm ed25519 | openssl pkcs8 -topk8 -v2 aes-256-cbc -v2prf hmacWithSHA256 -iter 2000000 -out "$key.new") || { rm -f "$key.new"; stop "No key was made."; }
  echo "Once more, to see that it opens:"
  half=$(scripts/latest.py --public "$key.new") && [ ${#half} = 64 ] || { rm -f "$key.new"; stop "It does not open, so no key was made. Please try again."; }
  mv "$key.new" "$key"
  echo
  echo "The key is in $key"
  echo "Copy this file to a USB stick now, and then look at the copy: scripts/release.sh key /media/.../key.pem"
  echo "This half is for everybody, and belongs into $source:"
  echo "$half"
}

look_at_key() {
  half=$(scripts/latest.py --public "$1") || stop "This key does not open."
  [ "$half" = "$(known <"$source")" ] || stop "It opens, but it is not the key that Swoomo knows."
  echo "This is the right key, and the password is right."
}

release() {
  version=$1 tag=v$1
  [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || stop "This is no version: $version"
  command -v gh >/dev/null || stop "This needs the program gh. After installing it: gh auth login"
  gh auth status >/dev/null 2>&1 || stop "gh does not know you yet: gh auth login"
  [ -e "$key" ] || stop "There is no key: $key"

  echo "== What GitHub has"
  ours=$(git rev-parse "$tag^{commit}" 2>/dev/null) || stop "There is no tag $tag here."
  [ "$(gh api "repos/$repo/commits/$tag" --jq .sha)" = "$ours" ] || stop "$tag is something else at GitHub than here."
  [ "$(gh release view "$tag" --repo $repo --json isDraft --jq .isDraft)" = true ] || stop "$tag is no draft. Is it published already?"
  [ "$(gh run list --repo $repo --workflow check.yml --commit "$ours" --limit 1 --json conclusion --jq '.[0].conclusion')" = success ] || stop "The checks at GitHub have not passed for $tag."
  half=$(git show "$ours:$source" | known)
  [ ${#half} = 64 ] || stop "The Swoomo of $tag knows no key."
  dir=$PWD/target/release-files/$version; rm -rf "$dir"; mkdir -p "$dir"
  gh release download "$tag" --repo $repo --dir "$dir"
  rm -f "$dir/latest.json"
  app=$dir/Swoomo-x86_64.AppImage sources=$dir/swoomo-$version-source.tar.xz
  [ "$(LC_ALL=C ls "$dir" | xargs)" = "Swoomo-x86_64.AppImage install.sh swoomo-$version-source.tar.xz" ] || stop "These are not the three files that belong there: $(ls "$dir")"
  chmod +x "$app"

  echo "== Whether they belong to $tag"
  [ "$("$app" --version)" = "swoomo $version" ] || stop "The AppImage has another number."
  git show "$ours:packaging/install.sh" | cmp - "$dir/install.sh" || stop "install.sh is not that of $tag."
  # The source has to be ours, and the archives beside it those that we know.
  work=$(mktemp -d); trap 'rm -rf "$work"; [ -z "${server:-}" ] || kill $server' EXIT
  mkdir "$work/ours"; git archive "$ours" | tar x -C "$work/ours"
  tar xf "$sources" -C "$work"
  mv "$work/swoomo-$version/third-party" "$work/"
  diff -r "$work/ours" "$work/swoomo-$version" || stop "The source is not that of $tag."
  (cd "$work/third-party" && for f in *; do
    sum=$(git -C "$OLDPWD" show "$ours:scripts/build-ffmpeg.sh" | awk -v f="$f" '$1 == "get" && $2 == f { print $3 }')
    echo "$sum  $f" | sha256sum -c --quiet || exit 1
  done) || stop "An archive of another project is not the one that we know."
  git show "$ours:packaging/news.json" >"$work/news.json"
  scripts/latest.py --news "$work/news.json" "$version"

  # Another try with the same files does not need the long tests again.
  passed=$PWD/target/release-files/$version.passed these="$ours $(sha256sum <"$app")"
  if [ "$(cat "$passed" 2>/dev/null)" = "$these" ]; then
    echo "== These files have passed the tests already"
  else
    echo "== Tests, about five minutes, on invisible desktops"
    # The AppImage. There is no .deb in a release.
    PACKAGES=$dir scripts/old-systems.sh centos:7 ubuntu:16.04
    PACKAGES=$dir scripts/test-update.sh
    echo "$these" >"$passed"
  fi

  echo "== Your signature. openssl asks for the password of the key. The letters do not show"
  page=https://github.com/$repo/releases
  until scripts/latest.py "$app" "$version" "$page/download/$tag/Swoomo-x86_64.AppImage" "$page/tag/$tag" "$work/news.json" "$key" >"$work/latest.json"; do
    [ -t 0 ] || stop "It is not signed, so nothing is published."
    echo "Please try again. Ctrl+C stops, and then nothing is published."
  done
  # What was built has to believe it, with nothing but the key inside it.
  python3 -u -m http.server --bind 127.0.0.1 --directory "$work" 0 >"$work/server" 2>/dev/null & server=$!
  for _ in $(seq 50); do port=$(sed -n 's/.* port \([0-9]*\).*/\1/p' "$work/server"); [ -n "$port" ] && break; sleep 0.1; done
  said=$(env -u SWOOMO_UPDATE_KEY -u XDG_CONFIG_HOME HOME="$work" SWOOMO_UPDATE_FROM="http://127.0.0.1:$port/latest.json" "$app" update --look) || stop "Swoomo $version does not believe this signature. Is it the right key?"
  [ "$said" = "Swoomo $version is the newest version." ] || stop "Swoomo says: $said"
  cp "$work/latest.json" "$dir/"
  gh release upload "$tag" --repo $repo --clobber "$dir/latest.json"

  echo
  echo "== Everything is ready, and still nobody sees it: https://github.com/$repo/releases"
  answer=
  until [ "$answer" = "publish $version" ]; do
    [ -z "$answer" ] || echo "That was \"$answer\". Ctrl+C stops, and then nothing is published."
    read -rp "Type \"publish $version\" to give it to everybody: " answer || stop "Not published. The draft stays, and you can start this again."
  done
  gh release edit "$tag" --repo $repo --draft=false --latest
  # As every Swoomo out there asks from now on. Only the test names another place.
  from=${RELEASE_FROM:-$page/latest/download/latest.json}
  for _ in $(seq 20); do
    said=$(env -u SWOOMO_UPDATE_KEY -u XDG_CONFIG_HOME HOME="$work" SWOOMO_UPDATE_FROM="$from" "$app" update --look) && [ "$said" = "Swoomo $version is the newest version." ] && { echo "Swoomo $version is published."; return; }
    sleep 3
  done
  stop "It is published, but Swoomo does not find it yet: $said"
}

case "${1:-}" in
  key) if [ -n "${2:-}" ]; then look_at_key "$2"; else make_key; fi ;;
  [0-9]*) release "$1" ;;
  *) sed -n '2,/^set/s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac

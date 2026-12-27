#!/usr/bin/env bash
# U9. Tries scripts/release.sh with a made-up GitHub, in a copy of this repository and
# with a key of its own. Nothing is published, and nobody is asked. The long tests in
# there are left out: they run by themselves. Run scripts/package.sh first. Takes about
# a minute.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d); trap 'rm -rf "$work"; kill $(jobs -p) 2>/dev/null || true' EXIT
version=$(scripts/version.py now) tag=v$(scripts/version.py now)
export HOME=$work/home RELEASE_KEY=$work/key.pem; mkdir -p "$HOME"
known=$(sed -n 's/^const OWNERS_KEY: &str = "\(.*\)";/\1/p' crates/cli/src/update.rs)
[ ${#known} = 64 ] || { echo "Swoomo knows no key yet"; exit 1; }
for k in key other; do openssl genpkey -algorithm ed25519 -out "$work/$k.pem" 2>/dev/null; done
half=$(scripts/latest.py --public "$work/key.pem")

# The repository as it is now, and it knows the made-up key.
mkdir "$work/repo"; git ls-files -zco --exclude-standard | while IFS= read -r -d '' f; do [ ! -e "$f" ] || printf '%s\0' "$f"; done | tar c --null -T - | tar x -C "$work/repo"
root=$PWD; cd "$work/repo"
sed -i "s/$known/$half/" crates/cli/src/update.rs
sed -i "s/\"version\": \".*\"/\"version\": \"$version\"/" packaging/news.json
for long in old-systems test-update; do printf '#!/bin/sh\necho "%s with $(ls "$PACKAGES" | tr "\\n" " ")"\n' $long >scripts/$long.sh; done
git init -q; git config user.name Test; git config user.email test@example.org; git config commit.gpgsign false
git add -A; git commit -qm test; git tag "$tag"

# What GitHub has built. The same program, which knows the made-up key.
draft=$work/draft; mkdir "$draft"
(cd "$work" && "$root"/target/package/Swoomo-"$version"-x86_64.AppImage --appimage-extract >/dev/null
python3 - "$known" "$half" squashfs-root/usr/lib/swoomo/swoomo <<'P'
import pathlib, sys
f = pathlib.Path(sys.argv[3]); data = f.read_bytes()
assert data.count(sys.argv[1].encode()) == 1, "the program does not have the key once"
f.write_bytes(data.replace(sys.argv[1].encode(), sys.argv[2].encode()))
P
mksquashfs squashfs-root app -root-owned -noappend -comp zstd -Xcompression-level 3 -quiet -no-progress >/dev/null
cat "$root/.deps/src/appimage-runtime" app >"$draft/Swoomo-x86_64.AppImage"; rm -r squashfs-root app)
cp packaging/install.sh "$draft/"
tree=$work/swoomo-$version
archive() { tar c -C "$work" "swoomo-$version" | xz -T4 -0 >"$draft/swoomo-$version-source.tar.xz"; }
sources() { # of the last commit
  rm -rf "$tree"; mkdir "$tree"; git archive HEAD | tar x -C "$tree"; mkdir "$tree/third-party"
  cp "$root"/.deps/src/{ffmpeg.tar.xz,x264.tar.gz,dav1d.tar.xz,openh264.tar.gz,nvcodec.tar.gz} "$tree/third-party/"
  archive
}
sources
# To pack it again takes much longer.
cp "$draft/swoomo-$version-source.tar.xz" "$work/good"
good() { cp "$work/good" "$draft/swoomo-$version-source.tar.xz"; }

# GitHub.
mkdir "$work/bin"; cat >"$work/bin/gh" <<'G'
#!/usr/bin/env bash
case "$1 $2" in
  "auth status") exit "${NOT_KNOWN:-0}" ;;
  "api "*) git rev-parse HEAD ;;
  "run list") echo "${CHECKS:-success}" ;;
  "release view") echo "${IS_DRAFT:-true}" ;;
  "release download") while [ "$1" != --dir ]; do shift; done; cp "$DRAFT"/* "$2/" ;;
  "release upload") cp "${@: -1}" "$DRAFT/" ;;
  "release edit") case "$*" in *"--draft=false --latest") touch "$DRAFT/../published" ;; *) exit 1 ;; esac ;;
  *) echo "gh: what is $*?" >&2; exit 1 ;;
esac
G
chmod +x "$work/bin/gh"; export PATH="$work/bin:$PATH" DRAFT=$draft
python3 -u -m http.server --bind 127.0.0.1 --directory "$draft" 0 >"$work/server" 2>/dev/null &
for _ in $(seq 50); do port=$(sed -n 's/.* port \([0-9]*\).*/\1/p' "$work/server"); [ -z "$port" ] || break; sleep 0.1; done
export RELEASE_FROM=http://127.0.0.1:$port/latest.json

n=0
# What it is, whether it is published in the end, what it says, and what is typed.
check() {
  local name=$1 public=$2 text=$3 typed=$4 got=no end=0
  rm -f "$work/published"
  echo "$typed" | scripts/release.sh "$version" >"$work/said" 2>&1 || end=1
  [ ! -e "$work/published" ] || got=yes
  if [ $got = "$public" ] && grep -qF -- "$text" "$work/said" && { [ $got = no ] || [ $end = 0 ]; }; then echo "ok      $name"; n=$((n + 1)); else echo "not ok  $name: published $got, wanted \"$text\""; cat "$work/said"; exit 1; fi
}
yes="publish $version"
check "without a yes, nothing is published" no "Not published. The draft stays" "yes"
[ "$(grep -c ' with ' "$work/said")" = 2 ] || { echo "not ok  both long tests run"; exit 1; }
check "the same files are not tested twice" no "have passed the tests already" "yes"
[ "$(grep -c ' with ' "$work/said")" = 0 ] || { echo "not ok  the long tests do not run again"; exit 1; }
CHECKS=failure check "the checks at GitHub must have passed" no "The checks at GitHub have not passed" "$yes"
IS_DRAFT=false check "what is published stays" no "is no draft" "$yes"
NOT_KNOWN=1 check "gh must know the owner" no "gh auth login" "$yes"
RELEASE_KEY=$work/other.pem check "a wrong key" no "does not believe this signature" "$yes"
RELEASE_KEY=$work/none.pem check "no key" no "There is no key" "$yes"
echo "# more" >>"$draft/install.sh"; check "a changed install.sh" no "install.sh is not that of $tag" "$yes"; cp packaging/install.sh "$draft/"
touch "$draft/more"; check "a file too many" no "not the three files" "$yes"; rm "$draft/more"
echo more >>"$tree/README.more"; archive; check "a changed source" no "The source is not that of $tag" "$yes"; rm "$tree/README.more"
echo more >>"$tree/third-party/x264.tar.gz"; archive; check "a changed archive of others" no "not the one that we know" "$yes"
sed -i 's/"version": "/&9/' packaging/news.json; git commit -qam news; git tag -f "$tag" >/dev/null
sources
check "news of another version" no "has the news of" "$yes"
git reset -q --hard HEAD~1; git tag -f "$tag" >/dev/null
good
echo 0 >"target/release-files/$version.passed"; check "other files are tested again" no " with " "yes"

# With a password, in a terminal: both questions come again until the answer is right.
openssl pkcs8 -topk8 -v2 aes-256-cbc -iter 1000 -in "$work/key.pem" -out "$work/locked.pem" -passout pass:right
rm -f "$work/published"
RELEASE_KEY=$work/locked.pem python3 - "$version" >"$work/said" 2>&1 <<'P' || { echo "not ok  it asks again"; cat "$work/said"; exit 1; }
import os, pty, re, select, sys, time
version = sys.argv[1]
pid, tty = pty.fork()
if not pid:
    os.execvp("scripts/release.sh", ["scripts/release.sh", version])
password, last = r"(?i)enter pass[^\n]*:", "to everybody: "
steps = [(password, "wrong"), (password, "wrong again"), (password, "right"), (last, "yes"), (last, "publish 9.9.9"), (last, f"publish {version}")]
seen, end = "", time.time() + 60
while time.time() < end:
    try:
        got = os.read(tty, 4096).decode(errors="replace") if select.select([tty], [], [], 1)[0] else ""
    except OSError:
        break
    print(got, end="")
    seen += got
    if steps and re.search(steps[0][0], seen):
        time.sleep(0.2)
        os.write(tty, (steps.pop(0)[1] + "\n").encode())
        seen = ""
sys.exit(bool(steps) or os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]))
P
[ -e "$work/published" ] && grep -q "is published" "$work/said" && [ "$(grep -c "Please try again" "$work/said")" = 2 ] || { echo "not ok  it asks again until the answers are right"; cat "$work/said"; exit 1; }
echo "ok      it asks again until the password and the last answer are right"; n=$((n + 1))
check "with a yes, it is published" yes "Swoomo $version is published." "$yes"
grep -q "releases/download/$tag/Swoomo-x86_64.AppImage" "$draft/latest.json" || { echo "not ok  latest.json says where the file lies"; exit 1; }
echo "PASS  $n checks"

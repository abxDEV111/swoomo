#!/usr/bin/env bash
# Runs the X11 and playback tests on invisible desktops, at the same time. They
# move the pointer there, not yours, and the sound servers are silent. Each
# sound test has its own desktop: in one they would hear each other.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test --no-run -q -p swoomo-capture --test x11
cargo test --no-run -q -p swoomo-audio --test play
cargo test --no-run -q -p swoomo-recorder --test keys
run() { scripts/x11-box.sh cargo test -q -p "$1" --test "$2" -- --ignored --nocapture "${@:3}"; }
run swoomo-capture x11 & tests=$!
run swoomo-audio play the_clock & tests="$tests $!"
run swoomo-audio play meters & tests="$tests $!"
run swoomo-audio play muted & tests="$tests $!"
run swoomo-recorder keys & tests="$tests $!"
failed=0
for t in $tests; do wait "$t" || failed=1; done
exit $failed

#!/usr/bin/env bash
# Every automatic check: tests, lints and licences. Needs no screen, no sound
# device and no permission, because the tests use a made-up screen.
#
# Usage: scripts/check.sh          (add `x11` to also test on an invisible X11 screen)
set -uo pipefail
cd "$(dirname "$0")/.."
logs=target/check
mkdir -p "$logs"
failed=0

report() { # name, exit code
  if [ "$2" = 0 ]; then echo "PASS  $1"; else echo "FAIL  $1  (see $logs/$1.log)"; failed=1; fi
}

if [ ! -x .deps/sw/bin/ffmpeg ]; then
  echo "FFmpeg is not built yet. Run scripts/build-ffmpeg.sh first."
  exit 1
fi

# The lints get their own folder: sharing one would make them wait for the tests.
CARGO_TARGET_DIR=target/lint cargo clippy --workspace --all-targets -- -D warnings >"$logs/lints.log" 2>&1 &
lints=$!
cargo deny check licenses >"$logs/licences.log" 2>&1 &
licences=$!
cargo test --workspace --no-run >"$logs/build.log" 2>&1
built=$?
wait $licences; report licences $?
wait $lints; report lints $?
report build $built
# These need a quiet computer, so they do not run at GitHub, where others work on the
# same one. The owner's computer runs them before every release.
quiet=(switches_to_jpeg_when_h264_is_too_slow)
skip=()
if [ -n "${GITHUB_ACTIONS:-}" ]; then for t in "${quiet[@]}"; do skip+=(--skip "$t"); echo "      left out at GitHub: $t"; done; fi
# Tests measure time, so they run alone, after the compilers.
if [ $built = 0 ]; then
  cargo test --workspace --no-fail-fast -- "${skip[@]}" >"$logs/tests.log" 2>&1
  report tests $?
  grep -h '^test result' "$logs/tests.log" | awk '{p += $4; f += $6; i += $8} END {print "      " p " passed, " f " failed, " i " skipped"}'
  if [ "${1:-}" = x11 ]; then
    scripts/test-x11.sh >"$logs/x11.log" 2>&1
    report x11 $?
  fi
fi
exit $failed

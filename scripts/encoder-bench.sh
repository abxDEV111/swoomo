#!/usr/bin/env bash
# Measures the recording encoders at 1080p on three kinds of content, made by
# bench-clips.sh. Runs go one after another, because they would slow each other
# down.
#
# Usage: scripts/encoder-bench.sh [seconds per case]
set -euo pipefail
cd "$(dirname "$0")/.."
secs=${1:-6}
cargo build --release -q -p swoomo-media --example encoder-bench
tmp=$(mktemp -d /dev/shm/swoomo-bench.XXXX) # in memory, so the disk plays no part
trap 'rm -rf "$tmp"' EXIT
scripts/bench-clips.sh "$tmp"
power() { grep -qs 1 /sys/class/power_supply/A*/online && echo mains || echo battery; }
for clip in typing scroll video; do
  for case in "h264 1" "h264 4" "jpeg 4"; do
    before=$(power)
    # shellcheck disable=SC2086
    line=$(target/release/examples/encoder-bench "$tmp/$clip" "$secs" $case)
    after=$(power)
    [ "$before" = "$after" ] || line="$line  POWER CHANGED, ignore"
    printf '%-7s %-8s %s\n' "$after" "$clip" "$line"
  done
done

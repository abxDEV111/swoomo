#!/usr/bin/env bash
# Records flashes and beeps on the invisible screen, exports the MP4 and
# measures how far they are apart. With CAMERA=1, a made-up camera flashes at
# the same moments and is all that shows in the MP4.
#
# Usage: [CAMERA=1] scripts/sync-test.sh [seconds]     (default 60)
set -euo pipefail
cd "$(dirname "$0")/.."
seconds=${1:-60}
if [ -z "${IN_BOX:-}" ]; then
  cargo build --release -q -p swoomo-cli -p sync-check -p recording-check
  IN_BOX=1 exec scripts/x11-box.sh "$0" "$seconds"
fi
dir=$(mktemp -d target/sync.XXXX)
trap 'rm -rf "$dir"' EXIT
camera=()
if [ -n "${CAMERA:-}" ]; then
  export SYNC_FLASH=$PWD/$dir/flash
  export SWOOMO_FAKE_CAMERA=flash:$SYNC_FLASH
  camera=(--camera)
fi
target/release/sync-check play $((seconds + 12)) & player=$!
sleep 5
target/release/swoomo record --system "${camera[@]}" --seconds "$seconds" --delay 1 --folder "$dir" --name sync
wait $player
target/release/recording-check "$dir/sync.swoomo" | grep -E "System|Camera"
if [ -n "${CAMERA:-}" ]; then
  echo '{"schema_version": 3, "frame": null, "auto_zoom": false, "camera": {"views": [{"start": 0, "view": "full"}]}}' >"$dir/sync.swoomo/project.json"
fi
time target/release/swoomo export "$dir/sync.swoomo" "$dir/sync.mp4"
target/release/sync-check compare "$dir/sync.mp4"

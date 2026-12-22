#!/usr/bin/env bash
# Plays a recording of flashes and beeps in the editor on the invisible screen,
# records that, and measures how far sound and picture are apart. There is no
# graphics card in there, so on a real screen the picture comes sooner.
#
# Usage: scripts/editor-sync.sh
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${IN_BOX:-}" ]; then
  cargo build --release -q -p swoomo-cli -p swoomo-desktop -p sync-check
  IN_BOX=1 exec scripts/x11-box.sh "$0"
fi
dir=$(mktemp -d target/sync.XXXX)
trap 'rm -rf "$dir"' EXIT
target/release/sync-check play 24 & player=$!
sleep 4
target/release/swoomo record --system --seconds 16 --delay 1 --folder "$dir" --name first
wait $player
echo '{"schema_version": 1, "auto_zoom": false, "frame": null}' >"$dir/first.swoomo/project.json"
SWOOMO_STATS=1 target/release/swoomo-app --edit "$dir/first.swoomo" & editor=$!
sleep 3
target/release/swoomo record --system --seconds 14 --delay 1 --folder "$dir" --name second & recorder=$!
sleep 2
docker exec "$BOX" xdotool key space
wait $recorder
kill $editor
for n in first second; do
  target/release/swoomo export "$dir/$n.swoomo" "$dir/$n.mp4" --plain >/dev/null
  echo "$n:"; target/release/sync-check compare "$dir/$n.mp4" || true
done

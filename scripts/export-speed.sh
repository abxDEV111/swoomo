#!/usr/bin/env bash
# Measures a whole export at 1080p60 with zooms, on three kinds of content made
# by bench-clips.sh. Every recorded picture differs from the last one, which is
# the hardest case. Runs go one after another, because they would slow each
# other down.
#
# Usage: scripts/export-speed.sh [seconds of video] [clips] [ways]
# NOTES=20 in front adds that many texts and shapes, and GLASS=0.3 a magnifying
# glass as large as that part of the height.
#   ways: gpu:x264 gpu:openh264 cpu:x264, or gpu:vaapi for the card's own encoder
set -euo pipefail
cd "$(dirname "$0")/.."
secs=${1:-15} clips=${2:-typing scroll video} ways=${3:-gpu:x264 cpu:x264}
cargo build --release -q -p swoomo-media --example encoder-bench
cargo build --release -q -p swoomo-render --example export-speed
bin=target/release/examples
tmp=$(mktemp -d /dev/shm/swoomo-bench.XXXX) # in memory, so the disk plays no part
trap 'rm -rf "$tmp"' EXIT
scripts/bench-clips.sh "$tmp"
power() { grep -qs 1 /sys/class/power_supply/A*/online && echo mains || echo battery; }
for clip in $clips; do
  $bin/encoder-bench "$tmp/$clip" 4 h264 4 "$tmp/$clip.mkv" >/dev/null
  rm "$tmp/$clip"
  for way in $ways; do
    rm -f "$tmp/out.mkv"
    draw=${way%:*} encode=${way#*:} before=$(power)
    if [ "$encode" = vaapi ]; then
      line=$({ $bin/export-speed "$tmp/$clip.mkv" "$secs" "$draw" pipe | .deps/va/bin/ffmpeg -v error -y -vaapi_device /dev/dri/renderD128 \
        -f rawvideo -pix_fmt nv12 -s 1920x1080 -r 60 -i - -vf hwupload -c:v h264_vaapi -qp 21 -f null -; } 2>&1)
    else
      line=$($bin/export-speed "$tmp/$clip.mkv" "$secs" "$draw" "$encode" "$tmp/out.mkv" 2>&1)
    fi
    after=$(power)
    [ "$before" = "$after" ] || line="$line  POWER CHANGED, ignore"
    printf '%-7s %-7s %-13s %s\n' "$after" "$clip" "$way" "$line"
  done
done

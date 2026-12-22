#!/usr/bin/env bash
# Measures the recording encoders at 1080p on three kinds of content:
#   typing  a code window with one moving block
#   scroll  scrolling code beside a small video
#   video   full-screen video, compressed first as a video site would do
# Needs ffmpeg on this PC, only to make the clips. Runs go one after another,
# because they would slow each other down.
#
# Usage: scripts/encoder-bench.sh [seconds per case]
set -euo pipefail
cd "$(dirname "$0")/.."
secs=${1:-6}
cargo build --release -q -p swoomo-media --example encoder-bench
tmp=$(mktemp -d /dev/shm/swoomo-bench.XXXX) # in memory, so the disk plays no part
trap 'rm -rf "$tmp"' EXIT
font=$(fc-match -f '%{file}' monospace)
f() { ffmpeg -hide_banner -loglevel error -nostdin "$@"; }
text="drawtext=fontfile=$font:textfile=plan.md:expansion=none:fontsize=17:fontcolor=0xd0d4dc:x=24"
raw=(-frames:v 60 -pix_fmt bgr0 -f rawvideo)
f -f lavfi -i "color=0x1e1e24:s=1920x1080:r=60" -f lavfi -i "color=white:s=11x20:r=60" \
  -filter_complex "[0]$text:y=-300[a];[a][1]overlay=x=100+n*12:y=500" "${raw[@]}" "$tmp/typing" & a=$!
f -f lavfi -i "color=0x1e1e24:s=1920x1080:r=60" -f lavfi -i "testsrc2=s=640x360:r=60" \
  -filter_complex "[0]$text:y=-n*7[a];[a][1]overlay=1240:600" "${raw[@]}" "$tmp/scroll" & b=$!
f -f lavfi -i "mandelbrot=s=1920x1080:r=60:start_scale=0.02:end_scale=0.0002:end_pts=120" -vf "noise=alls=4:allf=t" \
  -frames:v 120 -c:v libx264 -preset fast -b:v 10M -maxrate 12M -bufsize 12M -pix_fmt yuv420p "$tmp/web.mp4"
f -ss 1 -i "$tmp/web.mp4" "${raw[@]}" "$tmp/video"
wait $a; wait $b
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

#!/usr/bin/env bash
# Runs the whole capture check in about 70 s, on Wayland or X11.
# WARNING: covers the screen, then moves and clicks the real pointer.
# Esc closes the target, which also stops the virtual clicks.
#
# With "manual" nothing moves by itself: click or tap about 20 times yourself.
#
# Usage: spikes/capture-check.sh <run name> [shm|dmabuf] [manual]
set -u
cd "$(dirname "$0")/.."
export SPIKE_RUN=${1:?run name}
buffers=${2:-shm} mode=${3:-auto} bin=target/release dir=target/spikes/$SPIKE_RUN
mkdir -p "$dir"
rm -f "$dir"/*.csv "$dir"/*.png "$dir"/*.log
pids=()
trap 'kill "${pids[@]}" 2>/dev/null' EXIT

capture_log=$dir/capture.log
if [ "$XDG_SESSION_TYPE" = wayland ]; then
  $bin/portal-capture 60 "$buffers" >"$capture_log" 2>&1 & cap=$!
  pids+=($cap)
  echo "If GNOME asks what to share, choose the whole monitor."
  until grep -q '^source:' "$capture_log"; do
    kill -0 $cap 2>/dev/null || { cat "$capture_log"; exit 1; }
    sleep 0.2
  done
  $bin/input-reader 60 >"$dir/reader.log" 2>&1 & reader=$!
  pids+=($reader)
else
  $bin/x11-capture 60 >"$capture_log" 2>&1 & cap=$!
  pids+=($cap)
  reader=
fi

$bin/test-target 64 >"$dir/target.log" 2>&1 & target=$!
pids+=($target)
sleep 3
[ "$mode" = manual ] || ( $bin/virtual-input mouse 20 & v=$!
  while kill -0 $v 2>/dev/null; do kill -0 $target 2>/dev/null || kill $v; sleep 0.05; done
  kill -0 $target 2>/dev/null || exit 1
  $bin/virtual-input touchpad 20 & v=$!
  while kill -0 $v 2>/dev/null; do kill -0 $target 2>/dev/null || kill $v; sleep 0.05; done
) >"$dir/virtual.log" 2>&1 & virt=$!
wait $virt $cap $reader $target
pids=()
cat "$dir"/*.log
python3 spikes/compare.py "$dir"

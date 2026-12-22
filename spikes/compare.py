#!/usr/bin/env python3
"""Checks one capture run. Usage: compare.py target/spikes/<run>"""
import bisect, csv, statistics as st, sys
from pathlib import Path

run = Path(sys.argv[1])
rows = lambda n: list(csv.DictReader(open(run / n))) if (run / n).exists() else []
ms = lambda ns: ns / 1e6

target = {int(r["frame"]): int(r["present_ns"]) for r in rows("target_frames.csv")}
clicks = rows("target_clicks.csv")
frames = [(int(r["time_ns"]), int(r["target_frame"]), int(r["target_clicks"]))
          for r in rows("frames.csv") if r["target_frame"]]
reader, cursor = rows("clicks.csv"), rows("cursor.csv")
every = [int(r["time_ns"]) for r in rows("frames.csv")]
ok = True

def check(name, passed, detail):
    global ok
    ok &= passed
    print(f"{'PASS' if passed else 'FAIL'}  {name}: {detail}")

if not frames:
    sys.exit("FAIL  no captured frame has a readable marker")

# Score only clicks made while both the recording and the target were running.
def scored(click):
    t = int(click["received_ns"])
    return frames[0][0] <= t <= frames[-1][0] and not stall[0] <= t <= stall[1]

# Saving the test still from picture 120 blocks portal-capture, badly so with
# DMA-BUF. Leave out clicks in that one gap, and say how many.
stall = (every[120], every[121]) if len(every) > 121 and every[121] - every[120] > 1e8 else (0, 0)
if stall[1]:
    lost = sum(stall[0] <= int(c["received_ns"]) <= stall[1] for c in clicks)
    print(f"      still image saved at {ms(stall[0] - every[0]) / 1000:.2f} s blocked capture for {ms(stall[1] - stall[0]):.0f} ms; {lost} clicks left out")
total = len(reader), len(clicks)
reader, clicks = [r for r in reader if scored(r)], [c for c in clicks if scored(c)]
print(f"      scoring {len(reader)} of {total[0]} reader clicks and {len(clicks)} of {total[1]} target clicks")

seen = {f for _, f, _ in frames}
lo, hi = frames[0][1], frames[-1][1]
missed = (hi - lo + 1) - len(seen)
secs = (frames[-1][0] - frames[0][0]) / 1e9
span = [target[f] for f in range(lo, hi + 1) if f in target]
fps = (len(span) - 1) / ((span[-1] - span[0]) / 1e9)
if fps < 65:
    check("frames", missed / (hi - lo + 1) < 0.01 and fps >= 59,
          f"{missed} of {hi - lo + 1} missed ({100 * missed / (hi - lo + 1):.2f}%) in {secs:.1f} s; target drew {fps:.1f} fps")
else:
    # The target outran the capture, so count 60 fps slots without a new picture.
    slots = round(secs * 60)
    empty = sum(max(0, round((b[0] - a[0]) * 60 / 1e9) - 1) + (a[1] == b[1]) for a, b in zip(frames, frames[1:]))
    check("frames", empty / slots < 0.01, f"{empty} of {slots} slots at 60 fps had no new picture ({100 * empty / slots:.2f}%); target drew {fps:.1f} fps")
delay = [ms(t - target[f]) for t, f, _ in frames if f in target]
print(f"      present to capture: median {st.median(delay):.1f} ms, max {max(delay):.1f} ms")

if clicks:
    times = [int(r["time_ns"]) for r in cursor]
    errs = []
    for c in clicks:
        i = bisect.bisect_right(times, int(c["received_ns"])) - 1
        if i >= 0:
            errs.append(max(abs(int(cursor[i]["x"]) - float(c["x"])), abs(int(cursor[i]["y"]) - float(c["y"]))))
    check("cursor accuracy", len(errs) == len(clicks) and max(errs) <= 2,
          f"max error {max(errs, default=-1):.2f} px over {len(errs)} of {len(clicks)} clicks")

    # A press that overlaps one from another device reaches apps as one click.
    at = lambda r: int(r["received_ns"])
    merged = [r for i, r in enumerate(reader) if i and r["device"] != reader[i - 1]["device"]
              and at(r) - at(reader[i - 1]) < 100e6
              and not any(abs(at(c) - at(r)) < 30e6 and abs(at(c) - at(r)) < abs(at(c) - at(reader[i - 1])) for c in clicks)]
    reader = [r for r in reader if r not in merged]
    paired = len(reader) == len(clicks) and all(abs(at(a) - at(b)) < 30e6 for a, b in zip(reader, clicks))
    check("click count", paired, f"reader {len(reader)}, target {len(clicks)}; {len(merged)} overlapping press left out")
    if paired:
        rest, raw = [], []
        # Use arrival time. libinput stamps a tap when the finger touches, but
        # apps get the click only when it lifts.
        early = [ms(int(r["received_ns"]) - int(r["time_ns"])) for r in reader]
        print(f"      event stamp to arrival: median {st.median(early):.1f} ms, max {max(early):.1f} ms")
        for r, c in zip(reader, clicks):
            n, at = int(c["click"]), int(r["received_ns"])
            hit = next(((t, f) for t, f, k in frames if k >= n), None)
            if hit and hit[1] in target:
                shown = target[hit[1]] - int(c["received_ns"])  # the target's own drawing delay
                raw.append(ms(hit[0] - at))
                rest.append(ms(hit[0] - at - shown))
        print(f"      click to visible in capture: median {st.median(raw):.1f} ms, max {max(raw):.1f} ms")
        # Display delay comes from every frame, not from the clicks being checked.
        lag = st.median(delay)
        left = [r - lag for r in rest]
        print(f"      click to capture without the target's drawing delay: {min(rest):.1f} to {max(rest):.1f} ms")
        check("click and video clocks", len(left) == len(clicks) and max(map(abs, left)) <= 16.7,
              f"median {st.median(left):.1f} ms, range {min(left):.1f} to {max(left):.1f} ms, after also removing the {lag:.1f} ms display delay")
        by = {}
        for r in reader:
            by[r["device"]] = by.get(r["device"], 0) + 1
        print(f"      devices: {by}")
sys.exit(0 if ok else 1)

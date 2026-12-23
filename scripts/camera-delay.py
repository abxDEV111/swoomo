#!/usr/bin/env python3
"""How long after the screen a camera sees flashes. Prints numbers only.

  camera-delay.py SCREEN.mp4 CAMERA.mp4    two videos of the same moments, 60 fps
  camera-delay.py --test                   the same with made-up weak flashes

A flash lights a room only a little. So each spot of the picture counts by how
much it reacts to the flashes. Which spots those are comes from one half of the
flashes and the delay from the other half, or noise would look like an answer.
"""
import random, subprocess, sys

W, H, BEFORE, AFTER = 32, 18, 24, 30


def read(path):
    raw = subprocess.run([".deps/sw/bin/ffmpeg", "-nostdin", "-loglevel", "error", "-i", path, "-map", "0:v", "-vf",
                          f"scale={W}:{H}:flags=area,format=gray16le", "-f", "rawvideo", "pipe:1"], stdout=subprocess.PIPE, check=True).stdout
    all = memoryview(raw).cast("H")
    size = W * H
    return [[v / 257 for v in all[i:i + size]] for i in range(0, len(all) - size + 1, size)]


def middle(v):
    v = sorted(v)
    return (v[len(v) // 2] + v[(len(v) - 1) // 2]) / 2


def rise(v):
    """Where the light has risen half of its way, in pictures."""
    calm, top = middle(v[:BEFORE - 6]), max(v[BEFORE - 6:BEFORE + 18])
    half = calm + (top - calm) / 2
    for i in range(BEFORE - 6, BEFORE + 18):
        if v[i] >= half:
            return i - (v[i] - half) / max(v[i] - v[i - 1], 1e-9)
    return None


def seen(cuts, learn, use):
    """The light around a flash, from the spots that react."""
    spots = range(len(cuts[0][0]))
    weight = []
    for s in spots:
        lit = [sum(c[BEFORE + k][s] for k in range(3, 8)) / 5 - sum(c[k][s] for k in range(4, 18)) / 14 for c in learn]
        weight.append(middle(lit))
    # Noise is as often below as above, and light only adds.
    limit = -min(min(weight), 0.0)
    weight = [w if w > limit else 0.0 for w in weight]
    if not any(weight):
        return None
    lines = [[sum(w * v for w, v in zip(weight, f) if w) / sum(weight) for f in c] for c in use]
    lines = [[v - middle(l[:BEFORE - 6]) for v in l] for l in lines]
    # The camera's pictures come at other moments each time, so the middle half
    # of the flashes together show more than single pictures can.
    few = len(lines) // 4
    return [sum(sorted(x)[few:len(x) - few]) / (len(x) - 2 * few) for x in zip(*lines)]


def delay(screen, camera):
    light = [sum(f) / len(f) for f in screen]
    steps = [b - a for a, b in zip(light, light[1:])]
    flashes = [i + 1 for i, s in enumerate(steps) if s > max(steps) * 0.6]
    flashes = [i for i in flashes if i >= BEFORE and i + AFTER < min(len(screen), len(camera))]
    if len(flashes) < 8:
        return None, f"only {len(flashes)} flashes"
    def cut(v):
        return [v[i - BEFORE:i + AFTER] for i in flashes]

    cuts, there = cut(camera), rise([middle(x) for x in zip(*cut(light))])
    out = []
    for a, b in [(cuts[::2], cuts[1::2]), (cuts[1::2], cuts[::2])]:
        line = seen(cuts, a, b)
        if line is None:
            return None, "nothing in the picture reacts to the flashes"
        noise = max(abs(v) for v in line[:BEFORE - 6])
        if max(line[BEFORE - 6:BEFORE + 18]) < 4 * noise:
            return None, f"too weak: {max(line[BEFORE - 6:BEFORE + 18]):.2f} of 255, and {noise:.2f} without a flash"
        out.append((rise(line) - there) * 1000 / 60)
    return out, f"{len(flashes)} flashes"


def test():
    dice = random.Random(4)
    for true_ms, strength in [(20, 3.0), (-30, 3.0), (60, 3.0), (20, 1.5), (20, 0.0)]:
        n, spots = 2400, W * H
        starts = [k * 118 + 40 + dice.randrange(6) for k in range(19)]
        screen = [[255.0 if any(a <= i < a + 6 for a in starts) else 0.0] for i in range(n)]
        # A picture each 32 ms, of which the nearest shows, a slow drift, and
        # noise in each spot.
        film = []
        for k in range(int(n * 1000 / 60 / 32) + 2):
            t = (k * 32 - true_ms) * 60 / 1000
            lit = strength if any(a - 0.5 <= t < a + 5.5 for a in starts) else 0.0
            film.append([90 + k / 150 + dice.gauss(0, 0.6) + (lit if s % 5 == 0 else 0.0) for s in range(spots)])
        camera = [film[round(i * 1000 / 60 / 32)] for i in range(n)]
        got, why = delay(screen, camera)
        ok = got is None if strength == 0.0 else got is not None and all(abs(g - true_ms) < 17 for g in got)
        print("ok   " if ok else "WRONG", f"true {true_ms} ms, strength {strength}:", got and [round(g, 1) for g in got], why)
        if not ok:
            sys.exit(1)


if sys.argv[1:] == ["--test"]:
    test()
else:
    screen, camera = read(sys.argv[1]), read(sys.argv[2])
    if all(max(x) - min(x) < 0.05 for x in zip(*camera[60:360])):
        sys.exit("The camera's picture is frozen. It is covered or switched off")
    got, why = delay(screen, camera)
    if got is None:
        sys.exit(f"The camera could not be measured: {why}")
    ok = all(abs(g) <= 40 for g in got)
    print(f"{'PASS' if ok else 'FAIL'}  the camera is {got[0]:.1f} and {got[1]:.1f} ms after the screen, each from half of {why} (limit 40)")
    sys.exit(not ok)

#!/usr/bin/env python3
"""Makes the music of the demo video: demo-music.py FILE.wav SECONDS

Four chords, played softly by numbers alone. Nobody else has any right in it."""
import sys
import wave

import numpy as np

RATE, BEAT = 48000, 60 / 96
CHORDS = [(57, 60, 64, 71), (53, 57, 60, 67), (48, 55, 60, 64), (55, 59, 62, 69)]
ORDER = (0, 2, 1, 3, 2, 1, 3, 2)
file, seconds = sys.argv[1], float(sys.argv[2])
out = np.zeros((int(RATE * (seconds + 4)), 2))


def note(at, key, long, loud, side, tones, soft):
    """One tone that begins fast and fades, or slowly if it is `soft`."""
    t = np.arange(int(long * RATE)) / RATE
    f = 440 * 2 ** ((key - 69) / 12)
    wave = sum(a * np.sin(2 * np.pi * f * n * t) for n, a in tones)
    shape = np.minimum(t / 0.6, 1) * np.minimum((long - t) / 0.9, 1) if soft else np.minimum(t / 0.006, 1) * np.exp(-3.4 * t)
    i = int(at * RATE)
    part = (wave * shape * loud)[: max(0, len(out) - i)]
    out[i : i + len(part), 0] += part * (1 - side)
    out[i : i + len(part), 1] += part * side


bar = 0
while bar * 4 * BEAT < seconds:
    at, chord = bar * 4 * BEAT, CHORDS[bar % 4]
    for n, key in enumerate(chord):
        note(at, key, 4 * BEAT + 0.8, 0.05, 0.3 + 0.13 * n, [(1, 1), (2, 0.25)], True)
    note(at, chord[0] - 12, 2 * BEAT, 0.2, 0.5, [(1, 1), (2, 0.3)], False)
    note(at + 2.5 * BEAT, chord[0] - 12, BEAT, 0.14, 0.5, [(1, 1), (2, 0.3)], False)
    if bar >= 1:
        for n, step in enumerate(ORDER):
            note(at + n * BEAT / 2, chord[step] + 12, 1.4, 0.075 if n % 2 else 0.1, 0.35 + 0.3 * (n % 2), [(1, 1), (2, 0.4), (3, 0.12)], False)
    bar += 1
# An echo, and then quiet at both ends.
for wait, loud in ((0.31, 0.3), (0.47, 0.18), (0.94, 0.08)):
    d = int(wait * RATE)
    out[d:] += out[:-d, ::-1] * loud
out = out[: int(RATE * seconds)]
t = np.arange(len(out)) / RATE
out *= (np.minimum(t / 0.5, 1) * np.minimum((seconds - t) / 2, 1))[:, None]
out *= 0.6 / np.abs(out).max()
with wave.open(file, "wb") as w:
    w.setparams((2, 2, RATE, 0, "NONE", ""))
    w.writeframes((out * 32767).astype("<i2").tobytes())

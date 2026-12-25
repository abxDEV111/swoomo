#!/usr/bin/env python3
"""For the test scripts: reads what a window writes with SWOOMO_PLACES.

places.py FILE area NAME [first|last]   left, top, width and height of a control
places.py FILE text TEXT                the same of a text
places.py FILE spot NAME [first|last]   where to click it, and 0. If it is
                                        scrolled away: where to turn the wheel,
                                        and how often, with a minus for up
places.py FILE state NAME [first|last]  on, off or -, and ready or grey
places.py FILE count PATTERN            how many controls have such a name
places.py FILE second S LENGTH          where a second of the video stands
places.py FILE picture X Y [SHAPE]      a place in the picture, from 0 to 1. Without
                                        its width by height, it is 16 to 9
places.py FILE full NAME [FILE...]      yes if a click reaches all of a control
                                        in one of these files
places.py FILE cut WIDTH HEIGHT [FILE]  controls that no click reaches as a
                                        whole in any of these files, and texts
                                        that leave the window

Without an exact name, the one that starts like it counts. Texts count only if
there is no button or slider with that name. If several have the same name,
`first` is the one at the top left, and `last` the one at the bottom right.
"""
import re
import sys
from collections import namedtuple

Control = namedtuple("Control", "x y w h on ready name kind seen")


def read(file):
    all = []
    for line in open(file):
        x, y, w, h, on, ready, name, kind, seen = line.rstrip("\n").split("\t")
        seen = None if seen == "-" else tuple(map(int, seen.split()))
        all.append(Control(int(x), int(y), int(w), int(h), on, ready, name, kind, seen))
    return all


def find(name, which="first"):
    for good in (lambda n: n == name, lambda n: n.startswith(name)):
        found = [c for c in all if good(c.name)]
        found = [c for c in found if c.kind not in ("Label", "TextRun")] or found
        if found:
            found.sort(key=lambda c: c.x + c.y + (c.w + c.h) / 2)
            return found[-1 if which == "last" else 0]
    return None


def text(name):
    return next((c for c in all if c.name == name and c.kind == "Label"), None)


def parts():
    """Where the settings begin, where the icons beside them do, where both begin
    and end from top to bottom, and how large everything is drawn."""
    side = find("Width of the settings")
    if not side:
        return None
    scale = side.w / 8
    right = max(c.x + c.w for c in all if c.name.endswith(": settings"))
    return side.x + side.w / 2, right - 52 * scale, side.y, side.y + side.h, scale


def spot(c):
    x, y = c.x + c.w // 2, c.y + c.h // 2
    if c.seen and c.seen[3] >= min(c.h, 12):
        return c.seen[0] + c.seen[2] // 2, c.seen[1] + c.seen[3] // 2, 0
    if c.kind != "Label" and c.ready != "grey" and (foot := find("Open folder: ")) and not c.seen:
        # U8. The projects scroll between the rows at the top and at the bottom.
        at = foot.x // 2, foot.y // 2 + 30
        return *at, 2 if y > at[1] else -2
    if c.kind == "Label" or c.ready == "grey" or not parts():
        return x, y, 0
    begin, rail, top, bottom, scale = parts()
    if x > begin:
        # Beside the texts of the settings, or over the icons.
        at = x if x > rail else (begin + rail) / 2, (top + bottom) / 2
        far = y - (bottom if y > at[1] else top + 50 * scale)
    else:
        # The rows of the timeline scroll below the pointer at their heads.
        rows = [b.y + b.h for b in all if re.search(r": row|^Mute", b.name) and b.seen]
        if not rows:
            # A dialog lies over everything. Its middle is there too.
            return int(rail / 2), int((top + bottom) / 2), 3 if y > (top + bottom) / 2 else -3
        end = max(rows)
        at = 20 * scale, end - 10 * scale
        far = y - (end if y > at[1] else end - 60 * scale)
    # One turn of the wheel is 80.
    turns = int(abs(far) / (80 * scale)) + 1
    return int(at[0]), int(at[1]), min(turns, 9) * (1 if far > 0 else -1)


file, what, *args = sys.argv[1:]
all = read(file)
if what in ("area", "text"):
    c = find(*args) if what == "area" else text(*args)
    print(*(c[:4] if c else (0, 0, 0, 0)))
elif what == "spot":
    c = find(*args)
    print(*(spot(c) if c else (0, 0, 0)))
elif what == "state":
    c = find(*args)
    print(f"{c.on} {c.ready}" if c else "missing")
elif what == "count":
    print(len([c for c in all if re.match(args[0], c.name)]))
elif what == "second":
    s = [c for c in all if re.match(r"(Segment|Title card) \d", c.name) and c.kind != "Label"]
    left, right = min(c.x for c in s), max(c.x + c.w for c in s)
    print(round(left + float(args[0]) / float(args[1]) * (right - left)))
elif what == "picture":
    # In the middle of what is left beside the settings.
    shape = float(args[2]) if len(args) > 2 else 16 / 9
    begin, _, top, bottom, scale = parts()
    w, h = begin / scale, (bottom - top) / scale
    small = max(c.x + c.w for c in all) / scale < 1040
    edge = 10 if small else 16
    width = min(w - 2 * edge, (h - 2 * edge) * shape)
    height = width / shape
    x, y = float(args[0]) - 0.5, float(args[1]) - 0.5
    print(round((w / 2 + x * width) * scale), round((top / scale + h / 2 + y * height) * scale))
elif what == "full":
    name, *more = args
    files = [all] + [read(f) for f in more]
    print("yes" if any(c.name == name and c.seen and c.seen[2] >= c.w - 1 and c.seen[3] >= c.h - 1 for f in files for c in f) else "no")
elif what == "cut":
    width, height, *more = args
    width, height = float(width), float(height)
    files = [all] + [read(f) for f in more]
    whole = {(c.name, c.kind) for f in files for c in f if c.seen and c.seen[2] >= c.w - 1 and c.seen[3] >= c.h - 1}
    bad = set()
    for f in files:
        for c in f:
            if c.kind in ("Label", "TextRun", "Image", "ProgressIndicator"):
                if c.x < -1 or c.x + c.w > width + 1:
                    bad.add(f"{c.name} (text at {c.x}, {c.y}, {c.w} wide)")
            elif c.ready == "ready" and (c.name, c.kind) not in whole:
                bad.add(f"{c.name} ({c.x}, {c.y}, {c.w} × {c.h}, reached: {c.seen})")
    print(*sorted(bad), sep="\n", end="\n" if bad else "")
else:
    sys.exit(__doc__)

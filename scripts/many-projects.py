#!/usr/bin/env python3
"""For the tests of the window with all projects (U8): many different projects from
one recording.

many-projects.py RECORDING.swoomo FOLDER [count]

They have other names, ages, looks, lengths and shapes. Each one counts as a recording
of its own, so it also needs a small picture of its own.
"""
import json
import os
import shutil
import sys
import time
from pathlib import Path

NAMES = ["Spring launch", "How to sign in", "Search in the new editor", "Welcome tour", "Short for phones", "Install from the terminal", "Checkout, second try", "Weekly numbers", "Fixing the build", "New sign-in page", "Night build", "Für Köln"]
SCHEMA = 13
COLOURS = [((75, 63, 214), (239, 127, 139)), ((255, 154, 90), (217, 70, 143)), ((15, 143, 140), (29, 63, 143)), ((42, 127, 98), (165, 201, 87)), ((29, 111, 209), (87, 199, 217)), ((43, 45, 56), (90, 95, 115))]

recording, folder = Path(sys.argv[1]), Path(sys.argv[2])
count = int(sys.argv[3]) if len(sys.argv) > 3 else len(NAMES)
folder.mkdir(parents=True, exist_ok=True)
now = time.time()
for i in range(count):
    name = NAMES[i % len(NAMES)] + (f" {i // len(NAMES) + 1}" if i >= len(NAMES) else "")
    to = folder / f"{name}.swoomo"
    shutil.copytree(recording, to)
    # The small copies tell recordings apart by the sizes of their files.
    for f in sorted((to / "media").glob("system*"))[:1]:
        with f.open("ab") as out:
            out.write(bytes(i + 1))
    edit = json.loads((to / "project.json").read_text()) if (to / "project.json").exists() else {"schema_version": SCHEMA}
    a, b = COLOURS[i % len(COLOURS)]
    edit["frame"] = {"background": [list(a), list(b)]}
    if i % len(NAMES) == 4:
        edit["shape"] = [9, 16]
    (to / "project.json").write_text(json.dumps(edit))
    made = now - i * 7.3 * 3600
    os.utime(to / "recording.json", (made, made))

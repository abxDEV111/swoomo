#!/usr/bin/env python3
"""U5. Makes the font for the Chinese texts of the windows: Noto Sans SC with only
the letters that they use. The whole font has 17 MB, and this one 0.3 MB.

Run it after every change to apps/desktop/src/words/chinese.rs; a test finds
letters that are missing. It needs fontTools (python3-fonttools).
"""
import hashlib
import re
import shutil
import sys
import urllib.request
from pathlib import Path

from fontTools import subset

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "apps/desktop/assets"
FROM = "https://raw.githubusercontent.com/google/fonts/a85815a42757630ce188fdad368c2dfc444d4773/ofl/notosanssc/"
FONT = ("NotoSansSC.ttf", "NotoSansSC%5Bwght%5D.ttf", "a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da")
LICENCE = ("NotoSansSC-OFL.txt", "OFL.txt", "1c05c68c34f9708415aada51f17e1b0092d2cea709bf4a94cd38114f9e73d7d9")


def fetch(name, path, checksum):
    file = ROOT / ".deps/src" / name
    if not file.exists():
        file.parent.mkdir(parents=True, exist_ok=True)
        part = file.with_suffix(".part")
        with urllib.request.urlopen(FROM + path) as answer, part.open("wb") as out:
            shutil.copyfileobj(answer, out)
        part.rename(file)
    if hashlib.sha256(file.read_bytes()).hexdigest() != checksum:
        sys.exit(f"{file} is not the file that was expected")
    return file


# What Inter has is taken from Inter, so only letters from here on count: the
# signs of Chinese, its letters, and the full-width ones.
text = (ROOT / "apps/desktop/src/words/chinese.rs").read_text() + (ROOT / "apps/desktop/src/words/mod.rs").read_text()
letters = sorted(set(re.findall(r"[\u3000-\u9fff\uff00-\uffef]", text)))

OUT.mkdir(exist_ok=True)
options = subset.Options()
# No other ways to write letters, and no help for very coarse screens.
options.layout_features = []
options.hinting = False
options.name_IDs = ["*"]
font = subset.load_font(str(fetch(*FONT)), options)
small = subset.Subsetter(options)
small.populate(unicodes=[ord(c) for c in letters])
small.subset(font)
subset.save_font(font, str(OUT / "NotoSansSC.ttf"), options)
shutil.copy(fetch(*LICENCE), OUT / "NotoSansSC-OFL.txt")
print(f"{len(letters)} letters, {(OUT / 'NotoSansSC.ttf').stat().st_size // 1000} kB")

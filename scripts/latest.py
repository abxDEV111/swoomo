#!/usr/bin/env python3
"""U9. Writes the signed latest.json of a release.

scripts/latest.py APPIMAGE VERSION ADDRESS PAGE NEWS.json KEY.pem > latest.json

ADDRESS is where the AppImage will lie, and NEWS.json has what is new: up to three
short lines for each language, as {"en": ["..."], "de": ["..."], ...}. The key is an
Ed25519 one, and openssl asks for its password.
"""
import hashlib
import json
import pathlib
import subprocess
import sys
import tempfile

LANGUAGES = ["en", "de", "fr", "it", "ru", "zh"]


def latest(app, version, address, page, news):
    if sorted(news) != sorted(LANGUAGES):
        sys.exit(f"The news need exactly these languages: {', '.join(LANGUAGES)}")
    for language, lines in news.items():
        if not 1 <= len(lines) <= 3 or max(map(len, lines)) > 120:
            sys.exit(f"{language}: one to three lines with at most 120 letters")
    data = pathlib.Path(app).read_bytes()
    all = {"version": version, "file": address, "size": len(data), "sha256": hashlib.sha256(data).hexdigest(), "page": page, "news": news}
    # install.sh reads it line by line, so every name has one of its own.
    return json.dumps(all, indent=1, ensure_ascii=False)


def signed(text, key):
    with tempfile.NamedTemporaryFile() as f:
        f.write(text.encode())
        f.flush()
        by = subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", key, "-in", f.name], stdout=subprocess.PIPE, check=True).stdout
    return f'{{\n"signature": "{by.hex()}",\n"latest": {text}\n}}\n'


def public(key):
    """The half that everybody may know: the last 32 bytes of its usual form."""
    return subprocess.run(["openssl", "pkey", "-in", key, "-pubout", "-outform", "DER"], stdout=subprocess.PIPE, check=True).stdout[-32:].hex()


if __name__ == "__main__":
    if len(sys.argv) != 7:
        sys.exit(__doc__)
    app, version, address, page, news, key = sys.argv[1:]
    sys.stdout.write(signed(latest(app, version, address, page, json.loads(pathlib.Path(news).read_text())), key))

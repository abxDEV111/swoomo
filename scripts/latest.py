#!/usr/bin/env python3
"""U9. Writes the signed latest.json of a release.

scripts/latest.py APPIMAGE VERSION ADDRESS PAGE NEWS.json KEY.pem > latest.json
scripts/latest.py --news NEWS.json VERSION     only looks whether the news are complete
scripts/latest.py --public KEY.pem             the half of the key that everybody may know

ADDRESS is where the AppImage will lie, and NEWS.json has what is new: up to three
short lines for each language, as {"version": "0.24.0", "en": ["..."], "de": ["..."]}.
The key is an Ed25519 one, and openssl asks for its password.
"""
import hashlib
import json
import pathlib
import subprocess
import sys
import tempfile

LANGUAGES = ["en", "de", "fr", "it", "ru", "zh"]


def read_news(file, version):
    news = json.loads(pathlib.Path(file).read_text())
    if (of := news.pop("version", None)) != version:
        sys.exit(f"{file} has the news of {of}, and not of {version}")
    return complete(news)


def complete(news):
    if sorted(news) != sorted(LANGUAGES):
        sys.exit(f"The news need exactly these languages: {', '.join(LANGUAGES)}")
    for language, lines in news.items():
        if not 1 <= len(lines) <= 3 or max(map(len, lines)) > 120:
            sys.exit(f"{language}: one to three lines with at most 120 letters")
    return news


def latest(app, version, address, page, news):
    complete(news)
    data = pathlib.Path(app).read_bytes()
    all = {"version": version, "file": address, "size": len(data), "sha256": hashlib.sha256(data).hexdigest(), "page": page, "news": news}
    # install.sh reads it line by line, so every name has one of its own.
    return json.dumps(all, indent=1, ensure_ascii=False)


def openssl(*what):
    done = subprocess.run(["openssl", *what], stdout=subprocess.PIPE)
    if done.returncode:
        sys.exit("The key does not open. Is it the right password?")
    return done.stdout


def signed(text, key):
    with tempfile.NamedTemporaryFile() as f:
        f.write(text.encode())
        f.flush()
        by = openssl("pkeyutl", "-sign", "-rawin", "-inkey", key, "-in", f.name)
    return f'{{\n"signature": "{by.hex()}",\n"latest": {text}\n}}\n'


def public(key):
    """The half that everybody may know: the last 32 bytes of its usual form."""
    return openssl("pkey", "-in", key, "-pubout", "-outform", "DER")[-32:].hex()


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--news":
        read_news(*sys.argv[2:])
        sys.exit()
    if len(sys.argv) == 3 and sys.argv[1] == "--public":
        print(public(sys.argv[2]))
        sys.exit()
    if len(sys.argv) != 7:
        sys.exit(__doc__)
    app, version, address, page, news, key = sys.argv[1:]
    sys.stdout.write(signed(latest(app, version, address, page, read_news(news, version)), key))

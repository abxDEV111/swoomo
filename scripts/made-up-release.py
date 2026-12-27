#!/usr/bin/env python3
"""U9. A made-up new version of Swoomo for tests, on a server of this computer.

scripts/made-up-release.py [APPIMAGE] [--folder DIR]

It is the AppImage of scripts/package.sh with 0.99.0 as its number, signed with a key
that is made for this run. Prints two lines for the shell, and serves until it ends:

    export SWOOMO_UPDATE_FROM=http://127.0.0.1:PORT/good/latest.json
    export SWOOMO_UPDATE_KEY=...

Instead of `good`, these are the ones that must be refused, or come from elsewhere:
now (the first version, for install.sh), changed, forged, foreign, old, half, moved.
And slow is a good one that takes about eight seconds, and dead one that does not
start.
"""
import http.server
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import latest  # noqa: E402

root = pathlib.Path(__file__).resolve().parent.parent
NEW = "0.99.0"
NEWS = {
    "en": ["Everything is a little faster.", "The magnifying glass can be moved with the arrow keys, and it stays inside the picture.", "Fixed: the first second of the music was too quiet."],
    "de": ["Alles ist ein wenig schneller.", "Die Lupe lässt sich mit den Pfeiltasten bewegen und bleibt dabei im Bild.", "Behoben: Die erste Sekunde der Musik war zu leise."],
    "fr": ["Tout est un peu plus rapide.", "La loupe se déplace avec les touches fléchées et reste dans l’image.", "Corrigé : la première seconde de la musique était trop faible."],
    "it": ["Tutto è un po’ più veloce.", "La lente si sposta con i tasti freccia e resta dentro l’immagine.", "Corretto: il primo secondo della musica era troppo basso."],
    "ru": ["Всё работает немного быстрее.", "Лупу можно двигать клавишами со стрелками, и она остаётся в кадре.", "Исправлено: первая секунда музыки была слишком тихой."],
    "zh": ["一切都更快了一点。", "可以用方向键移动放大镜，它会留在画面内。", "已修复：音乐的第一秒声音太小。"],
}


def renumbered(app, folder):
    """The same Swoomo with another number, which has to be as long."""
    old = re.search(r'^version = "(.+)"', (root / "Cargo.toml").read_text(), re.M)[1]
    assert len(old) == len(NEW), "the numbers are not equally long"
    subprocess.run([app, "--appimage-extract"], cwd=folder, stdout=subprocess.DEVNULL, check=True)
    tree = folder / "squashfs-root"
    for name in ["swoomo", "swoomo-app"]:
        f = tree / "usr/lib/swoomo" / name
        data = f.read_bytes()
        assert old.encode() in data, f"{f} is not version {old}"
        f.write_bytes(data.replace(old.encode(), NEW.encode()))
    subprocess.run(["mksquashfs", tree, folder / "app.squashfs", "-root-owned", "-noappend", "-comp", "zstd", "-Xcompression-level", "3", "-quiet", "-no-progress"], stdout=subprocess.DEVNULL, check=True)
    new = folder / "new.AppImage"
    new.write_bytes((root / ".deps/src/appimage-runtime").read_bytes() + (folder / "app.squashfs").read_bytes())
    new.chmod(0o755)
    shutil.rmtree(tree)
    return old, new


def main():
    args = sys.argv[1:]
    folder = None
    if "--folder" in args:
        i = args.index("--folder")
        folder = pathlib.Path(args[i + 1]).resolve()
        folder.mkdir(parents=True, exist_ok=True)
        del args[i:i + 2]
    app = pathlib.Path(args[0] if args else next(pathlib.Path(os.environ.get("PACKAGES", root / "target/package")).glob("Swoomo-*.AppImage"))).resolve()
    keep = tempfile.TemporaryDirectory() if folder is None else None
    folder = folder or pathlib.Path(keep.name)
    old, new = renumbered(app, folder)
    keys = [folder / "key.pem", folder / "other.pem"]
    for k in keys:
        subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", k], stderr=subprocess.DEVNULL, check=True)
    data = new.read_bytes()
    middle = len(data) // 2
    files = {"now": app.read_bytes(), "good": data, "moved": data, "slow": data, "half": data, "changed": data[:middle] + bytes([data[middle] ^ 1]) + data[middle + 1:], "dead": b"#!/bin/sh\necho a library is missing >&2\nexit 1\n"}

    class Answer(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            kind, _, name = self.path.strip("/").partition("/")
            content = texts.get(kind, "").encode() if name == "latest.json" else files.get(kind) if name.endswith(".AppImage") else None
            if name == "install.sh":
                content = (root / "packaging/install.sh").read_bytes()
            if not content:
                return self.send_error(404)
            if kind == "moved" and name.endswith(".AppImage") and self.server is not second:
                return self.send_error(404)
            self.send_response(200)
            self.send_header("Content-Length", str(len(content)))
            self.end_headers()
            if kind == "half" and name.endswith(".AppImage"):
                content = content[:middle]
            step = len(content) // 100 + 1 if kind == "slow" and len(content) > 1 << 20 else len(content)
            try:
                for i in range(0, len(content), step):
                    self.wfile.write(content[i:i + step])
                    if step < len(content):
                        time.sleep(0.08)
            except (BrokenPipeError, ConnectionResetError):
                pass
            self.close_connection = True

        def log_message(self, *_):
            pass

    server, second = (http.server.ThreadingHTTPServer(("127.0.0.1", 0), Answer) for _ in range(2))
    at, elsewhere = (f"http://127.0.0.1:{s.server_address[1]}" for s in (server, second))

    def text(kind, version=NEW, base=at, key=keys[0]):
        page = "https://github.com/abxDEV111/swoomo/releases/latest"
        (folder / "file").write_bytes(data if kind in ("half", "changed") else files.get(kind, data))
        return latest.signed(latest.latest(folder / "file", version, f"{base}/{kind}/Swoomo-x86_64.AppImage", page, NEWS), key)

    texts = {"now": text("now", old), "good": text("good"), "slow": text("slow"), "changed": text("changed"), "half": text("half"), "moved": text("moved", base=elsewhere), "old": text("old", "0.1.0"), "foreign": text("foreign", key=keys[1]), "dead": text("dead")}
    texts["forged"] = texts["good"].replace(NEW, "0.99.1")
    (folder / "file").unlink()
    threading.Thread(target=second.serve_forever, daemon=True).start()
    print(f"export SWOOMO_UPDATE_FROM={at}/good/latest.json\nexport SWOOMO_UPDATE_KEY={latest.public(keys[0])}", flush=True)
    server.serve_forever()


try:
    main()
except KeyboardInterrupt:
    pass

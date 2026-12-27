#!/usr/bin/env python3
"""U5. Goes through the editor and the bar like a person does, and shows every
state in every language, on invisible desktops. It finds each text that nobody can
read as a whole: cut off, ended with dots, wider than its button, or lying on
another one. It also finds what stayed English.

Needs `cargo build --release --workspace` first. Takes about four minutes.

test-languages.py [PART...]   only these parts, such as editor-1024x600-dark
PICTURES=1 test-languages.py  also keeps a picture of everything, for looking at

Results are in target/languages/. How the app finds such texts stands at the top of
apps/desktop/src/places.rs.
"""
import fcntl
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import latest

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "target/languages"
# What, its size, its colours. The tall ones show all settings without scrolling, and
# the first of them has the narrowest panel for them, where long words fit worst.
PARTS = [
    "editor-1024x600-light",
    "editor-1024x600-dark",
    "editor-720x480-dark",
    "editor-1024x1900-light",
    "editor-1280x1900-dark",
    "projects-1120x720-dark",
    "projects-720x480-light",
    "bar-1920x1080-light",
    "bar-1920x1080-dark",
    "bar-720x480-dark",
    "news-1920x1080-dark",
    "news-720x480-light",
]
# A word that each language has on the screen, to know that it speaks.
LANGUAGES = ["english", "german", "french", "italian", "russian", "chinese"]
EXPORT = ["Export", "Exportieren", "Exporter", "Esporta", "Экспорт", "导出"]
RECORD = ["Record", "Aufnehmen", "Enregistrer", "Registra", "Записать", "录制"]
PAUSE = ["Pause", "Pause", "Pause", "Pausa", "Пауза", "暂停"]
CANCEL = ["Cancel", "Abbrechen", "Annuler", "Annulla", "Отмена", "取消"]
OPEN_VIDEO = ["Open a video", "Video öffnen", "Ouvrir une vidéo", "Apri un video", "Открыть видео", "打开视频"]
PROJECTS = ["Projects", "Projekte", "Projets", "Progetti", "Проекты", "项目"]
AGAIN = ["Start again", "Neu beginnen", "Recommencer", "Ricomincia", "Начать заново", "重新开始"]
KEEP = ["Keep", "Behalten", "Garder", "Conserva", "Оставить", "保留"]
SAVE_KEYS = "Save the shortcuts that I press"
LATER = ["Later", "Später", "Plus tard", "Più tardi", "Позже", "以后再说"]
# U9. As long as they may be. What is new comes with a version, in every language.
NEWS = {
    "en": ["Texts and shapes can be copied from one project to another, together with their colours, borders and movement."],
    "de": ["Texte und Formen lassen sich mitsamt ihren Farben, Rändern und Bewegungen aus einem Projekt in ein anderes kopieren."],
    "fr": ["Les textes et les formes se copient d’un projet à l’autre, avec leurs couleurs, leurs bordures et leurs mouvements."],
    "it": ["Testi e forme si possono copiare da un progetto all’altro, insieme ai loro colori, ai bordi e ai movimenti."],
    "ru": ["Тексты и фигуры можно копировать из одного проекта в другой вместе с их цветами, рамками и движением."],
    "zh": ["文字和形状现在可以连同颜色、边框和动画一起，从一个项目复制到另一个项目中。"],
}
PAGES = ["General", "Recording", "Editor", "Shortcuts", "Storage", "About"]
# Names are the same everywhere, and so is what a person has written.
SAME = r"Swoomo|Recording \d|English|Deutsch|Français|Italiano|Ctrl|Shift|Alt(\+|$)|Tab$|Esc$|Inter|/|x264|FFmpeg|egui|wgpu|MIT|BSD|GPL|OFL|OpenH264|cosmic-text|libjpeg|Made-up camera|Your (text|title)|(Twitter|YouTube|Instagram)$|^GIF$"


def film(path, seconds, picture="testsrc2=s=1280x720:r=30"):
    """R17. A video of another program, which our own FFmpeg makes."""
    path.parent.mkdir(parents=True, exist_ok=True)
    what = ["-filter_complex", f"{picture}:d={seconds}[v];sine=440:r=8000:d={seconds}[a]", "-map", "[v]", "-map", "[a]"]
    make = [ROOT / ".deps/sw/bin/ffmpeg", "-nostdin", "-loglevel", "error", "-y", *what, "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "pcm_s16le", path]
    subprocess.run(make, check=True)
    return path


class Walk:
    """A program, and somebody who uses it. Its settings, recordings and all else are
    in a folder of their own."""

    def __init__(self, part, words, ending):
        self.part, self.words = part, words
        _, size, theme = part.split("-")
        self.width, self.height = map(int, size.split("x"))
        self.home = Path(tempfile.mkdtemp())
        self.file = f"{self.home}/places{ending}"
        self.app, self.shown, self.before = None, 0, None
        # Whether the rows of the timeline have been moved up.
        self.scrolled = False
        os.environ.update(HOME=str(self.home), SWOOMO_PLACES=f"{self.home}/places", SWOOMO_WINDOW="usual")
        # C10. Nobody has allowed the keyboard, so the settings say how.
        os.environ["SWOOMO_KEYS"] = "/nowhere"
        for name in ("XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME"):
            os.environ.pop(name, None)
        self.settings = self.home / ".config/swoomo/settings.json"
        self.settings.parent.mkdir(parents=True)
        (self.home / "Videos/Swoomo").mkdir(parents=True)
        self.settings.write_text(json.dumps({"theme": theme, "language": "english"}))

    def set(self, **values):
        """Changes the settings, as another window of Swoomo would."""
        new = self.settings.with_suffix(".new")
        new.write_text(json.dumps(json.loads(self.settings.read_text()) | values))
        new.rename(self.settings)

    def start(self, *arguments):
        for old in self.home.glob("places*"):
            old.unlink()
        self.app = subprocess.Popen([ROOT / "target/release/swoomo-app", *arguments])
        self.until(lambda: self.controls(), 20)

    def stop(self):
        if self.app:
            self.app.terminate()
            self.app.wait()
        subprocess.run(["pkill", "-f", "--", f"--edit {self.home}"])

    # What is on the screen.

    def lines(self, ending):
        try:
            return Path(self.file + ending).read_text().splitlines()
        except FileNotFoundError:
            return []

    def controls(self):
        """The name of everything that is there."""
        return [l.split("\t")[6] for l in self.lines(".screen")]

    def count(self, pattern):
        return sum(bool(re.match(pattern, name)) for name in self.controls())

    def until(self, test, seconds=4.0):
        """Waits for something."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if test():
                return True
            time.sleep(0.02)
        return False

    def rest(self):
        """Waits until nothing changes any more. While somebody speaks, that never
        happens."""
        last, end = None, time.monotonic() + 1.0
        while time.monotonic() < end and (now := [self.lines(e) for e in (".screen", ".cut", ".texts")]) != last:
            last = now
            time.sleep(0.08)

    # What a person does.

    def x(self, *words):
        return subprocess.run(["docker", "exec", os.environ["BOX"], "xdotool", *map(str, words)], capture_output=True, text=True).stdout

    def seen(self):
        return [self.lines(e) for e in (".screen", ".texts")]

    def done(self, before, wait):
        """Waits until it shows. A busy computer needs longer, and the next click would
        come to a page that is not there yet. Some things show nothing."""
        time.sleep(wait)
        self.until(lambda: self.seen() != before, 1.0)

    def key(self, *keys):
        before = self.seen()
        self.x("key", "--delay", 80, *keys)
        self.done(before, 0.2)

    def press(self, name, wait=0.3):
        # What still moves would be missed.
        self.rest()
        if spot := self.spot(name):
            before = self.seen()
            self.x("mousemove", *self.window(), *spot, "sleep", 0.1, "click", 1)
            self.done(before, wait)

    def window(self):
        return []

    def picture(self, name):
        """Of the editor's window, or of the whole screen."""
        what = ["-window_id", self.window()[1], "-video_size", f"{self.width}x{self.height}"] if self.window() else ["-video_size", os.environ["SCREEN"]]
        command = ["ffmpeg", "-nostdin", "-v", "quiet", "-y", "-f", "x11grab", "-draw_mouse", "0", *what, "-i", os.environ["DISPLAY"], "-frames:v", "1", OUT / f"{self.part}-{name}.png"]
        subprocess.run(command)

    # The test.

    def wrong(self, *what):
        print("WRONG", *what, flush=True)

    def show(self, state, words=None, names=False, ask=None):
        """Shows this state in every language, and at last in English again. With
        `names`, there are many names, which are the same everywhere. A message stays
        in the language that it came in: `ask` brings it again in each one."""
        words, texts = words or self.words, {}
        for language in [*LANGUAGES[1:], "english"]:
            word = words[LANGUAGES.index(language)]
            self.set(language=language)
            if not self.until(lambda: word in self.controls()):
                self.wrong(f"{state}: no {word} in {language}")
                continue
            if ask:
                ask(LANGUAGES.index(language))
            self.rest()
            if self.lines(".cut"):
                # Some things take their place in the next picture.
                time.sleep(0.5)
            for line in self.lines(".cut"):
                what, text, other, window = line.split("\t")
                if self.scrolled and what == "behind" and re.fullmatch(r"[\d.,]+\s\w+", text):
                    # The length of a segment, which has gone under the ruler.
                    continue
                self.wrong(f"{state} in {language}: {what} “{text}”", f"({other})" if other else "", "" if window == "root" else f"in “{window}”")
            texts[language] = set(self.lines(".texts")) | set(self.controls()) | self.others(language)
            if os.environ.get("PICTURES"):
                self.picture(f"{state}-{language}")
        for language in () if names else ("russian", "chinese"):
            for text in sorted(texts.get(language, set()) & texts.get("english", set())):
                # A folder in the list of files keeps its own name.
                folder = state == "choose-music" and text == "Videos"
                if re.search("[A-Za-z]{3}", text) and not re.search(SAME, text) and not folder:
                    self.wrong(f"{state} in {language}: “{text}” is English")
        # Without this, a click that did nothing would look like a good result.
        now = self.lines(".screen")
        if now == self.before:
            self.wrong(f"{state} looks exactly like the state before it")
        self.before = now
        self.shown += 1

    def report(self):
        """U10. The text is in English, for whoever repairs it."""
        self.press("Report a problem")
        self.until(lambda: self.count("Copy$") and not self.count("Checking"), 10)
        self.show("settings-report")
        self.press("Copy")
        self.until(lambda: self.count("Copy again"))
        self.show("settings-report-copied")

    def others(self, _language):
        """What else can be read, outside of the windows."""
        return set()


class Editor(Walk):
    def __init__(self, part):
        super().__init__(part, EXPORT, "")
        self.id = None
        # Narrower than possible, so it is as narrow as possible.
        self.set(setup_seen=True, panel_width=1 if self.height > 1000 and self.width < 1100 else None)
        self.open("Recording 1", 8, "--keys")

    def open(self, name, seconds, *keys):
        """Makes a recording and opens it."""
        self.edit(name, "record", "--fake", "--mic", "--system", "--camera", *keys, "--seconds", str(seconds), "--name", name)

    def edit(self, name, *make):
        """Opens what a command of Swoomo makes."""
        subprocess.run([ROOT / "target/release/swoomo", *make, "--folder", self.home], check=True, stdout=subprocess.DEVNULL)
        self.again(name)

    def again(self, name):
        """Opens a recording that is there already."""
        self.id = None
        self.start("--edit", self.home / f"{name}.swoomo")
        self.until(lambda: self.count("Segment 1 of"), 20)
        self.id = self.x("search", "--onlyvisible", "--name", "Swoomo").split()[-1]
        self.x("windowsize", self.id, self.width, self.height, "sleep", 0.8, "windowfocus", "--sync", self.id)

    def window(self):
        return ["--window", self.id] if self.id else []

    def spot(self, name):
        """Where its middle is. If it is scrolled away, this turns the wheel."""
        for _ in range(12):
            answer = subprocess.run(["python3", ROOT / "scripts/places.py", self.file, "spot", name], capture_output=True, text=True).stdout
            x, y, turns = map(int, answer.split())
            if (x, y) == (0, 0):
                time.sleep(0.1)
            elif turns == 0:
                return x, y
            else:
                self.x("mousemove", *self.window(), x, y, "sleep", 0.05, "click", "--repeat", abs(turns), "--delay", 20, 5 if turns > 0 else 4, "sleep", 0.3)
        self.wrong(f"there is no “{name}”")

    def show(self, state, **more):
        # Without the explanations below the pointer.
        self.x("mousemove", *self.window(), self.width // 3, 5)
        super().show(state, **more)

    def undo(self, times=1):
        self.key("Escape", *["ctrl+z"] * times)

    def write(self, *keys):
        """A new text. It gets the keyboard in the next picture, and an Escape
        before that would leave nothing chosen."""
        self.key(*keys)
        self.until(lambda: self.count("Font"))
        self.rest()
        self.key("Escape")

    def also(self, name):
        """Clicks it with Ctrl."""
        self.x("keydown", "ctrl")
        self.press(name)
        self.x("keyup", "ctrl")

    def tool(self, name):
        """In a small window, some tools are in a menu."""
        if not self.count(name + "$"):
            self.press("More tools")
        self.press(name)

    def shapes(self):
        self.press("Shapes" if self.count("Shapes$") else "More tools")

    def change(self, what, row):
        """The buttons of a row. In a small window they are in a menu."""
        if self.has_menu(row):
            self.press(f"{row}: row")
            self.press(what)
            self.key("Escape")
        else:
            self.press(f"{what}: {row}")

    def has_menu(self, row):
        """Whether this row has a menu. One that is too low to be seen is not there at
        all, so this turns the wheel until it is."""
        here = lambda: [l.split("\t") for l in self.lines("") if ": row\t" in l]
        for turn in [None] + [5] * 4 + [4] * 8:
            if any(l[6] == f"{row}: row" for l in here()) or not here():
                break
            if turn:
                self.scrolled = True
                x, y = [int(v) for v in here()[0][:2]]
                self.x("mousemove", *self.window(), x + 10, y + 10, "sleep", 0.05, "click", turn, "sleep", 0.3)
        return any(l[6] == f"{row}: row" for l in here())

    def menu(self, name):
        """The arrow beside the recording's name opens it. A small window has one button."""
        own = [n for n in ("This recording", "This video") if self.count(f"{n}$")]
        self.press(own[0] if own else "Menu")
        if name:
            self.press(name)

    def walk(self):
        self.show("start")
        for group in ("Cursor", "Clicks", "Zoom", "Camera", "Sound", "Looks", "Background"):
            self.press(f"{group}: settings")
            if group == "Clicks":
                self.press("Ripple")
                # C9.
                self.press("Sound: Soft")
            self.show(group.lower())
        # C10. The names of the keys are the same everywhere, as on the keys.
        self.press("Pressed keys: settings")
        self.show("pressed-keys")
        self.press("Label")
        for place in ("Top left", "Bottom, in the middle", "Bottom right"):
            self.press(place)
            self.show(f"label-{place}")
        self.press("Hide every Ctrl+C")
        self.show("a-hidden-kind")
        self.press("Ctrl+Shift+P at")
        self.show("a-shortcut")
        self.press("Hide this one")
        self.show("a-hidden-shortcut")
        self.press("Hide every Ctrl+Shift+P")
        self.show("a-shortcut-of-a-hidden-kind")
        self.key("Escape")
        self.press("Show pressed keys")
        self.show("without-pressed-keys")
        self.key(*["ctrl+z"] * 8)
        self.press("Sound: settings")
        self.change("Mute", "Microphone")
        self.show("muted")
        self.undo()
        # A8.
        self.key("Home")
        self.press("Speak afterwards")
        self.until(lambda: self.count("Record$"))
        time.sleep(0.8)
        self.show("speak")
        self.press("One part")
        self.show("speak-one-part")
        self.press("Microphone: Same as the desktop")
        self.show("microphones")
        self.key("Escape")
        self.press("From the white line")
        self.press("Record", 0)
        self.show("countdown", ask=lambda i: self.press(AGAIN[i], 0.1))
        self.until(lambda: any("are left" in t for t in self.lines(".texts")))
        self.show("speaking")
        self.key("space")
        self.until(lambda: self.count("Speak it again"))
        self.show("spoken")
        self.key("Escape")
        self.press("Sound: settings")
        self.show("two-voices")
        self.undo()
        self.press("Background: settings")
        for page in ("Wallpapers", "Own picture"):
            self.press(page)
            self.show(page)
        self.press("Wallpapers")
        self.press("Wallpaper 5")
        self.press("Add to favourites")
        self.show("favourite")
        self.press("Video size")
        self.show("sizes")
        self.press("9:16")
        self.press("Video size")
        self.show("sizes-for-another-shape")
        self.press("Fill the video")
        self.show("sizes-to-fill-the-video")
        self.key("Escape")
        self.press("Looks: settings")
        self.press("Name of the look")
        self.x("type", "--delay", 60, "Swoomo")
        self.press("Save")
        self.show("a-look")
        self.press("Name of the look")
        self.x("type", "--delay", 60, "Swoomo")
        self.show("replace-a-look")
        self.press("Swoomo: more")
        self.show("menu-of-a-look")
        self.press("Delete look")
        self.show("delete-a-look")
        self.press("Keep")
        self.press("Look of new recordings: ")
        self.show("looks-of-new-recordings")
        self.key("Escape")
        self.undo(4)
        self.press("Background: settings")
        self.press("Zoom 2 from")
        self.show("one-zoom")
        self.press("Stay at a spot")
        self.show("zoom-at-a-spot")
        self.key("Escape")
        self.press("Zoom: settings")
        self.show("changed-zooms")
        self.undo()
        self.key("shift+z", "Home")
        self.press("Zoom: settings")
        self.show("hidden-zooms")
        self.key("z")
        self.show("a-message")
        self.key("Escape", "shift+z")

        self.key("Home", "h")
        self.show("highlight")
        self.undo()
        self.key("b")
        self.show("blur")
        self.press("Pixels")
        self.show("pixels")
        self.press("Cover")
        self.show("cover")
        self.undo(3)
        self.key("g")
        self.show("magnifying-glass")
        self.press("Stays at a spot")
        self.show("magnifying-glass-at-a-spot")
        self.undo(2)
        self.write("t")
        self.show("text")
        self.press("Font", 1)
        self.show("fonts", names=True)
        self.key("Escape")
        self.undo()
        self.write("Home", "shift+t")
        self.show("title-card")
        self.undo()
        self.shapes()
        self.show("menu-of-shapes")
        for shape in ("Box", "Arrow", "Step"):
            if shape != "Box":
                self.shapes()
            self.press(shape)
            self.show(shape.lower())
            self.undo()
        self.shapes()
        self.press("Free drawing")
        self.show("free-drawing")
        self.key("Escape", "Escape")

        self.press("Segment 1 of")
        self.show("segment")
        self.key("Escape", "Home", "Right", "Right", "Right", "c", "Escape")
        self.press("Segment 2 of")
        self.press("2×")
        self.also("Segment 1 of")
        self.show("two-segments")
        self.undo(2)
        self.press("Camera part 1")
        self.show("camera-part")
        self.key("c")
        self.press("Camera part 2")
        self.show("second-camera-part")
        self.press("Screen and camera side by side (3)")
        self.show("side-by-side")
        self.press("Only the screen (4)")
        self.show("without-camera")
        self.undo(3)
        self.key("Home", "m")
        self.press("Marker at 0:00")
        self.show("marker")
        self.key("Right", "Right", "Right", "Right", "m")
        self.press("Marker at 0:00")
        self.show("two-markers")
        self.also("Segment 1 of")
        self.show("several-things")
        self.undo(2)

        self.menu(None)
        self.show("menu")
        self.key("Escape")
        if self.count("More tools"):
            self.press("More tools")
            self.show("more-tools")
            self.key("Escape")
        for row in ("Video", "Zoom", "Computer sound"):
            if self.has_menu(row):
                self.press(f"{row}: row")
                self.show(f"row-{row}")
                self.key("Escape")
        self.tool("Crop")
        self.show("crop")
        self.key("Escape", "ctrl+slash")
        self.show("keys")
        self.key("Escape")
        self.press("Settings") if self.count("Settings$") else self.menu("Settings")
        for page in PAGES:
            self.press(page)
            self.show(f"settings-{page}")
        self.report()
        self.press("Recording")
        self.press(SAVE_KEYS)
        self.until(lambda: self.count("Copy$"))
        self.show("settings-permission")
        self.press(SAVE_KEYS)
        self.key("Escape")
        self.key("F2")
        self.show("rename")
        self.key("Escape")
        self.menu("Delete this recording")
        self.show("delete")
        self.key("Escape")
        self.change("Mute", "Computer sound")
        self.press("Export", 1.5)
        self.show("export")
        for name, choice in (("Format", None), ("Quality", "Small file"), ("Size", "720p"), ("Pictures a second", "24")):
            self.press(f"{name}: ")
            if choice:
                self.press(choice)
            else:
                self.show("export-list")
                self.key("Escape")
        self.press("Export MP4")
        self.until(lambda: self.count("Play the video"), 120)
        self.show("exported")
        self.press("Back to editing")
        self.press("Export", 1.5)
        self.press("Format: ")
        self.press("GIF", 1.5)
        self.show("export-gif")
        self.press("How often it plays: ")
        self.show("export-gif-list")
        self.key("Escape")
        for name, choice in (("Size", "480p"), ("Pictures a second", "10")):
            self.press(f"{name}: ")
            self.press(choice)
        self.press("Export GIF")
        self.until(lambda: self.count("Open the GIF"), 120)
        self.show("exported-gif")
        self.stop()
        # A microphone in which nobody speaks.
        os.environ["SWOOMO_FAKE_VOICE"] = ""
        self.open("Recording 2", 4)
        self.press("Pressed keys: settings")
        self.show("no-saved-keys")
        self.stop()
        # A3. As if someone had chosen it: there is no window for files here.
        project = self.home / "Recording 2.swoomo"
        (project / "music").mkdir()
        file = project / "music/1.wav"
        make = [ROOT / ".deps/sw/bin/ffmpeg", "-nostdin", "-loglevel", "error", "-y", "-filter_complex", "sine=440:d=3,aresample=48000[a]", "-map", "[a]", "-map_metadata", "-1", "-c:a", "pcm_s16le", "-bitexact", file]
        subprocess.run(make, check=True)
        settings = project / "project.json"
        # Nothing was changed yet, so there is no such file.
        now = json.loads(settings.read_text()) if settings.exists() else {"schema_version": 17}
        settings.write_text(json.dumps(now | {"music": {"file": "1.wav", "name": "Swoomo.mp3"}}))
        self.again("Recording 2")
        self.press("Sound: settings")
        self.until(lambda: self.count("Remove the music"))
        self.press("Fades out at the end")
        self.until(lambda: any("repeats" in t for t in self.lines(".texts")))
        self.show("music")
        self.change("Mute", "Music")
        self.show("muted-music")
        self.undo(2)
        self.press("Choose other music")
        self.show("choose-music")
        self.key("Escape")
        self.stop()
        file.unlink()
        # A8. A voice without its file.
        now = json.loads(settings.read_text())
        piece = {"start": 0, "end": 2 * 10**9, "from": 0, "to": 2 * 10**9}
        settings.write_text(json.dumps(now | {"takes": [{"file": "1.wav", "from": 0, "to": 2 * 10**9, "pieces": [piece]}]}))
        self.again("Recording 2")
        self.press("Sound: settings")
        self.press("Fades out at the end")
        self.show("music-has-gone")
        self.press("New voice 1 from")
        self.show("a-voice-has-gone")
        self.key("Escape")
        self.press("Export")
        self.show("export-without-its-music")
        self.stop()
        # R17. A video of another program: nobody knows about any pointer, and its
        # sound is not a microphone.
        path = film(self.home / "films/Recording 3.mov", 4)
        self.edit("Recording 3", "import", path)
        self.show("film")
        self.press("Sound: settings")
        self.show("sound-of-a-film")
        self.press("Speak afterwards")
        self.until(lambda: self.count("Record$"))
        self.press("Record")
        self.until(lambda: any("are left" in t for t in self.lines(".texts")))
        time.sleep(0.8)
        self.key("space")
        self.until(lambda: self.count("Speak it again"))
        self.key("Escape")
        self.press("Sound: settings")
        self.show("two-voices-of-a-film")
        self.undo()
        self.press("Zoom: settings")
        self.show("zooms-of-a-film")
        self.key("z")
        self.show("zoom-of-a-film")
        self.key("Escape")
        self.show("a-film-with-a-zoom")
        self.press("Video size")
        self.press("9:16")
        self.press("Video size")
        self.press("Fill the video")
        self.show("a-film-fills-the-video")
        self.key("Escape")
        self.menu("Remove from Swoomo")
        self.show("remove-a-film")


class Bar(Walk):
    def __init__(self, part):
        super().__init__(part, RECORD, ".bar")
        subprocess.run(["docker", "exec", "-d", os.environ["BOX"], "xcompmgr"])

    def spot(self, name):
        def find():
            # Texts that only stand there come last.
            all = sorted((l.split("\t") for l in self.lines(".screen")), key=lambda c: c[7] == "Label")
            return [c for c in all if c[6] == name] or [c for c in all if c[6].startswith(name)]

        if self.until(find, 2):
            x, y, width, height = map(int, find()[0][:4])
            return x + width // 2, y + height // 2
        self.wrong(f"there is no “{name}”")

    def others(self, language):
        menu = lambda: subprocess.run([ROOT / "target/release/test-portal", "menu"], capture_output=True, text=True).stdout
        # The desktop asks for it again in its own time.
        time.sleep(0.2)
        return set(re.findall(r"\[(.*?)\]", menu()))

    def again(self):
        subprocess.run([ROOT / "target/release/test-portal", "press", "Open Swoomo"])
        time.sleep(1.5)

    def walk(self):
        # R17. A desktop without a window for files: there is a list.
        self.set(setup_seen=True)
        film(self.home / "Videos/Recording 1.mov", 1)
        (self.home / "Videos/Recording 2").mkdir()
        self.start()
        self.press("Open a video")
        self.show("videos")
        self.press("Recording 2")
        self.show("no-videos")
        self.stop()
        self.set(setup_seen=False)
        # The usual one, which also shows the menu of the icon in its top bar.
        self.desktop = subprocess.Popen([ROOT / "target/release/test-portal", "dark"])
        time.sleep(0.5)
        self.start()
        self.show("welcome")
        self.stop()
        self.set(setup_seen=True, countdown=3, camera=False)
        self.start()
        self.show("bar")
        self.press("Window", 1)
        self.show("pointing", CANCEL)
        self.press("Show a list", 1)
        self.show("windows")
        self.key("Escape")
        self.press("Area", 1)
        self.show("area", CANCEL)
        self.press("Size")
        self.show("sizes", CANCEL)
        self.key("Escape", "Escape")
        time.sleep(0.5)
        self.press("Screen")
        self.key("Escape")
        for list in ("Choose a microphone", "Choose a camera", "Countdown", "Settings"):
            self.press(list)
            self.show(list)
            if list != "Settings":
                self.key("Escape")
        # Muted speakers are said there, and above the bar.
        mute = lambda to: subprocess.run(["pactl", "set-sink-mute", "silent", to], check=True)
        mute("1")
        for page in PAGES[1:]:
            self.press(page)
            self.show(f"settings-{page}")
        self.report()
        self.press("Recording")
        self.press(SAVE_KEYS)
        self.until(lambda: self.count("Copy$"))
        self.show("settings-permission")
        self.press("General")
        self.press("Language: ")
        self.show("languages")
        self.key("Escape", "Escape")
        self.x("mousemove", *self.spot("Sound"))
        self.until(lambda: self.count("The computer’s sound is muted"))
        self.show("muted")
        mute("0")
        self.press("Mic")
        self.press("Sound")
        self.show("without-sound")
        self.press("Mic")
        self.press("Sound")
        self.set(countdown=10)
        self.press("Record", 0.6)
        self.show("countdown", CANCEL)
        self.press("Cancel", 1)
        self.set(countdown=0)
        self.press("Record", 3)
        # The bar hides, and comes back with this entry of the icon's menu.
        self.again()
        self.show("recording", PAUSE)
        self.press("Delete this recording")
        self.show("delete", KEEP)
        self.press("Keep")
        self.press("Stop", 4)
        self.again()
        (self.home / "text.mp4").write_text("This is no video.")
        self.chooses("text.mp4")
        self.show("no-video", ask=lambda n: self.press(OPEN_VIDEO[n], 1))
        # A long one takes a while. While its helpers stand still, it can be read.
        film(self.home / "long.mov", 3000, "color=s=64x64:r=1")
        self.chooses("long.mov")
        self.press("Open a video", 0)
        self.until(lambda: subprocess.run(["pkill", "-STOP", "-P", str(self.app.pid), "-f", "ffmpeg"]).returncode == 0)
        time.sleep(0.5)
        self.show("opening-a-video", CANCEL)
        self.press("Cancel", 1)

    def chooses(self, name):
        """What the desktop's own window for files answers from now on."""
        subprocess.run([ROOT / "target/release/test-portal", "folder", self.home / name])


class News(Bar):
    """U9. A new version, from a made-up release, and the first page of a file that
    somebody has downloaded."""

    def serve(self):
        """Says what it should, and gives half of the file, very slowly."""
        key = self.home / "key.pem"
        subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", key], stderr=subprocess.DEVNULL, check=True)
        (self.home / "new").write_bytes(bytes(35_000_000))
        self.gives = True

        class Answer(BaseHTTPRequestHandler):
            def do_GET(it):
                if it.path.endswith(".json"):
                    content = self.answer
                    it.send_response(200)
                    it.end_headers()
                    return it.wfile.write(content)
                if not self.gives:
                    return it.send_error(404)
                it.send_response(200)
                it.send_header("Content-Length", "35000000")
                it.end_headers()
                try:
                    it.wfile.write(bytes(18_000_000))
                    while True:
                        time.sleep(5)
                        it.wfile.write(b"0")
                except OSError:
                    pass

            def log_message(*_):
                pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Answer)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        at = f"http://127.0.0.1:{server.server_address[1]}"
        lines = {k: v * 3 for k, v in NEWS.items()}
        self.answer = latest.signed(latest.latest(self.home / "new", "0.99.0", f"{at}/new", "https://example.org", lines), key).encode()
        os.environ.update(SWOOMO_UPDATE_FROM=f"{at}/latest.json", SWOOMO_UPDATE_KEY=latest.public(key))

    def know(self, **values):
        """What the last look has found out."""
        file = self.home / ".config/swoomo/versions.json"
        new = file.with_suffix(".new")
        # As Swoomo does it, which may write at the same moment.
        with open(file.with_suffix(".turn"), "w") as turn:
            fcntl.flock(turn, fcntl.LOCK_EX)
            new.write_text(json.dumps((json.loads(file.read_text()) if file.exists() else {}) | values))
            new.rename(file)
        time.sleep(0.3)

    def walk(self):
        self.serve()
        # Our programs lie in a folder. This makes them those of an AppImage.
        file = self.home / "Swoomo.AppImage"
        file.write_text("#!/bin/sh\necho swoomo 0.0.1\n")
        file.chmod(0o755)
        os.environ.update(APPDIR=str(ROOT / "target/release"), APPIMAGE=str(file))
        self.start()
        # Not on a button, or its hint covers the next one.
        self.x("mousemove", 10, 10)
        self.show("first")
        self.stop()
        self.set(setup_seen=True, look_for_versions=False)
        self.start()
        self.press("Settings")
        self.press("About")
        self.show("about-not-looked")
        address, os.environ["SWOOMO_UPDATE_FROM"] = os.environ["SWOOMO_UPDATE_FROM"], ""
        self.stop()
        self.start()
        self.press("Settings")
        self.press("About")
        self.press("Look now", 1)
        self.show("about-offline")
        self.stop()
        os.environ["SWOOMO_UPDATE_FROM"] = address
        file.with_name(file.name + ".previous").write_text("")
        self.know(previous={"version": "0.0.0", "file": f"{file}.previous"})
        self.start()
        self.press("Settings")
        self.press("About")
        self.press("Look now", 1)
        self.show("about-found")
        self.press("Update", 1.5)
        self.show("about-loading")
        self.key("Escape")
        self.show("loading")
        self.gives = False
        self.press("Cancel", 1)
        self.show("found", LATER)
        self.press("Update", 1)
        self.show("failed")
        self.press("Settings")
        self.press("About")
        self.show("about-failed")
        self.key("Escape")
        self.press("Close")
        # That is written down as "Later", at some moment.
        self.until(lambda: json.loads((self.home / ".config/swoomo/versions.json").read_text()).get("later"))
        self.know(ready={"version": "0.99.0", "file": str(file)}, later=0)
        self.show("ready", LATER)
        self.press("Settings")
        self.press("About")
        self.show("about-ready")
        self.know(ready=None, newest={"version": "0.0.1"})
        self.show("about-newest")


class Projects(Editor):
    """U8. The window with all projects."""

    def __init__(self, part):
        Walk.__init__(self, part, PROJECTS, ".projects")
        self.id, videos = None, self.home / "Videos/Swoomo"
        self.start("--projects")
        self.find()
        self.show("none")
        subprocess.run([ROOT / "target/release/swoomo", "record", "--fake", "--system", "--seconds", "3", "--name", "demo", "--folder", self.home], check=True, stdout=subprocess.DEVNULL)
        subprocess.run([ROOT / "scripts/many-projects.py", self.home / "demo.swoomo", videos, "20"], check=True)
        self.until(lambda: self.count("20 projects"), 8)

    def find(self):
        self.until(lambda: self.x("search", "--onlyvisible", "--name", "^Projects"))
        self.id = self.x("search", "--onlyvisible", "--name", "^Projects").split()[-1]
        self.x("windowsize", self.id, self.width, self.height, "sleep", 0.8, "windowfocus", "--sync", self.id)

    def walk(self):
        self.show("cards", names=True)
        self.press("Sort: ")
        self.show("orders", names=True)
        self.key("Escape")
        self.press("More: How to sign in")
        self.show("menu", names=True)
        self.key("Escape")
        self.press("List")
        self.show("list", names=True)
        self.key("Down", "F2")
        self.show("rename", names=True)

        def says(*steps):
            """A message stays in its language, so it has to come again."""
            def ask(_):
                self.key("Escape")
                for s in steps:
                    self.x("type", "--delay", 20, s[1:]) if s.startswith("=") else self.key(s)
            return ask

        self.show("taken", names=True, ask=says("F2", "=Welcome tour", "Return"))
        self.key("Escape")
        self.show("bad-name", names=True, ask=says("F2", "=a/b", "Return"))
        self.key("Escape")
        self.show("in-the-trash", names=True, ask=says("ctrl+z", "Delete"))
        self.key("ctrl+z")
        (self.home / ".local/share/Trash").rename(self.home / "trash")
        (self.home / ".local/share").chmod(0o555)
        self.key("Delete")
        self.show("delete", names=True)
        self.key("Escape")
        (self.home / ".local/share").chmod(0o755)
        self.press("Search")
        self.x("type", "--delay", 20, "999")
        self.show("nothing-found")
        # U9.
        file = self.home / ".config/swoomo/versions.json"
        file.write_text(json.dumps({"newest": {"version": "99.0.0", "size": 35_000_000, "news": {k: v * 3 for k, v in NEWS.items()}}}))
        self.until(lambda: self.count("What is new"))
        self.show("new-version")
        self.press("What is new")
        self.show("what-is-new")


def walk(part):
    """One part, inside of its box."""
    one = {"editor": Editor, "projects": Projects, "bar": Bar, "news": News}[part.split("-")[0]](part)
    try:
        one.walk()
        print(f"finished, {one.shown} states in {len(LANGUAGES)} languages")
    finally:
        one.stop()
        shutil.rmtree(one.home, ignore_errors=True)


def start_all(parts):
    """Starts the parts, each on its own desktop, and shows what they have found."""
    OUT.mkdir(parents=True, exist_ok=True)
    jobs = []
    for part in parts:
        what, size, _ = part.split("-")
        width, height = map(int, size.split("x"))
        # The editor has room around it. The bar gets a screen of this size.
        screen = f"{max(width, 1920)}x{max(height, 1080) + 60}" if what not in ("bar", "news") else size
        log = open(OUT / f"{part}.log", "w")
        jobs.append((part, subprocess.Popen(["scripts/x11-box.sh", __file__, part], cwd=ROOT, env=os.environ | {"SCREEN": screen}, stdout=log, stderr=log)))
    failed = False
    for part, job in jobs:
        job.wait()
        lines = (OUT / f"{part}.log").read_text().splitlines()
        done = [l for l in lines if l.startswith("finished")]
        wrong = [l for l in lines if l.startswith("WRONG")]
        print(f"{part}:", done[0] if done else f"has failed, see target/languages/{part}.log", *wrong, sep="\n" if wrong else " ", flush=True)
        failed |= not done or bool(wrong)
    sys.exit(failed)


if __name__ == "__main__":
    if "BOX" in os.environ:
        walk(sys.argv[1])
    else:
        start_all(sys.argv[1:] or PARTS)

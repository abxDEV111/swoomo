# How Swoomo works

For people who read or change the code. This file says what Swoomo does and why. Measurements, and what was tried and dropped, are in [`decisions.md`](decisions.md). What each version brought is in [`../CHANGELOG.md`](../CHANGELOG.md).

- [The way of a recording](#the-way-of-a-recording)
- [The parts of the code](#the-parts-of-the-code)
- [The project folder](#the-project-folder)
- [Time](#time)
- [Zooms, camera and pointer](#zooms-camera-and-pointer)
- [The order of drawing](#the-order-of-drawing)
- [Recording](#recording)
- [Sound](#sound)
- [Export](#export)
- [What Linux does not allow, and what Swoomo does instead](#what-linux-does-not-allow-and-what-swoomo-does-instead)
- [Permission and privacy](#permission-and-privacy)
- [Installing and updating](#installing-and-updating)
- [Old systems](#old-systems)
- [Feature IDs](#feature-ids)

## The way of a recording

```text
screen and pointer     microphone, sound, camera     click helper (Wayland only)
         \                        |                        /
          +-------------- recorder, a process of its own --+
                                  |
                           project folder  <---- a video of another program
                                  |
      settings of the video ---> renderer ---> MP4 or GIF
               ^                  |
               +--- editor <------+  preview
```

- The recorder is a process of its own, because Wayland freezes windows that are covered. The window controls it through a private socket. If the window dies, the recording goes on.
- Recorded pictures and sounds never change. How the video looks is in one small file, so everything can be changed again later.
- The preview and the export draw with the same code, so they match.

## The parts of the code

| Folder | What it does |
| --- | --- |
| `apps/desktop` | The recording bar, the editor, the window with all projects and the settings, with `egui` |
| `crates/capture` | Pictures, pointer, clicks and shortcuts, from X11 or from the Wayland portal |
| `crates/camera` | The webcam, straight from the kernel (V4L2), and a made-up one for tests |
| `crates/audio` | Records and plays through the sound server |
| `crates/input-helper` | The small program that reads clicks on Wayland |
| `vendor/winit` | winit 0.30.13 with layers for the bar (R9). Not our own work |
| `crates/keys` | Decides which keys may be saved at all, and the small program that reads them on Wayland |
| `crates/recorder` | One clock for everything, pauses, and writing that survives a crash |
| `crates/control` | The private sockets, the folders of the user, and what is known about new versions |
| `crates/project` | The project folder and its files |
| `crates/motion` | Automatic zooms, and the paths of camera and pointer |
| `crates/cursors` | Knows the shape of a recorded pointer, and draws our own |
| `crates/notes` | Finished pictures of texts, shapes and pressed keys |
| `crates/render` | Draws one picture, on the graphics card or on the processor |
| `crates/media` | Matroska, JPEG, OpenH264, and FFmpeg with x264 |
| `crates/export` | Works out what stands where at each moment. Export, preview, sound, small copy, import |
| `crates/cli` | The command `swoomo`, with installing and updating |

`motion` holds only numbers, with no files and no pictures. So it can be tested without a screen. `spikes/` has test tools that are not part of the app.

## The project folder

```text
My recording.swoomo/
  recording.json        what was recorded and how, in sections
  events.jsonl          pointer, clicks, shortcuts and clock readings, one per line
  project.json          how the video looks
  media/                one file for each track and section
  cursors/<id>.png      each picture of the pointer once
  cursors/shapes.json   what they mean, such as "text"
  pictures/             own pictures that the video shows
  music/                own music, as plain sound
  voice/                voices that were spoken afterwards, as plain sound
```

- **A section** ends with a pause, a new size of the window, a change of the encoder, or shortly before a file reaches 4 GB. `recording.json` lists them all.
- **Formats have a number,** `schema_version`. For every change of a format, raise it and add a step that reads the older one, with a test. A file from a newer version is refused with a reason.
- **`project.json` is written beside the old one and then moved over it,** so a crash never leaves half a file. Values out of range are repaired when it is read, because the file may come from someone else.
- **Matroska and WAV** can still be read when a program dies while writing them.
- **The name of the folder is the name of the project (U8),** and nothing else knows it. So renaming moves the folder, and the system's own call for that never replaces another one. A window that works with a project holds a lock on its folder (`flock`). As long as anybody holds it, nobody else can rename or delete it.
- **Deleted projects go to the trash of the desktop,** as [freedesktop.org](https://specifications.freedesktop.org/trash-spec/latest/) describes it, on the same disk. `crates/export/src/manage.rs` does all of this, and draws the small pictures of the projects.
- **Small copies** for fast editing, sound waves and the pictures of the projects are in `~/.cache/swoomo`, 2 GB at most. Everything there can be deleted; Swoomo makes it again.

## Time

All times are nanoseconds of the system's steady clock (`CLOCK_MONOTONIC`). Times of other sources are converted when they arrive. The recorder notes when which sample of the sound was heard, and `crates/export/src/sound.rs` uses that to correct sound cards that run too fast or too slow.

There are three kinds of time:

| Kind | Counts |
| --- | --- |
| Recording time | The recording without its pauses. It never changes |
| Video time | What the viewer sees, after cuts, speeds and title cards |
| Running time | Video time that stands still while a title card shows |

Zooms, markers, texts, masks and camera views are saved in recording time, so a cut never moves them to another moment. Whatever moves by itself goes by running time. `Cuts` in `crates/project/src/cuts.rs` is the only place that turns one into the other.

## Zooms, camera and pointer

**Automatic zooms (Z1)** come from the clicks. The rules and their numbers are in `crates/motion/src/zooms.rs`:

| Rule | Value |
| --- | --- |
| Clicks that only started or stopped the recording are left out | first 0.3 s, last 1 s |
| Longest pause between two clicks of one zoom | 3 s |
| Clicks this close share a zoom even when they lie far apart | 1.2 s |
| The camera leaves before the first click | 0.6 s |
| It stays after the last one | 1.6 s |
| Two zooms closer than this are joined, and the camera moves over | 1 s |
| Usual level, and the least | 2×, 1.25× |
| Without clicks: a rest of the pointer that counts | 0.7 s within 2% of the width |

As soon as someone changes a zoom by hand, `project.json` holds the whole list. Until then it only says whether zooms are on.

**The camera (Z6)** moves like a weight on a spring that never swings over. The strength is 170 for Focused and 80 for Smooth. It stands still while the pointer is in the middle half of the view, and never shows anything outside the picture. The whole path is worked out ahead, in 240 steps a second, so a jump shows the same picture as playing.

**The pointer (C1, C2)** is recorded beside the picture and drawn anew. Its path is an average of the time before and after, 90, 50 or 25 ms to each side. A spring would always be late. Around each click the path returns to the recorded place within 0.25 s.

**Its shape (C3)** is found by comparing the recorded picture with the cursor themes on the computer. An unknown one stays as it was recorded. A shape that lasts less than 0.1 s is left out.

## The order of drawing

From the bottom to the top:

1. Background: two colours or a picture
2. Shadow, and the edge around the recording
3. The recording, cropped. Masks are already in its pixels
4. Highlight, which makes the rest darker
5. Magnifying glasses, at most four at a time
6. Texts and shapes that move with the picture
7. Clicks and the pointer
8. The camera
9. Texts and shapes that keep their place
10. Pressed keys

Zooms move 1 to 7. The camera and the last texts stay where they are. While the camera stands beside the screen, a zoom moves only what is inside the frame of the recording.

- **Masks change the pixels of the recording itself,** in `Player::approach` (`crates/export/src/movie.rs`). So nothing shows at their edges, whatever happens later.
- **A magnifying glass (Z5) shows 1 to 3 once more, larger around its middle.** It reads the recording's own pixels, where the masks already are, and scales them only once, so it is as sharp as a zoom. The highlight does not make it dark. Texts, clicks and the pointer lie above it, in their own size.
- **At the mouse, a glass has the same size in every zoom,** because the picture is larger there already. At a spot, it grows with the zoom, and so it always shows the same.
- **The graphics card and the processor use the same formulas,** in `scene.wgsl` and `cpu.rs`, and in `notes.wgsl` for texts. Change both together. A test compares them.
- **Pictures stay in the video's own colours (YUV)** from the recording to the encoder. Converting them back and forth took 14 ms for each one.

## Recording

- **OpenH264 encodes on the processor.** When it cannot keep up, the recorder begins a new section with JPEG pictures and tries H.264 again later.
- **Everything is on the disk every 1.5 s.** Threads of their own do that, because Linux can hold up writing for almost a second. The recorder stops by itself when less than 500 MB are free.
- **Desktops send a picture only when something changes.** The last one counts until the next one comes.
- **An area is a part of the whole screen.** The whole screen is on the disk, and the project knows which part to show.
- **A window that gets another size** begins a new section once the size has stayed the same for 0.2 s.
- **The webcam's own JPEG pictures are saved unchanged,** at up to full HD. If it is unplugged, the rest is still recorded.

## Sound

`Mixer` in `crates/export/src/sound.rs` is the only place that mixes, for the preview and for the video.

- Microphone and computer sound are separate WAV files, at 48,000 samples a second.
- **The microphone sounds as it was recorded.** Swoomo takes out no noise and changes nothing but the volume (owner, 26 December 2026).
- A limiter keeps two loud sounds together below full scale.
- Slower and faster segments keep their pitch. Above 4× they are silent.

**Music (A3)** goes into the project as plain sound, one hour at most and about 11.5 MB a minute. FFmpeg reads the file once, when it is added. The rules and their numbers are in `crates/export/src/music.rs`:

| Rule | Value |
| --- | --- |
| It begins again when it is shorter than the video. The end and the start then sound together | 30 ms |
| It fades out at the end | 3 s |
| It gets quieter while somebody speaks | 12 dB |
| It goes down before the voice begins | 0.3 s |
| It stays down in pauses shorter than this | 0.6 s |
| It comes back softly | 1 s |

- Somebody speaks where the microphone is 8 dB louder than the quiet moments around it. So a fan is no voice, and neither is a click. `crates/export/src/voice.rs` finds that out; it only listens.
- It plays at its own speed in slower and faster segments, and also under title cards.
- Its row on the timeline appears with it. Without pulled ends, it always reaches from the start of the video to its end.
- When the editor opens a project, it deletes music that the video no longer uses.

**Speaking afterwards (A8)** records a new voice while the editor plays the video. The top of `crates/project/src/take.rs` explains how it is saved, and `apps/desktop/src/editor/mic.rs` records it.

- **The new voice takes the place of the old one,** and only there. The old one is never changed: without the new one it is back. The computer's sound and the music stay.
- **It belongs to its picture.** The file goes on evenly with the video as it was cut at that moment, and pieces say which moment of the recording each part belongs to. So it stays right when something is cut out or made faster later. A voice over a title card belongs to the card.
- **The microphone has a clock of its own.** About ten times a second the recorder notes which sample is heard at which moment of the video, and `save_take` lays the voice under the picture with these readings.
- It listens as soon as the page is open, and records already while it counts down. So the first sound is never missing, and the pop of a microphone that wakes up is not in it.
- The other sounds are silent while somebody speaks, because the microphone would hear them. With headphones, one can switch them on.
- It sounds as it was recorded, too. The volume of a segment does not change the new voice; it has its own.
- In a video of another program, whose sound is one track, the whole track is silent under a new voice.
- When the editor opens a project, it deletes voices that the video no longer uses. Undo needs them until then.

**Sounds of clicks (C9)** are not recorded: `crates/export/src/clicks.rs` makes them of a few waves. They belong to the look of a video, and music does not. Parts faster than 4× have none.

## Export

- **MP4:** our own FFmpeg with x264, as a separate program. Pictures go to it through a pipe. If one tiny test picture shows that x264 does not start, OpenH264 in Swoomo encodes instead.
- **GIF:** `gifski`.
- Everything is made beside the result and then moved to its place. A cancelled export leaves nothing.
- If the graphics card fails, the export starts again on the processor.
- **The card's own encoder is not used.** On the computer that we measured, it was slower than the processor.

**Videos of other programs (R17)** go into a project as they are, as a second name for the same file if they are on the same disk. FFmpeg reads them, and a list of all their pictures lies beside them. Such a project has no pointer and no clicks, so it has no automatic zooms. While it plays in the editor, the small copy shows whenever FFmpeg cannot keep up, and always where there is no graphics card. More is at the top of `crates/export/src/import.rs`.

## What Linux does not allow, and what Swoomo does instead

Swoomo never assumes what a desktop can do. It asks while it runs, and says in plain words what is missing.

| Area | The limit | What Swoomo does |
| --- | --- | --- |
| Choosing a source (R1, R2) | On Wayland, the desktop shows its own dialog | Uses the [ScreenCast portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ScreenCast.html), and keeps its token, so that the dialog comes only once. Each token works once, so the new one is saved every time |
| Areas (R3) | The portal has no areas | Records the whole screen and crops it |
| Pointer (C1) | Wayland tells an app nothing about it | Asks the portal for the pointer as separate data, or the desktop itself. If neither can say it, the pointer is part of the picture |
| Clicks (Z1) | No portal reports them | A small helper reads mice and touchpads, if the user allows it. Without it, zooms are guessed from where the pointer rests |
| The bar (R9) | A window cannot keep itself out of a recording | The bar hides when it would be in the video. The shortcut, the tray and the notification still stop the recording |
| Place of the bar (R9) | On Wayland, no app can place its window | The window covers the screen, see-through, and takes clicks only on the bar. On KDE, Sway and Hyprland it is a layer above all others (see below) |
| Shortcuts (R13) | They belong to the desktop | Grabs keys on X11, uses the GlobalShortcuts portal, or adds them to GNOME's settings after a click. `swoomo record toggle` works everywhere |
| Reaching X11 | The file of the screen in `/tmp/.X11-unix` can be missing or damaged | Tries the address without a file too. Otherwise, it would take X11 for Wayland |
| Tray (R16) | GNOME shows no tray icons without an extension | The tray is never the only way to stop |
| Computer sound (R7) | Some sound servers record silence while the speakers are muted | A warning in the bar |
| Pictures a second | GNOME 42 on Wayland gives about 38 instead of 60 | Says so. Zooms and the pointer still move at 60. X11 gives 60 |

**Where the pointer comes from**

1. X11: XFixes.
2. GNOME and KDE on Wayland: the portal's Metadata mode, with place and picture beside each frame.
3. New versions of Sway and Hyprland: their portals cannot say it, but the desktops themselves can, through the protocol `ext-image-copy-capture`. Swoomo asks the portal for pictures without a pointer, and `crates/capture/src/portal/pointer.rs` listens beside it. This works for screens. With several of them, Hyprland's portal says the name of the recorded one, and Sway's only where it lies, which Swoomo compares with `xdg-output`. If that fails, it asks the portal a second time, now with the pointer in the picture: a recording never fails because of the pointer.
4. Otherwise, and for single windows there, the pointer is part of the picture. Swoomo says so. Such a recording has no automatic zooms, no pointer styles and no click effects, like a video of another program: `Movie::knows_pointer`. Everything else works.

**The bar as a layer (R9).** KDE, Sway and Hyprland have the "layer shell", which panels and docks use. A layer lies above all windows, also above those in full screen, and tiling desktops leave it alone. winit cannot make one, so `vendor/winit` is a copy that can: `CHANGES.md` there says what is different. `apps/desktop/src/wayland.rs` asks the desktop and decides. The window for choosing an area is one too, because Hyprland would tile it. A layer cannot be minimised, so it leaves the screen instead, and comes back in a new process, as everywhere on Wayland. GNOME has no layers, and keeps the usual window.

**Where clicks come from**

1. X11: XInput2, without any permission.
2. Wayland, if allowed: `swoomo-input`, which uses `libinput`, because only that knows when a tap on a touchpad is a click. It counts the moment when programs get the click, and not when the finger touches.
3. Otherwise there are none, and zooms are guesses. This must always work, because many people will not allow the helper.

**Where pressed shortcuts come from (C10)**, if somebody has switched them on

1. X11: XInput2, without any permission. The recorder throws away at once what is no shortcut.
2. Wayland, if allowed: `swoomo-keys`, which throws it away before anything leaves it.
3. Otherwise none are saved, and a message says so.

- One rule for both is in `crates/keys/src/lib.rs`. A key counts only together with Ctrl, Alt or Super. Shift alone does not count, and neither does AltGr or a key that writes letters on this keyboard: that is typing.
- Keys that are pressed alone need a second switch. Those are only Esc, Enter, Tab, Delete, the arrows and F1 to F12.
- The shortcuts that start, stop and pause Swoomo itself are not saved.
- One shows for 1.5 s of the video at first, and the next one takes its place. The same one again only stays longer.

Which desktops were tested is in [`decisions.md`](decisions.md#cursor-source-by-desktop).

## Permission and privacy

- **Typed characters are never recorded.** The click helper never opens a device that is marked as a keyboard.
- **Shortcuts are saved only after somebody switches that on** (C10). A test types a sentence with a password, and searches for it in all files of the project.
- **On Wayland, reading the keyboard needs `sudo swoomo allow-keys`.** It copies `swoomo-keys` to `/usr/local/lib/swoomo`, where only the administrator can change it, and gives it the group that may read keyboards. The user does not get into that group. Other programs can start the helper too, and then learn shortcuts, but never a letter. `sudo swoomo allow-keys --undo` takes it back, and so does removing the `.deb`.
- The click helper is a program of its own without network, and runs only while recording. It prints the time and the button, and nothing else.
- The rule for it (`packaging/70-swoomo-clicks.rules`) opens mice and touchpads to the user who is logged in. The `.deb` brings it switched off. Never tell people to join the group `input`: that opens every device to every program.
- **Nothing is sent anywhere, with one exception:** once a day at most, Swoomo asks GitHub for the number of the newest version (U9). The question says nothing but `swoomo`. GitHub sees the address of the computer, as with every page. The first page names this before it happens, and it can be switched off there and in the settings. A test reads the question and refuses every other word in it.
- **A report has no names (U10).** `apps/desktop/src/report.rs` makes it, for the window and for `swoomo report`. Before an error is written down at all, `without_names` in `words/reasons.rs` cuts it down to sentences that Swoomo itself knows. Whatever stood in them, and every text that nobody knows, becomes "…". Of a crash, only the place in the source is kept. Microphones and screens are counted, never named. The last 20 errors lie in `errors.json` beside the settings.
- For passwords there is the mask Cover, which leaves nothing. Blurred or coarse letters can sometimes be guessed.

## Installing and updating

Swoomo is one file, an AppImage, for all systems. `packaging/install.sh` puts it into the home folder, without a password. For a file that somebody has downloaded by hand, the first page offers the same (`swoomo install`):

| Place | What |
| --- | --- |
| `~/.local/lib/swoomo/Swoomo.AppImage` | The program, and with `.previous` behind it the version before |
| `~/.local/lib/swoomo/unpacked` | Only where the file cannot start as it is, because FUSE is missing |
| `~/.local/lib/swoomo/swoomo`, `swoomo-app` | Links to what starts. The menu and the shortcuts use them |
| `~/.local/bin` | The same commands for the terminal. Another program with that name stays |
| `~/.local/share` | The entry in the menu, and its icon |
| `~/.config/swoomo/versions.json` | What the last look found, "Later" and "Skip", and the version before |

**What `install.sh` watches out for.** It uses only what every Linux has, in plain `sh`, and looks before it loads anything:

- The download goes where a program can start and where there is room: `/tmp`, `/var/tmp`, or else the home folder. In `/tmp`, some systems let nothing start, or it is small.
- Folders that belong to root, a disk without room, and a home where nothing may start are named, with what helps.
- A broken connection is tried four times. If `curl` cannot do it, `wget` does. A `curl` from a snap may not write files there, so the shell does it.
- On NixOS it says how to start the AppImage. ARM, 32 bits and musl are refused before the download.

**Looking.** Only `swoomo update` speaks with the network (`crates/cli/src/update.rs`). It asks for `latest.json`, which lies beside every release. That file has the newest number, what is new in six languages, and the address, size and SHA-256 of the AppImage. It is signed with an Ed25519 key that only the owner has. The signature is for the exact letters of `latest` in there, so nothing has to be written in one certain way.

**Updating.** The new file is loaded beside the old one, its sum is checked, and it has to start and say its number. Only then it takes the place of the old one, in one move. So nobody ever has half a Swoomo, and what runs goes on with the old file. "Start again now" starts the new one in the same process, and closes the old file. `swoomo update --back` returns to the version before, and then stays quiet about the newer one.

**What it refuses:** a file or an answer that somebody has changed, the key of somebody else, a lower number, and a download that stops early.

**Removing.** `install.sh --remove` or `swoomo install --undo` takes away the shortcuts that Swoomo has added to GNOME, and everything in the table except its last line. Recordings, looks and settings stay.

**How a release is made.** Nobody but the owner can publish one:

1. A tag such as `v0.24.0` starts `.github/workflows/release.yml`. GitHub builds the AppImage and the source archive, and puts them into a draft that only the owner sees. The part that compiles may not change anything at GitHub, and another small part makes the draft.
2. `scripts/release.sh 0.24.0` on the owner's computer loads the draft and compares it with the tag: the number, `install.sh`, every file of the source, and the sums of the archives of other projects. Then it runs the tests of the old systems and of the updates with exactly these files.
3. The owner types the password of the key. The script signs `latest.json`, lets the new Swoomo itself look whether it believes it, and asks before it publishes. A wrong password or a wrong answer is asked for again. If one stops there, the next try with the same files does not repeat the tests.

The key lies in `~/.config/swoomo-release/key.pem`, locked with a password, and on a USB stick. `scripts/release.sh key` makes it, and `scripts/release.sh key FILE` looks whether a copy is right. Its public half is `OWNERS_KEY` in `crates/cli/src/update.rs`. What is new stands in `packaging/news.json`, in six languages.

`.github/workflows/check.yml` runs `scripts/check.sh x11` after every push. `scripts/check.sh` names the tests that need a quiet computer, and leaves them out there. All tools and actions have fixed versions.

- The first installation trusts GitHub and HTTPS. The signature protects every update after that.
- The AppImage may lie anywhere, because only its address in the signed file counts. So the files can move to another server without anybody installing again.
- The certificates are those of the system. Those of CentOS 7 still work with GitHub.
- The window never asks by itself: it starts `swoomo update`, and reads what that writes down. So all windows know the same. The card shows only above an idle bar, never while something is recorded, saved or opened, and it leaves the keyboard where it is. The editor shows nothing, except in Settings › About.
- For tests, `SWOOMO_UPDATE_FROM` and `SWOOMO_UPDATE_KEY` name another place and its key. An empty place means that nobody is asked. Who can set these for a user could replace the programs of that user anyway.

## Old systems

- The programs need only glibc 2.17, as in CentOS 7. libpipewire and libinput are loaded while Swoomo runs. If one is missing, one feature is missing, and a message says so.
- The window uses `wgpu`, and plain OpenGL if that fails. Without a usable graphics card, the processor draws the video.
- Without the portal, Swoomo records through X11.
- `scripts/old-systems.sh` tests both packages on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10, and `scripts/test-update.sh` the updates.

## Feature IDs

Code, tests and commits name features by these IDs. Some numbers are missing: they belong to ideas that are not built. The list says what is there today.

**Recording**

| ID | Feature | What it does |
| --- | --- | --- |
| R1 | Screen | Records one screen, at up to 60 pictures a second |
| R2 | Window | Records one window, and follows its size |
| R3 | Area | Records a part of the screen, pulled or typed in. The last one is remembered |
| R5 | Webcam | Choice of camera, with a live picture before recording |
| R6 | Microphone | Choice of microphone, with a level |
| R7 | Computer sound | A track of its own, with a warning when it would be silent |
| R8 | Countdown | Off, 3, 5 or 10 seconds |
| R9 | Recording bar | At the bottom of the screen, moved only by its handle. While recording it is a small bar with the time, pause, stop and delete |
| R10 | Pause | Stops all tracks together. The gap is not in the video |
| R11 | Rescue after a crash | Offered at the next start |
| R13 | Shortcuts | Start or stop, and pause, from every program. They can be changed |
| R16 | Tray menu | Start, or stop and pause; open; quit |
| R17 | Videos of other programs | Opens MP4, MOV, MKV and WebM in the editor |
| R19 | Unplugged devices | One message. The rest is still recorded |
| R20 | Look of new recordings | That of the last video, the usual one, or a saved one |

**Zooms, pointer and clicks**

| ID | Feature | What it does |
| --- | --- | --- |
| Z1 | Automatic zooms | Made from the clicks. One key hides them and brings them back |
| Z2 | Zoom at one spot | The zoom stays there, and does not follow the mouse |
| Z3 | Zooms by hand | Add, move, stretch, change and delete. At least 0.1 s long |
| Z4 | Zoom at once | Jumps there without a movement |
| Z5 | Magnifying glass | Makes one spot larger. It follows the mouse, or stays at a spot |
| Z6 | Movement of the camera | Focused or Smooth |
| Z7 | Blur by movement | Of the pointer |
| C1 | Pointer drawn anew | Recorded beside the picture |
| C2 | Calm movement | Smooth, Medium, Rapid or Exact |
| C3 | Style and size | Pop, Comic, Classic, Dark, Light, or as recorded |
| C4 | Hide when it rests | After a time that can be chosen |
| C6 | No shaking | Takes out trembling, and shapes that only flicker by |
| C8 | Click effects | Circle, ripple or rings, with colour and size |
| C9 | Sounds of clicks | Soft, Mouse or Drop, with a volume. Off at first |
| C10 | Pressed keys | Shows shortcuts such as Ctrl+S. Off at first. One, or all of a kind, can be hidden |

**Editing**

| ID | Feature | What it does |
| --- | --- | --- |
| E1 | Cuts | Cut at the white line or at all markers. Gaps close by themselves |
| E2 | Speed | From 0.5× to 8× for each segment |
| E6 | Timeline | A row for each kind of thing, small pictures, sound waves, and edges that snap |
| E7 | Steps | Keys and buttons for one second and for one picture |
| E8 | Crop | With the mouse, with numbers, or in a fixed shape |
| E9 | Masks | Blur, Pixels or Cover |
| E10 | Highlight | Makes the rest darker. It can follow the mouse |
| E14 | Undo | Without a limit while the editor is open. Changes are saved by themselves |
| E17 | Choose several | Change or delete them together |
| E18 | Texts | Four styles, all fonts of the computer, movements in and out |
| E19 | Shapes | Arrow, line, box, circle, steps, own pictures, free drawing |
| E20 | Title cards | A text that fills the video while the recording waits |
| E21 | Small copy | Makes jumps in the editor fast. Exports never use it |
| E22 | Marker before and after | Buttons and keys |

**Look**

| ID | Feature | What it does |
| --- | --- | --- |
| L1 | Background | Wallpapers, colours or an own picture; favourites; one by chance |
| L2 | Frame | Margin, corners, edge and shadow |
| L3 | Size of the video | Plain shapes, and those of Twitter, YouTube and Instagram. Shows everything, or fills the video |
| L5 | Camera views | Small box, camera alone, side by side, or none, changing over time |
| L6 | Look of the camera | Place, size, shape, mirror and delay |
| L13 | Looks | Saved under a name, or as a file for someone else |

**Sound and export**

| ID | Feature | What it does |
| --- | --- | --- |
| A1 | Volume | For each sound and each segment, also while it plays |
| A3 | Music | Only your own. It repeats, fades out, and gets quieter while somebody speaks |
| A8 | Speak afterwards | A new voice while the video plays, from the white line or for one part. The old one stays under it |
| X1 | MP4 | 720p, 1080p, 4K or original; 24, 30 or 60 pictures a second; a guess of size and time |
| X2 | GIF | 480p, 720p or 1080p; two qualities; how often it plays |

**The app**

| ID | Feature | What it does |
| --- | --- | --- |
| U1 | Side panel and timeline | Both can be pulled larger. Everything also works with the keyboard |
| U2 | Themes | Light, dark, or like the desktop |
| U3 | Settings | One window for all of them |
| U4 | Small screens | From 720×480 to 4K |
| U5 | Languages | English, German, French, Italian, Russian, Simplified Chinese |
| U6 | Logo | Four wings of a wasp |
| U7 | Versions | One number for the whole app |
| U8 | All projects | A window with cards or a list: search, sort, rename, delete with undo, show in folder |
| U9 | Install and update | One file for all systems, without a password. Swoomo says when there is a new version, updates with one click, and can go back |
| U10 | Report a problem | A text about the computer and the last errors, without names. Somebody reads it, copies it, and pastes it at GitHub. Swoomo sends nothing |

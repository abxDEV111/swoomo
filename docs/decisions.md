# Decisions and measurements

## Phase 1: recording encoder

**Decision (22 December 2026): record with OpenH264, and switch to JPEG when it cannot keep up.** The switch starts a new section, so no frame is lost.

Command: `scripts/encoder-bench.sh 5`, 1080p, on battery, "balanced" power profile. The clips are generated, not captured. Real screens are measured in the recorder checks.

| Content | OpenH264, 4 threads | JPEG, 4 threads |
| --- | --- | --- |
| Typing | 111 fps, 1.09 cores at 60 fps, 1 Mbit/s | 311 fps, 0.77 cores, 198 Mbit/s |
| Scrolling code and a small video | 87 fps, 1.49 cores, 6 Mbit/s | 308 fps, 0.78 cores, 212 Mbit/s |
| Full-screen video | **45 fps**, too slow | 298 fps, 0.80 cores, 196 Mbit/s |

- The target was 72 fps: 60 with 20% to spare. OpenH264 passes on normal desktop content and fails on full-screen video. JPEG passes on everything.
- JPEG files are large: about 1.5 GB a minute when every frame changes. That is why it is second.
- OpenH264 is called directly. Through FFmpeg, the scrolling clip ran at 77 fps and used 4.1 cores flat out. FFmpeg's colour conversion alone used 4.7 cores; the `yuv` crate takes 1 to 2 ms a frame on one core.
- OpenH264's "screen content" mode ran at less than half the speed, so it is off.
- Picture quality at QP 24 is 47.4 to 47.5 dB over 60 frames.
- **The graphics card (VAAPI) is not used for recording.** Its encoder alone reached 70 fps for H.264 and 73 fps for HEVC on battery, with the frames already in its memory. That misses the target, and it would tie recording to a driver. It may still help with 4K screens and export on other PCs, so it is worth another look in Phase 3.
- So the recorder needs no separate encoder process, and no FFmpeg. FFmpeg is only used for export.
- Not measured yet: the same table on mains power, and 4K screens.

Recording files are Matroska, written by `crates/media`. A test cuts a file at the header, the last frames and samples in between, and every whole frame still opens.

**Sound** goes through the pure-Rust `pulseaudio` crate. Both sources measured at once for 25 s: 47,999 samples a second each. Clock readings were within 1.1 ms (microphone) and 5.0 ms (desktop sound) of a steady line. Speakers that were asleep delivered their first sound about 1.8 s late, so recording must open them during the countdown.

## Phase 1: recorder

How a recording is built, and what differs from the approved plan:

- **Sections.** A pause, a new window size or an encoder switch closes the current files and opens new ones. Each section has its own picture and sound files, and `recording.json` lists them. A window must keep its new size for 200 ms first, because some desktops animate through many sizes.
- **Sound is stored as WAV, not FLAC.** A WAV file stays readable when it is cut anywhere, needs no encoder and loses nothing. Microphone and desktop sound together take about 17 MB a minute. Compressing old projects can come later.
- **Encoder switch.** H.264 gives way to JPEG when a picture waits over 50 ms and encoding is slow. It tries H.264 again after 2 s, then after four times as long, up to 160 s.
- **Area recording stores the whole screen** plus the chosen area, so the area can be changed later. The app must say this, because the rest of the screen is on disk too.
- Files are pushed to the disk every 1.5 s, from their own thread. The recorder stops by itself when less than 500 MB is free.

| Check | Result |
| --- | --- |
| Frame rate, X11 | **Pass** on an invisible X server: 22 s at 1080p60 with desktop sound, 0.00% of slots missed, first sound sample at 0 ms. A real X11 session is still to do |
| Clicks, X11 | **Pass** on the invisible X server: within 1.9 ms |
| Window capture, X11 | **Pass** on the invisible X server: covered, moved, resized, minimised, hidden and closed |
| Crash | **Pass** with the made-up screen: 20 kills at random moments, every project opened, 0 ms lost. This covers a crashed program, not a power cut |
| Crash, real screen | **Pass** on GNOME 42 Wayland: 3 recordings killed after 4.1, 5.3 and 6.3 s. All opened, at most 0.02 s lost, no click helper left running |
| Owner's review, Wayland | **Good** (22 December 2026): 24 s with microphone, desktop sound and 5 clicks |
| Owner's review, X11 | **Good** (22 December 2026): 30 s with microphone, desktop sound and 11 clicks, all in H.264. Tearing was asked about and not reported |
| Overload | **Pass**: 4 s of 1080p noise, which H.264 cannot encode in time. 5 to 11 of 240 pictures lost over two switches, 16 once while the PC was busy. The test allows 24 |
| Portal, GNOME 42 Wayland | 5 s with the saved token and no dialog: 216 pictures, 0 lost by the app. 27% of 60 fps slots were empty, within GNOME's own limit |
| No click access | **Pass** on Wayland: 5 s recorded, 221 pictures, 0 lost, and the command says that clicks are missing |
| Click helper | Opened three mice and pointing sticks and one touchpad, and no keyboard |

**Never wait for the disk on the picture thread.** Closing a section used to sync its file there. After heavy content that took 1.7 s, and about 100 pictures were lost at every pause, resize or encoder switch. A test of the encoder switch found it. The disk thread now does all syncing.

GNOME 42 gives no picture times. The app then takes the arrival time minus 23 ms, the delay measured in Phase 0 for shared memory. It only asks for shared memory, so that one number is enough here.

## Phase 1: plain MP4

`swoomo export PROJECT [FILE.mp4]` joins the sections, draws the pointer where it was, mixes the sound and writes H.264 and AAC at 60 fps.

- Our own OpenH264 encoder makes the pictures, with slower and better settings than while recording. Our FFmpeg build runs as a separate program (`swoomo-ffmpeg` in the packages) for AAC and the MP4 file.
- Sound drift is corrected only for sections longer than a minute. In shorter ones, noise in the clock readings would do more harm than the drift.
- A section with another size, such as a resized window, is fitted into the first section's size with black bars.

| Check | Result |
| --- | --- |
| Pauses | **Pass**: three sections joined, every output frame shows the right picture, 0 shown twice |
| Pointer | **Pass**: at most 0.10 px from its true position in 116 frames (limit 2 px) |
| Flash and beep | **Pass** with a made-up sound card running 1000 ppm fast: within 0.1 ms over 150 s. A 20 s section, left uncorrected on purpose, was at most 8.1 ms off |
| Resampling | Largest error 4.1 of 10,000 on a 1 kHz tone |
| Players | **Pass**: Chrome 159, Firefox 162 and VLC play it. The browsers also seek |
| Speed | 20 s of 1080p60 in 14.0 s on battery, 251 MB of memory |

**30-minute sync test: pass** (22 December 2026). Command: `scripts/sync-test.sh 1800`, on an invisible screen with a silent sound server. All 900 flashes and beeps were found. The flash came 5.9 ms after the beep at the start and at the end, and never more than 22.5 ms (limit 40). 0 pictures lost, and the video exported in 12 min 46 s.

The silent sound server ran at exactly 48,000.0 samples a second, so this shows that no error builds up in Swoomo. It does not test real drift. That is covered by the made-up 1000 ppm sound card above, and still needs one 30-minute run with real speakers before the public beta.

## Phase 1: the app

`swoomo-app` is the window: a floating bar that shrinks to a timer. It starts `swoomo record --armed` as a separate process and controls it through the private socket, so the recording does not depend on the window.

- One thread holds the whole state. The window only draws it, because Wayland stops drawing covered windows.
- When a screen or an area on a single monitor is recorded, the bar minimises itself first. It comes back when the recording ends. On Wayland, an app cannot bring back a minimised window, so the app starts itself again for a new one.
- Shortcuts are key grabs on X11. On Wayland they use the desktop's shortcut portal, or GNOME's own keyboard settings after a click on "Add them to GNOME". Every other desktop can run `swoomo record toggle`.
- The tray icon and notifications talk to the desktop directly over D-Bus. No GTK is needed.
- Closing the window during a recording only hides it.

Checked on an invisible X11 screen (`scripts/x11-box.sh`), with real clicks and keys and a picture after each step:

| Check | Result |
| --- | --- |
| Setup page, countdown, screen, area, window, pause, stop by shortcut, Save MP4, Delete | **Pass** |
| App killed during a recording | **Pass**: the recording went on, and the reopened app showed its timer |
| Recorder killed | **Pass**: the app recovered the recording by itself |
| Both killed | **Pass**: the next start offered to recover it |
| Window closed with Alt+F4 during a recording | **Pass**: hidden, the recording went on, a second start brought it back |
| Recorded window closed | **Pass**: saved, with an explanation |
| Folder without write permission | **Pass**: the reason is shown, and nothing else breaks |
| CPU of the hidden app during a recording | 1.3% of one core, 109 MB of memory |

This found one real bug: without PulseAudio's cookie file, sound failed with "Protocol error". New user accounts and containers can lack that file. The app now sends an empty cookie, as PulseAudio's own programs do.

Not tested yet: the shortcut portal (this desktop has none), and the finished app on a real Wayland session. Two monitors were tested later, with the new bar in Phase 2.

## Phase 1: packages and old systems

`scripts/package.sh` builds a 17 MB AppImage and a 13 MB `.deb`. No program in them needs more than glibc 2.17.

- Both hold four programs: `swoomo-app`, `swoomo`, `swoomo-input` and `swoomo-ffmpeg`.
- The click helper is linked against a stand-in library that lists only functions of libinput 1.7 or older. It uses the system's own libinput when it starts.
- The `.deb` carries the click permission rule in `/usr/share/swoomo`, where it does nothing. Removing the package also removes the rule if the user had turned it on.
- The AppImage holds a newer libxcb, used only where the system's own lacks a function the window needs (Ubuntu 16.04). The `.deb` asks for libxcb 1.13 or newer, so it cannot be installed there.
- An AppImage's files disappear when its last program ends. A recorder keeps them alive: with the app killed, the recording went on for 12 more seconds and was saved.

`scripts/old-systems.sh` installs the packages in containers with a virtual screen, software graphics and a silent sound server. It opens the app, records 6 s of screen and sound, saves an MP4, then starts and stops another recording through the app.

| System | Package | Window | Recording and MP4 | Click helper |
| --- | --- | --- | --- | --- |
| CentOS 7 | AppImage | **Pass** | **Pass** | Starts |
| Ubuntu 16.04 | AppImage | **Pass** | **Pass** | Fails: its libinput is too old. Only Wayland needs the helper |
| Ubuntu 18.04 | `.deb` | **Pass** | **Pass** | Starts |
| Debian 10 | `.deb` | **Pass** | **Pass** | Starts |

These are containers, not real old PCs, and the picture there stood still. Frame rates on old systems are unknown.

CentOS 7 needed one fix: its X11 library crashes when a window that cannot be resized is created with plain OpenGL. The app now sets that a moment after the window opens.

## Phase 2: drawing and export speed

**Decision (22 December 2026): the graphics card draws through `wgpu`, and the processor draws the same picture where there is no usable card.** Our own OpenH264 encoder stays. This replaces the "simpler OpenGL path" in the plan: one fallback now covers the preview, the export and the old systems.

Command: `scripts/export-speed.sh`. 1080p60 with a frame, a moving pointer and a camera that moves half of the time. Every recorded picture differs from the last one, which is the hardest case. On mains power, "balanced" profile, with nothing else running. The first two rows are the best runs, on a rested laptop.

| Content | With the card | Without a card |
| --- | --- | --- |
| Typing, 1 minute | **Pass**: 50.2 s, 72 fps | 42 fps, measured over 20 s |
| Scrolling code and a small video, 1 minute | **Pass**: 54.1 s, 67 fps | 33 fps, measured over 20 s |
| Full-screen video, 20 s | **Too slow**: 57 s, 21 fps | 19 fps |
| Four real recordings, 97 s together | 80 s | not measured |

- **It only holds for the first minutes.** Three exports of a minute, straight after each other: 55.2 s (scrolling), 64.4 s (typing) and 87.5 s (scrolling again, 41 fps). Under a long load this laptop lowers its clock from 2.1 to about 1.6 GHz at only 55 to 65 °C, so its power limit decides and not the heat. A long export of busy content therefore takes up to 1.5 times its length. Battery power is not measured yet.
- Full-screen video takes about three times its length. Reading the recording back alone takes 47 of the 48 ms a frame, on one thread.
- **Pictures stay in the video's own format (YUV) from the recording to the encoder.** Converting to BGRx and back, and copying the larger pictures, took about 14 ms a frame. Without that, typing went from 59 to 77 fps.
- **The card's own encoder (VAAPI) is not used here.** Alone, with pictures already on the card, it reached 64 fps, so it cannot do better than that. In the whole export it reached 43 fps for typing, against 59 for OpenH264 measured the same way before the change to YUV. After the change, both were at 35 to 44 fps for scrolling code on a warm laptop. Other cards are for Phase 3.
- Tried and dropped, because they gained nothing: several parts of the video at once, OpenH264's faster settings, and its AVX2 code, which the Rust package leaves out (about 4%).

| Check | Result |
| --- | --- |
| Both ways of drawing | **Pass**: 59.6 to 66.0 dB, and 47.6 dB or better after the change to YUV (limit 45). Zoomed, cropped, with inset and with a large pointer |
| Old systems, without a card | **Pass** on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10: same pictures, 31 fps for scrolling code |

## Phase 2: zooms and the finished video

`crates/motion` turns clicks into zooms, a camera path and a smooth pointer path. `Movie` and `Look` in `crates/export` work out the scene for any moment. The preview asks the same code.

- **The pointer is smoothed by averaging, not with a spring** as planned. A spring always lags behind; an average of the time before and after does not. Around each click the path bends back to the recorded one.
- Clicks that stop the recording are ignored: any in the last second, and one shortly before it close by, which opened the menu. The owner's recordings show exactly this.
- Clicks less than 1.2 s apart share one zoom even when they lie far apart, if 1.25× can show both. Otherwise the camera would rush.
- `project.json` stores whether zooms are on, not the list. The same clicks always give the same zooms. The list comes with editing single zooms in Phase 3.
- `swoomo export --plain` uses the same drawing code with everything switched off.
- If the card fails during an export, the export starts again on the processor. `SWOOMO_NO_GPU=1` forces that. The failure itself is not tested yet.
- Unfinished files are now in the hidden `.cache` folder of the project, so GNOME's file search leaves them alone.

| Check | Result |
| --- | --- |
| Pointer at clicks | **Pass**: at most 1.5 px off in the finished 1080p60 file and 1.0 px at 720p30, zoomed and smoothed. 2.0 px without a card (limit 2) |
| Camera | **Pass**: never outside the canvas, no overshoot, and there when the click lands |
| Trim | **Pass**: exact to the frame across a pause, with the beep within 10 ms of its flash |
| Sizes | **Pass**: 720p at 24 fps, 4K at 30 fps and the recording's own size, from a tall window with odd sizes |

Found on the way: the recorder kept two pictures 1 ns apart when the first ones arrived together, but the file stores steps of 0.1 ms, so both had the same time. They are now one step apart. The test failed in 6 of 30 runs before, and in 0 of 40 after.

## Phase 2: cursors

Owner request, 22 December 2026: illustrated cursors that follow the real pointer, for example a caret over text and arrows at a window's edge. This is C3, moved here from Phase 3.

- A recording holds only pictures of the pointer. `crates/cursors` compares them with the cursor themes on the computer and learns 23 shapes. The recorder does this when a recording ends and saves `cursors/shapes.json`. Older recordings are looked up when they are opened.
- The pointers built into every X server are in no theme. Their outlines come from the X.Org font `cursor`, whose licence reads "These glyphs are unencumbered".
- Five styles are drawn as vectors, sharp at any zoom: Pop (the default), Comic, Classic, Dark and Light. All are our own drawings. "Original" shows the recorded pictures.
- A pointer that no theme knows, such as a brush in a drawing app, stays as it was recorded.
- A shape that lasts under 0.1 s is left out (C6), so crossing an edge does not flicker. Illustrated pointers dip a little with each click.

| Check | Result |
| --- | --- |
| Shapes in the owner's four recordings | **Pass**: all 98 pictures were recognised, on X11 and Wayland |
| Arrow, resize arrows and caret in a new recording | **Pass**: each shows while the real pointer has that shape |

Only the themes on this laptop were tried. Themes of other desktops need a look in Phase 3.

## Phase 2: the editor

`swoomo-app --edit PROJECT` is a process of its own. It opens when a recording ends and from the tray. The bar minimises itself then. The small card still shows when something went wrong, and for recovered recordings.

- **The window draws with the same code as the export**, on the window's own graphics device, so nothing is copied back. Without a card the processor draws, at most 960 pixels wide.
- **Sound sets the pace.** The sound server says which sample is heard, and the picture for that moment is asked for early enough. The editor measures how early that must be.
- **The recording is now scaled in two steps**, across and then down: 18 reads a pixel instead of 81. The card starts at its lowest speed and takes seconds to speed up, so playing began at about 40 pictures a second before.
- **Jumps show the nearest full picture at once**, and the exact one when it is read. Only every 2 seconds is a picture stored whole.

| Check | Result |
| --- | --- |
| Window and export | **Pass**: the same bytes, in a test on this card |
| Drawing speed at 1280×720 | 121 to 123 pictures a second, without a window (limit 50). It was 48 to 50 before the two steps |
| After a jump | First picture in 16 ms, exact one in 240 to 400 ms (median), 1 s at worst |
| New settings | At most 1 ms, and about 25 ms to redraw the pointers |
| Sound clock | **Pass**: 0.6 ms from the sound that really came out |
| Sound and picture in the window | 38.5 ms (median, limit 40), but 88.5 ms at worst. Measured without a card, at 27 pictures a second, with a recorder beside it. **To be measured on a real screen** |
| Trim | **Pass**: both ends dragged with a mouse, and the exported file has that length |
| Killing the editor | **Pass**: after `kill -9`, the last change was in `project.json`. Changes are saved 0.3 s after the last one |
| Estimate | 1.2 MB guessed, 1.14 MB written, for one 5 s video |
| Old systems | **Pass** on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10, without a card: the editor opens, plays and the export works. 11 to 22 pictures a second, while the recorder films it and all four run at once |
| AppImage | **Pass**: the editor goes on when the bar that opened it is closed |
| Players | **Pass**: Chrome, Firefox 162 and VLC on this laptop, with sound in both browsers. **A phone is still to be tried** |

Export speed after the change to two steps is not known yet: a browser tab kept two processor cores busy during the measurement (59 fps for typing, 42 for scrolling). The processor-only way, whose code did not change, was slower than before too.

## Phase 2: the recording bar

Owner request, 22 December 2026: pressing the bar anywhere must not move it, it belongs at the bottom of the screen, and its design should be much better. The owner chose a slim row with names, pointing at a window before pressing Record, and solid dark. Also a choice of countdowns, recent recordings, live levels, and the shortcut on the Record button.

- **The bar's window never changes while it is in use.** Lists, settings and messages get a window of their own above it, or below it when there is no room above. The bar is 898 by 52 points, wider than the 800 in the plan, because of the names.
- **Only the six dots move it.** Its place is remembered, and a double click on the dots brings it back. It always stays in the free part of a screen, and while another screen is recorded, out of that one.
- **The bar follows the pointer itself** instead of leaving that to the desktop. The desktop never tells an app that the button went up, so every second pull did nothing, and with a graphics card the bar trailed 8 to 13 pixels behind. A small thread now moves the window without waiting for new pictures. Only desktops that show a small floating window on Wayland still do the moving.
- **A quick pull also counts when pictures are slow.** Without a graphics card, the press and the first movement can arrive together, with the pointer already off the dots. 11 of 40 such pulls failed before, 0 of 60 after.
- **Any click elsewhere closes a list.** GNOME leaves the keyboard with the list after a click on an empty desktop, so on X11 the bar listens for mouse buttons while a list is open. Never for keys.
- **GNOME on Wayland puts every new window in the top left corner.** There, the bar's window covers the whole screen, see-through, and takes clicks only on the bar. The limits: it cannot stay above other windows, and the dots cannot take it to another screen. Desktops with the layer shell (KDE, Sway, Hyprland) show a small floating window until Phase 3.
- **Levels come from the sound server's own peak mode**, about 12 a second, and both meters share one new picture. Without a graphics card the bar has no soft shadow.
- **The meters listen until the recorder does.** They used to stop first. With the silent test speaker, up to 1.4 s of sound was then missing at the start of a recording.
- The text is in Inter (SIL Open Font License). The licence is in both packages.

Checked on invisible desktops with real clicks and keys, and a picture after each step: `scripts/x11-box.sh` (also with two screens: `SCREENS=2`), `scripts/wayland-box.sh` with GNOME's window manager, and `scripts/gnome-box.sh`, which is GNOME's window manager on X11 with this laptop's graphics card. `scripts/test-bar.sh` repeats the main ones in a minute.

| Check | Result |
| --- | --- |
| Pull the bar at 48 places beside the dots | **Pass**: it never moved |
| Pull the dots like a hand, six times in a row | **Pass**: 0 pixels off each time. It moves 66 times a second and is 9 pixels behind in the middle of a pull at about 1100 pixels a second |
| Pull past an edge, across two screens, and while recording | **Pass**: it stays on the screens, and out of the recorded one |
| Place | **Pass**: bottom middle to the pixel, above a 48-pixel dock, on one and two screens, at normal and double size, and on GNOME's Wayland |
| Remembered place | **Pass**: the same after a restart, and home again after a double click or when that screen is gone |
| Opening lists and settings | **Pass**: the bar's window kept its place and size, and no panel left the screen |
| Pointing at a window | **Pass**: 1002×667 pixels lit, 1002×667 recorded. With two screens, each is covered by its own window |
| Old settings file | **Pass**: every value kept |
| Choose, record, pause, stop | **Pass** with the mouse, with the shortcut alone and with the keyboard alone |
| Readable | **Pass**: contrast 5.3 to 1 or better (limit 4.5), buttons 36 px high (limit 32) |
| Sound from the first moment | **Pass**: both tracks begin with the video, while the bar's meters were listening |
| Clicks beside the bar, on Wayland | **Pass**: they reach the window behind |
| Cost, without a graphics card, 30 s each | **Pass**: 12.6% and 13.0% of one core with moving levels (old bar 15.9% and 16.1%), 1.6% in silence (old bar 16.0%) |
| Old systems | **Pass** on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10, without a card or see-through windows |
| GNOME's window manager on X11, with the graphics card | **Pass** after one more fix: a list that became smaller stayed 111 pixels too high. The open bar takes 3.3% of one core with moving levels and 1.0% in silence |

Not tested: a real Wayland session, KDE, and how the bar feels on the owner's own screen.

## Phase 3, part 1: the editor's tools

Segments (E1, E2), timeline (E6), crop (E8), undo (E14), markers, click effects, and the pointer's blur (the first part of Z7), shake removal and hiding.

- **Two kinds of time.** Zooms, clicks and markers are stored in recording time, which never changes. The camera, the pointer and playback run in video time, after cuts and speeds. `Cuts` in `crates/project/src/cuts.rs` is the only place that turns one into the other.
- **Undo keeps earlier copies of the settings.** The plan wanted a command and its reverse for each change. Copies are small, give the same result, and cannot go wrong for one single command. The list lasts while the editor is open.
- **The pointer has its own path in each segment**, so at a cut it jumps and does not slide.
- **Faster and slower sound keeps its pitch** (our own WSOLA, no library). Faster than 4×, a segment is silent. Each join fades for 4 ms.
- **`project.json` is version 2.** A version 1 trim becomes one segment, and the old cursor name opens as Classic.
- Blur for zooms (the rest of Z7) comes later, and only if the owner asks. It costs much more drawing time.

| Check | Result |
| --- | --- |
| Undo | **Pass**: 1,000 random changes undone and redone, each state equal |
| Sound and picture in the export | **Pass**: at most 9.9 ms apart after 20 cuts at 0.5× to 4× (limit 40). Pictures are exact |
| Crop | **Pass**: a magenta edge is at most 9 of 255 in the file (limit 12), also during zooms |
| Pointer at clicks | **Pass**: under 0.05 px off as calculated, 2.0 px measured in the 1080p60 file (limit 2) |
| Both ways of drawing | **Pass**: tests with effects, blur and fading (limit 45 dB) |
| Old projects | **Pass**: copies of two recordings from Phase 2 open, and export with the same length |
| Long recording | **Pass** with the card: 30 minutes with 60 cuts and 131 zooms plays at 58 to 60 pictures a second while the timeline zooms and scrolls. During ten cuts a second it drops to 24 to 32. New settings take 52 ms, opening 0.13 s |
| Used like a person | **Pass**: `scripts/test-editor.sh`, 27 checks on each of two desktops |
| Export speed | **Pass**: 88 fps for typing, 67 fps for scrolling. Measured over 30 s and not a minute as before |
| Sound and picture in the window, without a card | **Pass**: the editor adds at most 28 ms (limit 40), with cuts and at 2× and 0.75× |
| Sound and picture in the window, with the card | **Not passed**: the picture is 52 to 90 ms late on `gnome-box.sh`. It is late there without cuts too, also without a picture queue. That desktop runs inside another one, so this may be its own delay. **To be measured on a real screen** |
| Old systems | **Pass** on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10: install, record, open the editor, play |
| All checks | **Pass**: `scripts/check.sh x11`, 127 tests, and `scripts/test-bar.sh` |

`scripts/editor-sync.sh` used to blame the editor for the delay that its test recording already had. It now takes that away. The editor also plans for the one frame that a desktop needs to put its windows together.

## Phase 3, part 2: x264 and the camera

The new licence, x264 for exports, recording a camera (R5, R19), its views (L5, without the cutout) and its look (L6).

- **Swoomo is `AGPL-3.0-or-later` since 23 December 2026**, because x264 is GPL. Nothing was published before. `scripts/package.sh` also makes an archive with our source and that of FFmpeg, x264 and OpenH264. x264 does not remove patent fees.
- **Exports use x264, with its preset `superfast`.** Raw pictures go through a pipe to our own FFmpeg, which adds the sound and writes the MP4. `veryfast` makes files another 21 to 33% smaller for about 0.5 dB less, but is slower: on battery 53 pictures a second for typing and 50 for scrolling, against 55 and 53.
- **OpenH264 still records, and exports where x264 does not start.** One tiny picture tests that before each export. `SWOOMO_NO_X264=1` forces OpenH264. A busy recording with a camera came out whole that way, at 44 pictures a second on battery.
- **The camera's own JPEG pictures are saved unchanged**, in one file per section. `crates/camera` talks to the kernel directly (V4L2), without a library, and picks the largest smooth size up to full HD. Cameras without JPEG get theirs made by us. The kernel's times are used if they are on our clock. If not, the difference is measured.
- **A missing, busy or unplugged camera costs only the camera.** One message says why, and the rest is recorded. A busy camera gets 1.5 s to become free.
- **Views are stored in recording time**, like zooms. A change takes 0.5 s and ends at the chosen moment, so the new view is already there when the white line stands on it. `project.json` became version 3 and `recording.json` version 2. Older ones still open.
- **Zooms never move the camera.** The small box only shrinks, to 72% at 2× and closer, and this can be switched off. In the side-by-side and camera-only views, a zoom stays inside the screen's card.
- **The nearest camera picture shows, not the last one before.** With the last one, the camera came up to 41.5 ms after the sound (limit 40).
- **Tests use a made-up camera**, `SWOOMO_FAKE_CAMERA=1`. `unplug:60` pulls its plug after 60 pictures, and `flash:FILE` makes it white at the times in a file. All box scripts set it, because programs in there can reach the laptop's camera. **That real one has not been opened yet.**
- **A slow disk no longer costs pictures.** While another program writes a lot, Linux can hold up our writing for 0.8 s, because we push the files to the disk every 1.5 s. The recorder waited for that and lost pictures. Now a thread of its own writes all files, and up to 200 MB wait in memory. If even that is full, the camera gives up first, then the screen.
- **No file gets larger than 3.9 GB**, because many USB sticks hold nothing over 4 GB. A new section starts before that, without a gap.
- **The camera is on only while someone can see its picture.** It goes off when the bar is minimised or covered, and stays off while the editor is open, until the bar is used again. Wayland never says that a window is minimised. It only stops drawing it, so the camera goes off after 2 s without drawing.
- **No warning hides another.** Above the small bar they take turns, the newest first. The finished panel lists all. Missing clicks no longer count as a problem at the end, so on Wayland the editor now opens there too, and says that its zooms are guesses.
- **On Wayland, opening Swoomo again now always shows the bar.** Apps there cannot bring back a minimised window, so Swoomo restarts itself and keeps its message.
- **Cameras that need Intel's own software are not offered** (IPU6, in many newer laptops). To Linux they look like loose parts, not like a camera. They may work through a relay such as `v4l2loopback`. This is from general knowledge, not tested.
- **The editor plans for the queue.** Finished pictures wait for the screen in a queue of the graphics card. The editor now asks for a queue of one picture and not two, which took 24 ms away and kept 60 pictures a second. It asks for each picture two frames earlier for the rest. No program can ask how long the queue is, so this number is measured, on one card.
- **The bar listens as soon as someone uses it.** It waited for "Get started" on the welcome page, and one can use the whole bar without pressing that. The owner's meters stood still for that reason. Now whatever closes the page counts as having seen it. A meter that hears nothing for 4 s connects again.
- **Microphones pop when they wake up.** The owner's is at full volume for 0.3 s and fades within 1 s, in each of four tries. The meter ignores that first second, or it would say "Too loud" each time. Because the bar now keeps the microphone awake, the pop is over before a recording starts.
- **After a restart on Wayland, Swoomo waits for the recorder's last word.** Without that it sometimes said "This recording was interrupted" about a good one, and did not open the editor. It happened in 14 of 19 runs with three desktops at once, and in 0 of 6 since.
- **Muted speakers make silent recordings** on the owner's PC (PulseAudio 15, speakers muted at 0%): the desktop sound was recorded as zeros. Not tested: muted at another volume, and PipeWire. Swoomo does not say so yet. (Done in step 10, with PipeWire measured.)
- **A busy graphics card is not a broken one.** With four test desktops starting at once, the window once waited over 4 s for the card, and the editor drew its preview without the card from then on. Now it keeps the card. It did not happen again in three runs before this change, so the change itself is untested.

**The camera's strip, second design (L5, L6).** The owner could not cut the first one, and answered eight questions on 23 December 2026:

- The strip is cut on its own: the scissors cut the strip under the mouse, and C cuts the one that was clicked last. An orange mark at its left side shows which one that is.
- Each part has its own view, place, size and shape, and side by side its own side and width (15 to 60%). "Use for all parts" copies all of that, but not the view.
- A click on a part opens the four views right above it. The settings and the keys 1 to 4 change the same part: the chosen one, or the one under the white line.
- Delete hides the camera there. "Remove cut" gives a part's time to the one before.
- Each part glides in, or comes at once. After a cut in the video, and where the camera was off, it always glides.
- Two parts that look the same stay two. The first design made one of them, so a plain cut was impossible.
- `project.json` is now version 4. In older files, every part gets the look that the whole video had.

| Check | Result |
| --- | --- |
| x264, picture | **Pass**: smaller files that look better. Typing: 16.0 Mbit/s and 28.9 dB, against 19.7 and 27.6 with OpenH264. Scrolling: 27.3 and 27.1, against 31.3 and 26.4. The dB are SSIM against the pictures before encoding, with `-crf 14`. High uses 15, which was not compared |
| x264, speed | **Not passed** on mains. Two runs in opposite order gave 79 and 70 pictures a second for typing, against 81 and 78 with OpenH264 (2% and 10% slower). Scrolling gave 75 and 58, against 79 and 58 (5% and 0% slower). Files were 21 to 28% smaller. On battery, with `-crf 16`, they were at most 1 picture a second apart: 55 against 55, and 53 against 54. **The owner chose x264** on 23 December 2026 |
| Licences | **Pass**: `cargo deny check licenses` reports `licenses ok`. Both packages contain the texts of the AGPL, GPL, LGPL, x264, OpenH264, the typeface and all 262 Rust packages (12 bring none of their own, so the standard text stands there). The AppImage also has libxcb's |
| Lips and voice | **Pass**: −16.1 to 17.2 ms apart in 30 s with 15 flashes, and −10.6 to 22.7 ms in an earlier run (limit 40). The screen: 10.5 ms. Command: `CAMERA=1 scripts/sync-test.sh 30` |
| Camera cost | **Pass**: 0 pictures lost and 0.00% missed on a busy 1080p60 screen, as without a camera (limit 1%). 20 s on mains, with the made-up camera at 1280×720 |
| Flooded disk | Another program wrote 3 GB again and again during 12 s of a busy screen with a camera. **Before**: 123 of 842 pictures lost. **After**, in 16 runs: 0 to 20 lost. Of the 60 pictures a second, 0.42% were missing in the middle run and 7.35% in the worst (limit 1% without such a program). The camera lost none in the six runs where it was counted. In the ten runs where that was measured, none of the threads that must be quick waited for the disk while recording. The rest is a full processor: 86% busy at one gap, with ten programs waiting. Earlier runs do not count: there, the program that draws the moving picture waited for the disk itself |
| Unplugged camera | **Pass** in the app, on X11 (two desktops) and Wayland: the rest is saved, all 95 pictures until then are kept, and one message appears |
| Views | **Pass**: preview and finished file match in all four, also during every change. 134 of 330 pictures compared, with and without the card, at least 38.2 dB (limit 30, because the file is compressed). Card and processor draw the same in six cases with a camera (limit 45) |
| Speed with a camera | Export on mains, 20 s of a busy screen: 67 pictures a second with only the screen, 63 with the small box, 68 side by side, 58 with only the camera. Preview at 1280×720 on battery, in the same order and before both files were read at the same time: 178, 163, 142 and 117 |
| Used like a person | **Pass**: `scripts/test-editor.sh`, 27 checks of the tools and 14 of the camera on each of two desktops, 82 in all |
| Recording bar | **Pass**: `scripts/test-bar.sh`, 53 steps on each X11 desktop and 9 on Wayland |
| Old systems | **Pass** on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10: both packages open, record screen, sound and a made-up camera, export and edit. Command: `scripts/old-systems.sh` |
| All checks | **Pass**: `scripts/check.sh x11` reports 160 passed, 0 failed, 5 skipped, and PASS for lints, licences and X11. The 5 need a screen or play a tone: the X11 part runs them |
| Real screen and speakers | **Pass**: picture and sound 4.9 to 21.6 ms apart in 40 s with 20 flashes (limit 40). Command: `scripts/real-test.sh`, with the owner's yes |
| Real camera, recording | **Pass**: 1,205 pictures in 40 s, about 30 a second, none missed |
| Real camera, against the screen | **Pass**: 24.0 and 23.1 ms after the screen, each from half of 19 flashes (limit 40). The room gets only about 0.6 of 255 brighter, so `scripts/camera-delay.py` looks at the spots that react, and says so when it cannot tell. `--test` tries it with made-up flashes |
| Sound and picture in the editor, real screen | **Pass**: the editor adds 0.2 to 16.0 ms with cuts, at 2× and 0.75× (limit 40). It was 41 to 80 before "The editor plans for the queue". 4 of 5 beeps had a flash to compare with |

## Phase 3, part 3: zooms by hand

Step 1 of 4: changing, adding, moving and deleting zooms (Z2, Z3, Z4). The owner decided on 23 December 2026 that automatic zooms are only a start: after a change by hand, everything stays as it is.

- **The file holds no zooms until the first change.** Then the automatic list is copied into `project.json` (version 5), and "Make zooms again" throws the copy away. Until then, new rules for automatic zooms also reach old recordings.
- **Each zoom remembers whether its ends were set by hand.** Those keep exactly their two moments. The others still belong to their clicks: after a cut, they keep their usual time to get there and to stay.
- **Nothing else moves.** Where two automatic zooms touch, the end of one depends on the other. So before one changes, the ends of its neighbours are written down as they are.
- **The spot is saved as a place in the recorded picture**, before any crop. The crop and the frame can change without moving it.
- **A moved zoom looks for the mouse again.** The old spot belonged to another moment.
- **While someone chooses the spot, the picture shows everything**, with a frame around what the zoom will show. Clicking beside the frame moves it there, and its corners change the size.
- **"At once" jumps at its exact moment.** The camera's path has 240 steps a second and is smooth between them, which gave a half-zoomed picture. Now a jump is kept with its own time.
- Not built: copying, disabling and choosing several at once, all from the plan's Z3. Nobody has asked for them.

| Check | Result |
| --- | --- |
| Start and end | **Pass**: every one of 1,008 zoomed pictures shows what was chosen, and every other one shows everything. With and without cuts, speeds, a crop and a camera beside it |
| Cuts | **Pass**: 500 random sets of cuts and speeds. Ends set by hand are at most 1 ns off |
| Nothing else moves | **Pass**: 900 random pulls and as many deletions, all other zooms at most 20 ns off |
| Untouched recording | **Pass**: the exported file is the same, byte for byte, as from the version before |
| Stays at a spot | **Pass**: under 0.05 px of movement while the mouse runs from side to side |
| At once | **Pass**: exactly one picture, at 24, 30, 60 and 1,000 a second |
| Undo | **Pass**: 1,000 random changes, now with zooms |
| Used like a person | **Pass**: `scripts/test-editor.sh`, now 57 checks on each of two desktops, 114 in all. 16 of them are about zooms |
| Speed | **Pass**: three exports each, in turns, of the same 10 s: 6.2, 8.0 and 7.3 s, against 6.3, 7.5 and 7.0 s before. The drawing did not change, so `scripts/export-speed.sh` was not run |
| Old projects | **Pass**: all ten recordings of the owner open and have the same zooms as before |
| All checks | **Pass**: `scripts/check.sh x11` reports 169 passed, 0 failed, 5 skipped, and PASS for lints, licences and X11 |

## Phase 3: the new order and the small copy

On 23 December 2026 the owner put new things before the remaining steps of part 3: ten steps, and a look that they approved.

**Jumping to a far moment is slow because a recording has a whole picture only every 2 seconds.** Everything in between must be decoded first. The owner suggested a small copy, as Blender makes them, so I measured different ones. Two 1080p recordings of the owner, 28.8 s with 900 pictures and 29.8 s with 619; only numbers were looked at. One thread, H.264 by OpenH264.

| Copy | Making a picture | Space for a minute | Jump, middle and worst |
| --- | --- | --- | --- |
| None, as today | | 7 / 12 MB, the recording itself | 247 and 604 ms / 232 and 468 ms |
| Full size, all whole, quality 26 | 20.5 / 18.8 ms | 283 / 141 MB | 14.9 and 23.2 / 11.1 and 18.2 ms |
| Full size, all whole, quality 32 | 19.7 / 16.7 ms | 183 / 93 MB | 12.9 and 20.5 / 9.2 and 14.6 ms |
| Full size, every 6th whole | 9.2 / 8.4 ms | 50 / 31 MB | 23.7 and 38.8 / 20.8 and 43.6 ms |
| Full size, every 15th whole | 8.1 / 7.4 ms | 23 / 17 MB | 43.0 and 76.9 / 36.2 and 85.6 ms |
| Half size, all whole, quality 24 | 6.9 / 5.7 ms | 113 / 57 MB | 4.6 and 6.2 / 3.3 and 5.2 ms |
| **Half size, every 6th whole, quality 24** | **3.6 / 3.1 ms** | **20 / 13 MB** | **6.4 and 12.0 / 4.9 and 13.2 ms** |
| Full size, JPEG | 9.7 ms | 466 MB | 7.7 and 14.7 ms |
| Half size, JPEG | 3.9 ms | 185 MB | 2.2 and 2.8 ms |

- **Chosen at first: half size, every 6th picture whole.** Step 3 changed this, see there. It is about 40 times faster than today, and hardly larger than the recording.
- Decoding the recording adds 3.8 to 4.4 ms for each picture. So a minute at 60 pictures a second takes about 27 s of one processor core.
- Showing the nearest picture first already takes only 10.5 and 26 ms today, and playing reaches 236 and 133 pictures a second. The copy helps the exact picture after a jump, and pulling the white line.
- 4K recordings are not measured yet.

**The light theme needs two darker colours than in the approved picture.** White on the orange `#ed5f27` has a contrast of 3.4 to 1, and the grey `#6a707d` on the ground 4.2. Text needs 4.5. `#c9470f` gives 4.8 and `#5f6571` 4.9.

## Phase 3, step 1 of 10: small helpers

One key for all automatic zooms (Z1), jump buttons (E7), cutting at markers (E1) and choosing several things (E17).

- **Every zoom knows whether it is automatic** (`auto` in `project.json`, version 6). The switch hides only those, and the same ones come back. A change by hand makes a zoom one's own, so it always stays. Version 5 did not write this down. There, a zoom counts as automatic if its ends were never set by hand, it follows the mouse and does not jump.
- **One's own zoom comes first** where an automatic one would show too. Of the automatic one, the part before it stays, or else the part after it, if that is at least half a second. Less would only flicker.
- **Cutting at markers counts in the recording**, so it is exact also in fast and slow segments. Like `C`, it cuts the strip that was clicked last.
- **A box begins in a free place between the strips.** On the ruler, the segments and the camera's strip, pulling still moves the white line. With Ctrl or Shift, a box begins anywhere.
- **All or nothing:** if no segment would be left, nothing goes at all, and a message says why.
- **A button does what its key does**, through the same code.
- **The list of keys is half as high as the window** and scrolls (owner, 23 December 2026).
- **Tests find controls by name now.** With `SWOOMO_PLACES`, the editor writes down what a screen reader would get. The new buttons had moved the old ones, and step 2 will move everything.
- Not built: moving or changing several zooms together. Only deleting them, and the speed of several segments.

| Check | Result |
| --- | --- |
| Off and on again | **Pass**: over 6 s, each of 360 pictures is the same as without any automatic zoom, or as with only one's own. On again, the same ones are back |
| One's own zooms never move | **Pass**: 500 random mixtures with automatic ones |
| Zooms stay at their moments | **Pass**: 300 random recordings with several segments deleted at once, ends at most 20 ns off |
| Undo | **Pass**: 1,000 random changes, now also with several things deleted at once, cuts at markers and hidden zooms |
| Old projects | **Pass**: six made-up ones give the same file, byte for byte, as the version before: untouched, without zooms, with cuts, with zooms by hand, with both, and with a camera. All 11 recordings of the owner have the same zooms |
| Speed | **Pass**: the same 6 s exported six times, old and new in turns: 4.6, 4.9 and 5.0 s before, 4.7, 4.9 and 5.2 s now. The file is the same. `scripts/export-speed.sh` gave only 54 and 50 pictures a second, because the laptop had slowed down after the tests. Drawing and encoding did not change, so it was not repeated |
| Used like a person | **Pass**: `scripts/test-editor.sh`, now 94 checks on each of two desktops, 188 in all |
| All checks | **Pass**: `scripts/check.sh x11` reports 175 passed, 0 failed, 5 skipped, and PASS for lints, licences and X11 |

## Phase 3, step 2 of 10: the new design

The side panel and the timeline (U1), light and dark (U2), the settings (U3), small screens (U4) and the logo (U6).

- **The settings of a chosen thing are in the side panel**, so nothing covers the video or the timeline any more. "Back" leads to the group from before.
- **A hidden row is also missing in the saved video**, and a sound is muted there. The export window names such rows. The video itself can only be locked. This is in `project.json`, version 7.
- **A locked row can still be hidden or shown.** The lock is against changes by mistake, and the eye is a click on purpose.
- **Keys do nothing while something is in front:** the export, the settings, the list of keys, an open menu, or a text field.
- **While the crop tool is open, the timeline only moves the white line.** It shows the whole recording then, so changes there would not be seen.
- **The side panel is 260 to 480 wide (since step 9: 284 to 480), and the picture never gets smaller than 320×170.** Both sizes are saved once the mouse lets go, as `panel_width` and `timeline_height`.
- **A window opens no larger than the screen**, less 90 for the bars of the desktop. Before, it could end below a screen of 768 lines.
- **Below 1180 the tools lose their names, below 1040×640 the panel gets narrower** and the top row gets a ☰. Tools without room go into a menu at the end of their row.
- **A key pressed quickly several times counts every time**, in the order of the presses. Before, the editor saw all presses of one picture as one.
- **Short news goes away by itself, an error stays** until it is closed. Both show over the picture, so they never cover the settings.
- **After undo and redo, the settings of the chosen thing stay open.**
- **"Like the system" asks the desktop's portal** (`org.freedesktop.appearance`, `color-scheme`) and listens for changes. Without an answer Swoomo is dark, as before.
- **The settings window is the same in the bar and in the editor**, which are two programs. Each saves to one file, and the other one reads it again at once. The shortcuts belong to the bar, so the editor asks it through its socket to free and to take them.
- **A folder for recordings that is not there** (an unplugged disk) is not made again. Recordings go to the usual folder, and the bar says so.
- **The bar shows only icons if its screen is narrower than 1032 points.** It is then 632 wide, without the logo. Names show under the mouse.
- **Found on the way and repaired:** changing a shortcut took Ctrl alone as the new one, so it never worked. Saving a setting while the disk was busy stopped the bar for up to 728 ms, now 208 ms at most. The tray icon could stop answering while the bar was hidden.
- **Not tried:** new shortcuts on a real Wayland desktop. The test there has no portal for them.
- **For step 7:** the buttons of the bar have fixed widths, so other languages need short words there, or measured widths.

| Check | Result |
| --- | --- |
| Used like a person: the editor | **Pass**: `scripts/test-editor.sh`, 389 checks on two desktops. All steps of the old test are in it, by name. Run twice: with a small light and a large dark window, and with `SWAP=1` the other way round |
| Every size | **Pass**: at 720×480, 1024×600, 1366×768, 1920×1080, 1080×1920 and 3840×2160 at 200%, a click reaches every control as a whole, if need be after the wheel, and no text leaves the window |
| Used like a person: the bar | **Pass**: `scripts/test-bar.sh`, 212 checks on two X11 desktops, on Wayland and on a screen of 720×480 |
| Two programs, one set of settings | **Pass**: the editor changes a shortcut, the old one does nothing any more, and the new one records. Light and dark follow the desktop at once, with a made-up portal (`spikes/test-portal`) |
| Contrast of text | **Pass**: at least 4.5 to 1 for every pair in both themes, measured by a unit test in `theme.rs` |
| Playing | **Pass**: 60 pictures a second before and now, longest wait 19 ms, in turns with the version before. 45 to 47% of one processor core, both |
| Export speed | **Pass**: the same 6 s six times in turns: 4.0, 4.0 and 4.1 s before, 3.9, 3.9 and 4.1 s now. The file is the same |
| Old projects | **Pass**: six made-up ones give the same file, byte for byte |
| Hidden rows | **Pass**: `u1_hidden_rows…` gives the same pictures and sound as without zooms, camera or that sound |
| Old systems | **Pass** on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10 |
| All checks | **Pass**: `scripts/check.sh x11` reports 193 passed, 0 failed, 5 skipped, and PASS for lints, licences and X11 |

## Phase 3, step 3 of 10: fast editing

The small copy (E21), small pictures in the segments and under the mouse, and sound waves (E6).

- **The copy is made in pieces of about 2 s**, each a file of its own, first around the white line. So it can stop at any moment, and closing the app costs one piece at most. It waits while something plays, is exported or is recorded.
- **It lies in `~/.cache/swoomo`**, at most 2 GB, and the oldest goes first. Deleting a recording deletes its copy. Settings › Storage shows the size and deletes all of them. Exports never look at the copy.
- **The copy can be switched off** in Settings › Editor (owner, 24 December 2026). It counts at once, also in an open editor. Copies that are there already stay until someone deletes them.
- **A bar in the top row shows how far the copy is**, and goes when it is done. Nobody has to wait for it: everything works meanwhile, only some jumps are slower.
- **At least every 3rd picture is whole, with quality 32**, not every 6th with quality 24. The first choice was measured with calm recordings. In scrolling text and full-screen video, a jump took too long with it. The edges of blocks are not smoothed, which also saves time.
- **In noisy pictures, all are whole.** There, the pictures in between are nearly as large as whole ones: a whole one took 8.2 ms to read, and each one after it 5.6 ms more. So if one is larger than a quarter of a whole one, the rest of its piece is whole. Doing this everywhere would make typing three times as large (206 instead of 69 MB a minute) and hardly faster.
- **After a jump, the copy always shows first.** Before, the original was used when it seemed quick enough. That guess came from the pictures read last, and was up to 25 ms wrong.
- **The original is read in a thread of its own.** One picture of noisy video takes up to 20 ms, and the next click had to wait for it. Now it shows the copy at once, and the old reading stops after its picture.
- **Found on the way and repaired:** on a busy computer, what was pulled could stop one movement too early: a corner of the crop, an end, a zoom, a marker or the white line. It happened when the last movement and letting go came together. In the same way, a click with Ctrl could count as one without it.
- **4K cannot be played from its original** on this laptop (22 to 24 pictures a second), so the copy plays there. The player measures this, so noisy 1080p can do the same. 1080p otherwise plays from the original.

Jumps in the real editor, `scripts/editor-jumps.sh`, on mains power, GNOME's window manager and the graphics card. Within 20 ms:

| Recording | Clicks, before the last three changes | Clicks | Pulling the white line |
| --- | --- | --- | --- |
| Typing | 96 of 98 | 97 of 98, 11.4 ms usually | 100 of 100 |
| Mixed, a third is noisy full-screen video | 74 of 98, on battery | 97 of 98, 11.5 ms usually | 100 of 100 |
| Noisy video with a camera, in 7 sections | 70 of 98 | 97 of 98, 11.9 ms usually | 100 of 100 |

These recordings are made up. Two of the owner's had 88 and 94 of 98 clicks before those changes. They were deleted since, so they were not measured again.

| Check | Result |
| --- | --- |
| Jumps in the real editor | **Pass**: 97 of 98 clicks within 20 ms, for each of three recordings, and 100 of 100 when pulling the white line. The worst took 28 ms |
| Jumps at 4K | **Pass** in the tool `fast-editing`: 5.9 ms usually, 17.8 ms at worst, 100 of 100 within 20 ms. Without the copy 872 ms usually and 4.5 s at worst |
| Exports do not change | **Pass**: the same file, byte for byte, with and without a copy, and as from step 2 for six made-up projects: untouched, without zooms, with cuts, with zooms by hand, with both, and with a camera |
| Export speed | **Pass**: those six, twice each in turns with step 2: 3.0 to 5.0 s, both within 3% |
| Closing in the middle | **Pass**: the editor is killed while it makes the copy. The next time it goes on where it was |
| Playing | **Pass**: 58 to 60 pictures a second in step 2 and now, also while the copy is not complete. 66 and 68% of a processor core before, 68 and 69% now |
| Playing 4K | 60 pictures a second from the copy, 33 without it |
| Making the copy, for a minute of video | Typing 36 s and 69 MB, mixed 64 s and 146 MB, 4K 151 s and 149 MB. These recordings change in each of 60 pictures a second, which is the hardest case |
| Used like a person: the editor | **Pass**: `scripts/test-editor.sh`, 429 checks on two desktops, 20 of them on each about the small copy, its switch and its bar. Run twice, also with `SWAP=1` |
| Used like a person: the bar | **Pass**: `scripts/test-bar.sh`, 212 checks |
| Old systems | **Pass** on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10 |
| All checks | **Pass**: `scripts/check.sh x11` reports 202 passed, 0 failed, 5 skipped, and PASS for lints, licences and X11 |

## Phase 3, step 4 of 10: highlight and masks

Blur, pixels and covers (E9), and highlights (E10). They stand in one row of the timeline and are placed in the picture.

- **Masks change the recording's own pixels, before anything is scaled or drawn.** So the preview, the export and the pictures in the list of recordings all get the masked picture, and nothing can shine through during a zoom. There is one place in the program that does it, for every way of drawing.
- **They cover a little more than was chosen:** 4 pixels on every side, and two pictures before and after. Without this, the compression of the recording left a trace of the secret beside the mask: up to 18 of 255 with 2 pixels.
- **Only the middle colour of each block is kept**, for pixels and also for blur. Blur is these same blocks with soft colours in between. A usual blur keeps more, and can partly be undone.
- **For passwords the settings advise Cover.** What is known about the letters can be enough to guess a word from its blocks.
- **Masks are always boxes.** Box, round box and circle are only for highlights, because a round mask leaves its corners open.
- **The small pictures in the timeline and under the mouse show the recording without masks.** Only the person who edits sees them. The project folder keeps the untouched recording too, so whoever gets that folder gets the secrets. Only the finished video is safe to share.
- **If their row is hidden, the export warns** that what the masks cover will be visible.
- **A highlight is all there at the white line** when it is added: it starts a quarter of a second before. It darkens the recording only, not the background or the camera. Up to 8 at the same time, and the darkest one counts.
- **Two at the same time stand in two lines of the row.** The row is there only if it is needed.
- **The yellow in light windows is darker than in the pictures:** `#c08508`, not `#d99a0b`. As an icon it had a contrast of 2.45 to 1, and 3 is the least.
- **In a window of 720 pixels, Marker and Crop are in the menu with the three dots**, because there are two tools more.
- `scripts/test-editor.sh` runs 6 parts at once, not 8. With 8, the laptop was too slow for the parts that measure time, and seven checks failed that pass alone.

| Check | Result |
| --- | --- |
| A secret under a mask | **Pass**: a magenta sign, looked for in every picture of the video, in zooms, at both ends and after jumps. Without a mask 209 to 255 of 255, with one at most 10. In the finished MP4 1. In the editor, after jumps into the small copy, at most 14, beside the mask |
| Nothing finer than a block | **Pass**: with every block of the picture turned upside down, the result is the same to the last bit, for blur and pixels |
| Card and processor draw the same | **Pass**: 64 dB with highlights, 47.5 dB as video. 45 is the least |
| Highlights | **Pass**: in 960 pictures, the light stands where it was put, also in zooms, and nothing beside the recording gets darker |
| Old projects | **Pass**: the same file, byte for byte, as from step 3, for a recording with camera and sound, finished and with `--plain` |
| Playing, 1080p | 306 pictures a second without, 295 to 301 with one of a usual size, 263 with the whole picture blurred. 60 are needed |
| Export of 6 s | 4.0 to 4.6 s in all cases, with and without |
| Used like a person: the editor | **Pass**: `scripts/test-editor.sh`, 507 checks on two desktops, 30 of them on each about this, with `SWAP=1`. The other way round, all passed too, but three parts that failed with 8 at once were run again, alone |
| Used like a person: the bar | **Pass**: `scripts/test-bar.sh`, 212 checks |
| Old systems | **Pass** on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10 |
| All checks | **Pass**: `scripts/check.sh x11` reports 215 passed, 0 failed, 5 skipped, and PASS for licences and X11. The lints found one thing in a test, and pass since |

## Phase 3, step 5 of 10: text and shapes

Texts (E18), and arrows, lines, boxes, circles, numbered steps, own pictures and free drawing (E19). They have a row of their own and are placed in the picture.

- **Each one becomes a finished picture once**, by `cosmic-text` and `tiny-skia`. After that it is only placed, like the pointer. For a zoom it is drawn 2, 4 or 8 times as large, so it stays sharp. At most 384 MB of these pictures are kept.
- **All letters are bold.** Fonts for other scripts have few weights, and a replacement is only found if its weight is exactly the same.
- **The order** is recording, masks, dimming, texts and shapes, clicks, pointer, camera. Those that keep their place in the video stand above the camera too, because they do not belong to the recording.
- **Typed letters** come 45 ms apart. A long text hurries, so it is complete after 60% of its time.
- **Own pictures are copied into the project** as `pictures/1.png` and so on, at most 4096 pixels wide or high. PNG, JPEG and WebP work. SVG does not, because it would need another large library. Nothing else in the file comes along, such as the place where a photo was taken. After deleting one, its file stays, because undo may need it.
- **To choose a picture, the app asks for the desktop's own window.** Where there is none, it shows a list of its own.
- **What is missing is named**, in the settings and before an export: a font, letters that no font has, a picture. Inter takes the place of a missing font.
- **All of them are drawn in one go on the card.** At first each was a step of its own, which cost more.

Found on the way, and older than this step:

- **The app could neither paste from other programs nor copy to them.** A part of `eframe` was switched off, so "Copy command" in the settings did nothing either. Copying and pasting between two programs works now, on X11 and Wayland.
- **After "Cancel", the export window stayed as low as the progress view**, and its buttons were out of sight. A dialog of `egui` never grows by itself.
- **A slider changed values outside its range only by showing them.** Now only what someone enters is held inside.
- **Exports cannot be made faster in a cheap way.** A larger pipe to FFmpeg, a lower priority for it, and 8 or 16 threads all changed nothing, or made it slower. The processor is full, mostly with x264.

| Check | Result |
| --- | --- |
| Latin, Russian, Chinese and Arabic | **Pass**: every letter is found, Arabic is joined and goes from right to left. Also typed in the editor and looked at. Picture: `cargo run --release -p swoomo-notes --example notes-sheet -- out.png` |
| Their place | **Pass**: 1560 places checked in every kind of zoom, at most 0.50 pixels away (limit 1) |
| A missing font | **Pass**: named in the settings, in the export window and by `swoomo export`. The text shows in Inter |
| Card and processor draw the same | **Pass**: 61 dB. 45 is the least |
| Old projects | **Pass**: the same file, byte for byte, as from step 4, for a recording with camera and sound: finished, with `--plain`, and with a mask and a highlight |
| Export with 20, scrolling | **Pass**: 71 to 73 pictures a second (limit 67), 75 without them |
| Export with 20, typing | **Not passed**: 78 to 80 pictures a second (limit 88). Without them it is 83, and step 4 gives 83 too. The limit was measured with OpenH264, which still gives 87 today, and 81 with 20 texts and shapes. x264, which the owner chose, needs more of the processor |
| Export with 20 in the app | 6 s of video in 4.1 s, 3.9 s without them |
| Preview with 20 | 276 to 283 pictures a second, about 300 without them. 60 are needed |
| Used like a person: the editor | **Pass**: `scripts/test-editor.sh`, 633 checks with `SWAP=1`, 57 of them on each of two desktops about this. The other way round, three checks failed because one of these tests ended the program too early. It passes since |
| Used like a person: the bar | **Pass**: `scripts/test-bar.sh`, 212 checks |
| Size of the packages | AppImage 25 MB and `.deb` 18 MB, 21 and 15 before. The letters of all scripts and the formats for pictures need that much |
| Old systems | **Pass** on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10. Each now also exports texts in Inter and in a font of its own, and names a missing font and missing letters. Such letters show as boxes with "no glyph" |
| All checks | **Pass**: `scripts/check.sh x11` reports 232 passed, 0 failed, 5 skipped, and PASS for lints, licences and X11 |

Commands for the speed: `NOTES=20 scripts/export-speed.sh 20 "typing scroll" gpu:x264`, and without `NOTES`, in turns on a rested laptop.

## Phase 3, step 6 of 10: title cards

A title card (E20) fills the whole video with a background and words. The recording and its sound wait meanwhile.

- **A card is a segment without anything of the recording in it** (`Clip::title` in `crates/project/src/cuts.rs`). It has a length of its own, and lies where the segment before it ends. `project.json` has version 10.
- **There are three kinds of time now.** Recording time, which never changes. Video time, with all cuts and cards. And running time: video time that stands still while a card shows. The camera, zooms, texts, highlights and clicks go by running time, so a card cannot change anything about them. Bars in the timeline are moved in it as well, so they pass over cards.
- **Adding a card cuts the segment there.** Without the card it is one again, unless one of its halves was changed.
- **A card comes in over the picture that waits**, and its words wait until half of the background is there. A video starts and ends with a whole card. The next card in a row comes over the one before.
- **A new card looks like the nearest one**, so several of them match without any work. The first one gets the background of the video.
- **On a card, the box behind words is only as wide as the words**, although lines may be 84% of the video wide. For texts on the picture it stays as wide as someone made it.
- **New things begin beside a card**, because nobody could see them on it. While one crops, the recording shows instead of the card.
- **A card cannot be cut and has no speed.** The editor says so, and names the ends that can be pulled.
- **In a window of 1280, the slider for the closeness of the timeline goes**, so that all eleven tools keep their names. The buttons beside it do the same, and so does Ctrl with the wheel.

Found on the way, and older than this step:

- **The last picture before a cut could be one from the part that was cut out.** A picture recorded up to 8 ms later counts as "now", 17 ms for the camera, to make up for small differences in time. At a cut, that could be the first one of the part that is gone. No picture from behind a cut can show any more. In an old project with cuts, single pictures beside a cut may therefore differ from step 5.
- **Alt did not switch off snapping for the ends of segments**, although the list of keys said so.
- **The white line could not be seen on white pictures.** It has a thin edge now.
- **Two tests could fail by chance.** The one for masks counted some quick pictures of the editor, from the small copy, as pictures of the video. So step 4 measured 10 of 255 beside a mask, while the video has at most 7. The one for the small copy expected a certain file to be read, which is not so when a busy computer splits the recording into more sections.

| Check | Result |
| --- | --- |
| Everything stays at its moment | **Pass**: title cards added, moved and deleted 1,000 times. 1,804 moments in between look the same as without cards: recording, camera, zooms, pointer, clicks, texts and lights. A second test does it six times 1,000 times for single moments, such as clicks and markers, and for bars: after every change, each is less than 100 nanoseconds away. Without the cards, all cuts are as at first |
| Sound and picture in the export | **Pass**: with 61 title cards, pictures are at most 4.7 ms off, and flashes at most 11.6 ms from their beep. One picture lasts 16.7 ms |
| Sound and picture in the editor | **Pass** on the simple desktop: with two title cards the editor adds at most 23 ms (limit 40). `gnome-box.sh` gives anything from 12 to 83 ms, also with the program of step 5, so it cannot decide this |
| The same card everywhere | **Pass**: the finished file has at least 42.7 dB against the preview, and card and processor 51.8 dB |
| What was cut out beside a card | **Pass**: at most 2 of 255 of its colour shows (limit 12) |
| Old projects | **Pass**: the same file, byte for byte, as from step 5 in five cases: as recorded, with `--plain`, with items, texts, zooms by hand and three camera views, with these and three speeds, and with these and two cuts |
| Undo | **Pass**: 1,000 random changes undone and redone, now also adding, moving, changing and deleting title cards |
| Speed of the export | **Pass**: 12 s with sound and camera, three exports each, in turns: 91 to 95 pictures a second with step 5, 92 and 93 now. With three title cards 96 and 97. `scripts/export-speed.sh 20 "typing scroll" gpu:x264` gives 83 and 76, as in step 5 |
| Used like a person: the editor | **Pass**: `scripts/test-editor.sh`, 701 checks, 31 of them on each of two desktops about title cards. In the whole run, with six parts at once, one double click on a text was not taken as one. That part passed twice alone, so the busy laptop was too slow for it |
| Used like a person: the bar | **Pass**: `scripts/test-bar.sh`, 212 checks |
| All checks | **Pass**: `scripts/check.sh x11` reports 252 passed, 0 failed, 5 skipped, and PASS for lints, licences and X11. In a run before, four tests of the recorder and one of the small copy failed, because the app was in use on the same computer. Tests that measure time need it for themselves |

Commands: `scripts/test-editor.sh x11-titles gnome-titles`, `CARDS=1 scripts/editor-sync.sh`, and the tests with `e20` in their names.

## Phase 3, step 7 of 11: five small wishes

The menu in the top bar (R16), the icon of the settings (U1), version numbers (U7), from marker to marker (E22), and no scissors (E1).

- **"Pause" could not be clicked in the desktop's top bar, because the menu used its numbers again.** An entry had the number of its place. Ubuntu's extension for GNOME knows an entry by its number, and changes only what it is told about it. So the second entry was a line before a recording, and stayed a line with the name "Pause" during one. After a recording, three such lines were left. Every entry of a new menu now gets a number that was never used before, and says everything about itself. There are no lines any more, and no list of recordings.
- **The made-up desktop for the tests has such a top bar now** (`spikes/test-portal`), with the same habits. With the old program it shows the old mistake, just as the real extension does.
- **The gear is calculated**: eight teeth, and the same from every side. A test looks at that.
- **The version is one number in `Cargo.toml`.** `CHANGELOG.md` says what each version brought, and a test fails if the two do not agree. `scripts/version.py` makes the next version. The rules are in `CLAUDE.md`. The last number is for repairs, the middle one for something new, and 1.0.0 is the version for everybody.
- **Only the three programs carry the number.** With it in all 25 crates, every new version would build all of them again, and leave gigabytes of old files behind.
- **The versions before 0.12.0 got their numbers afterwards**, one for each finished part of the plan, and no tags in git. The programs of that time all say 0.1.0.
- **The buttons for markers are in the head beside the ruler**, where the flags are, so the tools keep their room. Shift+↑ and Shift+↓ do the same. If a marker is chosen, the next one is chosen then, so one can name them one by one. A marker that was cut out does not count.
- **While it plays, going back passes a marker that has gone by less than a second ago.** Otherwise the second click would lead to the same one again. ↑ does this for cuts and all else too.
- **Cut works at the white line only**, in the row that was clicked last. With ten tools, the slider for the closeness of the timeline is back in a window of 1280.

Found on the way, and older than this step:

- **After an update, a Swoomo that was still open could not open its editor.** Linux calls its program file "swoomo-app (deleted)" then. It now looks for the new one at the same place.

| Check | Result |
| --- | --- |
| The menu on the owner's desktop | **Pass**: the menu code of the installed extension (Ubuntu 22.04) reads the menus of both programs in a box. The old one gives "Pause" as a line that cannot be clicked. The new one gives Start, Open and Quit, then Stop, Pause and Open. A click on Pause pauses, and the entry is called Resume then |
| Old entries never come back | **Pass**: a test goes from every state of a recording to every other one, as a desktop that keeps old entries |
| The menu, used like a person | **Pass** on both desktops: start, pause, resume, stop, open and quit |
| Replaced while it runs | **Pass**: the program file is replaced, then "New recording" is clicked. The old program says "No such file or directory", the new one opens the bar |
| Markers | **Pass**: buttons and keys on both desktops and in all window sizes, and a test with cuts, a title card and playing |
| Used like a person: the editor | **Pass**: `scripts/test-editor.sh`, 713 checks in 28 parts |
| Used like a person: the bar | **Pass**: `scripts/test-bar.sh`, 227 checks in 6 parts, among them the menu in the top bar |
| Packages and old systems | **Pass**: `scripts/package.sh` and `scripts/old-systems.sh`, with CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10. All files and programs say 0.12.0, and both packages have the change log |
| All checks | **Pass**: `scripts/check.sh x11` reports 256 passed, 0 failed, 5 skipped, and PASS for lints, licences and X11 |

Commands: `scripts/test-bar.sh x11-settings gnome-settings`, `scripts/test-editor.sh x11-several gnome-several`, and the tests with `r16_`, `u1_the_gear`, `u7_` and `e22_` in their names.

## Phase 3, step 8 of 11: languages

English, German, French, Italian, Russian and Simplified Chinese (U5), in the editor, the bar, the settings, the menu in the top bar, notifications and the entry in the desktop's list of programs. The command line, names of files and the change log stay English.

- **Every language is a file with the same table of texts** (`apps/desktop/src/words/`). Nothing builds while one text is missing in one language. A text with something in it is a function, so each language puts the words in its own order and counts in its own way: Russian has three forms.
- **Reasons come in English from the recorder and the export**, and are translated where they are shown. A test reads the sources and fails when a new message has no translation. What only a programmer can use stays English, and is on a list.
- **Swoomo follows the language of the computer** (`LC_ALL`, `LC_MESSAGES`, `LANG`, then the list in `LANGUAGE`), or the one chosen in the settings. All windows notice a change of the settings and speak the new language at once. Traditional Chinese gets English, not simplified characters.
- **Inter has no Chinese letters**, so the packages have Noto Sans SC (OFL-1.1) with only the letters of our own texts: 560 letters, 241 kB instead of 17 MB. A test fails if one is missing, and `scripts/chinese-font.py` puts it in. Names of files and own texts use the fonts of the computer.
- **The bar is measured, not guessed.** In English it is as wide as before (1032, 632 and 430); in German it is 1128, 656 and 492.
- **Test: every state in every language.** `scripts/test-languages.py` goes through about 47 states of the editor and 22 of the bar. The app itself writes down each text that is cut off, ends with dots, is wider than its button or lies on another one, and the script also finds what stayed English. The first runs found eleven texts that were cut, and two places that kept the old language: what works on the welcome page, and the dates of old recordings.
- **Checks of 0.13.0** (24 December 2026): nothing is cut off at 1024×600 in any language and both themes, nor in the four other sizes. `scripts/check.sh x11`: 269 tests passed. `scripts/test-bar.sh`: 231 checks. `scripts/test-editor.sh`: 713 checks. The packages install and start on CentOS 7, Ubuntu 16.04 and 18.04, and Debian 10.
- **Typographic rules are a test as well**: French spaces before : ; ! and ?, the right quotation marks, and full-width signs in Chinese.
- **The shortcuts in GNOME's settings keep the names they got when they were added.** Changing them would mean changing the owner's settings without a question.
- **The translations were not read by native speakers yet.** That should happen before the public version.

## Phase 3, step 9 of 11: sizes and looks

Sizes (L3), backgrounds (L1, without Unsplash), looks with a name (L13) and the look of new recordings (R20).

- **Another shape changes the video, not the recording.** The short side always counts as 1080, so texts, corners and the camera box keep their size. “720p” is 720×1280 for an upright video.
- **Fill the video, or show everything.** To fill it is the usual way, as the owner chose it: the camera of the zooms moves along with the mouse, also where there is no zoom. A zoom of 1.6× then brings less, because the picture is larger already, and the timeline says how much is left of it.
- **To choose the spot of a zoom, one sees the whole recording**, with a frame in the shape of the video. The same while cropping.
- **Check of the phase, “changing the aspect ratio keeps focus points in view”: pass.** `l3_every_shape_shows_where_the_mouse_is` measures it in five shapes from 9:16 to 3:1: the mouse is in the picture in at least 99 of 100 moments, and never more than 60 pixels outside. Measured: 3052 of 3060 moments, and 19 pixels at most.
- **The twelve wallpapers are our own and are drawn by formulas**, so they need no files and have no licence of others. One takes 28 to 91 ms in 1080p, once for a size of the window. Their names are in old projects, so none may ever be removed. Each also gives two colours like its own, for title cards.
- **The graphics card and the processor draw the picture behind the recording with the same formula**, as with everything else; the test that compares both has three more cases.
- **Own pictures are copied into the recording’s folder** as a PNG of at most 4096 pixels, without the place and the time that a photo carries. The same picture twice is only one file.
- **A look is one file** (`NAME.swoomo-look`, JSON) with its picture in it. It has the background, the shape, the pointer, clicks and the camera, and never cuts, zooms, markers or texts. From someone else’s file only pixels are taken: the picture is read and written again. Opening one never replaces another look with the same name.
- **A new recording gets the look of the video that was changed last.** To open an old video and only watch or cut it changes nothing. This includes the size, so after an upright video the next one is upright too. The settings can switch it off, or choose one look for all. Recordings from the terminal always look as usual.
- **No picture ever gets the name of one that is gone.** Open windows remember pictures by their names, so a favourite could have shown the picture of an older one. The last picture in a folder therefore stays, even if nobody uses it.
- **If someone takes the ending of a file’s name away, the look gets a free name.** The desktop has only asked about the name without the ending, so nothing may be replaced.
- **The settings at the side are at least 284 wide now, not 260.** At 260, words were cut off in every language, also in English, and no test had looked. One window of `scripts/test-languages.py` now has the narrowest panel.
- **Test: `scripts/test-editor.sh x11-looks gnome-looks`** does all of it like a person, with a made-up desktop that also answers “save as”. It records three times to see how a new recording looks.
- **Speed of saving**: 82 and 75 pictures a second with `scripts/export-speed.sh 20 "typing scroll" gpu:x264`, against 83 and 76 before. 12 s with sound and camera, in turns: 92 to 95 with 0.13.0, 92 to 94 now. With a wallpaper 90 and 93, upright 90 and 91. Right after hours of tests, the same laptop gave only 58 and 54, so let it rest first.
- **Checks of 0.14.0** (24 December 2026): `scripts/check.sh x11`: 287 tests passed. `scripts/test-bar.sh`: 231 checks. `scripts/test-editor.sh`: 809 checks. `scripts/test-languages.py`: 59 states of the editor in six languages, now also with the narrowest settings, and nothing is cut off. `scripts/export-speed.sh`: 82 and 75 pictures a second (before: 83 and 76). The packages install and start on CentOS 7, Ubuntu 16.04 and 18.04, and Debian 10.

## Phase 3, step 10 of 11: sound and GIF

Volumes (A1), a clean voice (A2) and GIFs (X2). The bar also says now when the computer’s sound would be missing (R7).

**No longer so since 0.22.0:** the owner had everything taken out that changes the microphone (26 December 2026). What stands here about noise, modes and muting by itself is only the history of it.

**Decision (24 December 2026): RNNoise 0.2 takes out the noise.** The plan named two others, `nnnoiseless` 0.5 and `deep_filter` 0.2. Six voices from LibriVox (CC0) were read over four noises. “ESTOI” says how well one understands the words, 1 is perfect. “DNSMOS” guesses how people would rate the sound, from 1 to 5.

| | As recorded | nnnoiseless 0.5.2 | RNNoise 0.2 | DeepFilterNet 3 |
| --- | --- | --- | --- | --- |
| ESTOI, loud fan (10 dB) | 0.638 | 0.727 | 0.766 | 0.803 |
| ESTOI, quiet fan (20 dB) | 0.846 | 0.879 | 0.889 | 0.903 |
| ESTOI, keyboard | 0.920 | 0.911 | 0.907 | 0.962 |
| ESTOI, street | 0.768 | 0.817 | 0.824 | 0.864 |
| ESTOI, no noise at all | 1 | 0.970 | 0.952 | 0.985 |
| DNSMOS, loud fan, quiet fan, keyboard | 2.10, 2.69, 2.86 | 2.88, 3.23, 3.12 | 3.05, 3.29, 3.15 | 3.25, 3.35, 3.30 |
| Noise left in pauses, quiet fan | −25 dB | −51 dB | −62 dB | −47 dB |
| Only hiss, nobody speaks | 0 dB | −3 dB | −74 dB | −17 dB |
| Times faster than the sound, one core | | 163 to 166 | 86 to 92 | 10 to 11 |
| Larger download, for each program | | 0.5 MB | 1.2 MB | 14 MB |

- **Why not the best one:** the crate `deep_filter` contains neither the network nor what runs it. `deep-filter-rt` 0.2.0 does, but the .deb would grow from 18 to about 46 MB, and an hour of voice would take six minutes on one core and not 40 seconds. If the owner ever wants it more than a small program, only `crates/voice/src/noise.rs` changes.
- **RNNoise is C code** (BSD-3-Clause), and lies unchanged in `crates/voice/rnnoise`. Like the Rust ones, it is built into the programs. It delivers 20 ms late, which `noise.rs` corrects.
- **A trace of the original stays, at −36 dB.** Without it, a clean voice loses a little (0.952), and with it hardly anything (0.974). The noise cannot be heard any more either way.
- **The noise is taken out once, and the result kept** beside the small copy in `~/.cache/swoomo`. An hour of voice takes 40 seconds on one core, and less on several. What the modes do is quick (560 to 985 times faster than the sound), and happens while it plays. So one can switch between them at once.
- **The modes.** Clean: no noise, no rumble below 75 Hz, about equal loudness. Podcast: also a little warmer and denser. Loud: clearer and dense, for phones. Measured: −16.0, −16.0 and −14.0 LUFS, and never above −1.8 dB. Two halves of a voice that were 9.2 dB apart are 3.0, 0.9 and 0.2 dB apart after it. All of these are my choices, and nobody but me has listened to them yet.
- **New recordings get Clean, older ones stay as they were recorded.** The mode of the last changed video goes over to the next recording. A look with a name does not change it.
- **Somebody speaks, if at least half a second of voice was found.** A normal voice of 8 s gives 5.0 s, one that is 1000 times weaker still 2.7 s, and a fan, a keyboard, hiss and silence 0.0 s. If nobody speaks, the microphone is muted once, and a message says so. It is no step to undo, and who switches it on again is never asked again.
- **Music counts as a voice**, at least made-up music did in a test, and is then “cleaned”, which harms it. Who records an instrument has to choose Off. The hint at the mode says so.
- **One mixing path**, as planned: preview, export and the waves in the timeline read the same `Mixer` or the same curves. Volumes go from 0 to 200%, for each sound and for each segment, and change while it plays without a click. Two loud sounds together are held below full scale by a limiter, which leaves all else alone, to the last bit.
- **Not done: music drops under speech.** That belongs to background music (A3), in a later phase.

**Decision (24 December 2026): `gifski` 1.34 makes the GIFs**, not FFmpeg’s palette filters. It is under the AGPL and needs `imagequant` under the GPL 3, which both fit ours; `deny.toml` names them. Its extra part `gifsicle` stays off, because its licence is not clear. 8 s of typing, 1280×720, 15 pictures a second; “likeness” is SSIM, 1 is the original:

| | Size | Time | Likeness |
| --- | --- | --- | --- |
| FFmpeg, one palette | 21.9 MB | 5.6 s | 0.9938 |
| FFmpeg, a palette for each picture | 37 MB | | |
| gifski, quality 100 | 19.2 MB | 9.6 s | 0.9943 |
| gifski, quality 80 | 16.3 MB | 8.2 s | 0.9826 |

- **“High” is gifski’s quality 100, and “Balanced” 70.** With whole videos (background, pointer and a zoom, 6 s), Balanced is 9.4 instead of 19.0 MB for typing, and 15.4 instead of 26.1 MB for scrolling. Side by side, texts look the same. Soft runs of colour, such as the background, get very fine stripes.
- **A GIF is large.** The window says how large before it starts, from a short piece of the video, and warns above 50 MB. 6 s of film noise took 71.5 MB and 42 s.
- **gifski makes large pictures smaller if one does not say the size.** So the size is always given.
- **The pictures come from the same place as those of a video**, so masks and covers count for GIFs too. A test compares them.
- **In a small window, only the choices scroll.** The buttons of the export window always stay in sight; with the longer list for GIFs, “Export GIF” was out of it at 720×480.

**The bar warns when the computer’s sound would be missing (R7).** Measured with a tone and `parec`:

| | Usual | Muted | Volume 0% | Volume 50% |
| --- | --- | --- | --- | --- |
| PulseAudio 12, output without a volume of its own | 9005 | 0 | 0 | 1126 |
| PipeWire 0.3.65, made by hand like that | 9000 | 0 | 0 | 1125 |
| PipeWire 0.3.65, set up like a sound card | 9000 | 9000 | 9000 | 9000 |

- **PulseAudio mutes the recording together with the speakers**, as on the owner’s PC (PulseAudio 15, a real card). PipeWire does so only for an output with the property `monitor.channel-volumes`, so Swoomo asks for it. The warning therefore never says something that is not true.
- **Without any speakers** both servers have a stand-in called `auto_null`. Programs can play into it, and then it is recorded. So the text says that the sound “may” be missing.
- It shows for 6 s when it becomes true, also while recording. The button stays yellow and says it again under the mouse. The system check in the settings and `swoomo record` say it too.
- **Open: a low volume makes quiet recordings, where the output has no volume of its own** (often Bluetooth and HDMI) and PulseAudio runs. At 50% the recording is 18 dB quieter, at 20% 42 dB. To correct it, Swoomo would have to know the exact moment of every change. Whoever has that can turn the output up and the loudspeaker down.

- **Tests.** `SWOOMO_FAKE_VOICE` is a file that the made-up microphone reads aloud; the box scripts set it to 8 s from LibriVox (CC0). Empty, it is a sound in which nobody speaks. `scripts/test-editor.sh x11-sound gnome-sound` also measures how loud the editor plays while someone pulls the slider. `cargo run --release -p swoomo-voice --example voice-modes` writes a voice in all modes.
- **Found on a slow computer, and corrected:** who pulled a corner of the camera’s box got 0.47 to 0.49 instead of 0.39. While someone pulls, the editor remembers a scale, because the picture is a little behind. It forgot it one moment too early, when the mouse lets go. It came out after the laptop had started with an almost empty battery. `taskset -c 0,1` in front of the editor test imitates that: four of four were wrong before, and none after.
- **Open: the speed of exports.** `scripts/export-speed.sh` gave 74 and 50 pictures a second, and 57 and 50 a little later, against 82 and 75 for 0.14.0. The owner was using the browser meanwhile, and nothing that this program measures has changed in this step (drawing, encoding, motion). Whole exports of 0.14.0 and 0.15.0 have not been compared yet. To be measured on a free laptop.
- **Checks of 0.15.0** (25 December 2026): `scripts/check.sh x11`: 311 tests passed. `scripts/test-bar.sh`: 243 checks. `scripts/test-editor.sh`: 879 checks. `scripts/test-languages.py`: 68 states of the editor and 23 of the bar in six languages, and nothing is cut off. `scripts/editor-sync.sh x11`: the editor adds at most 15 ms between sound and picture, with title cards 19 ms (limit 40). One more run, right after two minutes of compiling, had a single picture that was 49 ms late. The packages install and start on CentOS 7, Ubuntu 16.04 and 18.04, and Debian 10, where a cleaned voice has −16.0 LUFS and a GIF is saved. The .deb has 21.6 MB (before: 18.7).

## Before step 11: five more wishes

The owner asked for them on 25 December 2026, after trying 0.15.0: where the bar opens (R9), the page Recording (U3), a large editor (U1), lists in the export window (X1, X2), and the marks in the list of sizes (L3).

- **The bar no longer remembers where it was pulled.** It opens 26 pixels above the dock, in the middle, also when it comes back from the editor. Between that, it stays where it is.
- **A window that is not visible yet cannot ask X11 to be large through `winit`.** It passes the wish on only for windows that show at once, and `eframe` shows ours after its first picture. So the editor writes the wish on its window itself (`desktop::start_large`), and the window manager reads it when the window appears. Nobody sees a small window grow. On Wayland, `winit` does it right.
- **Made smaller, the editor has its usual 1280×860**, or less on a small screen.
- **Which size was clicked is saved by its name now** (`shape_for`), not only its shape. Six places have 16:9, and all of them were marked before. A video from before has no name: then the plain ratio is marked, or the only place with that shape.
- **“Show everything” is the usual choice.** Videos with another shape that were changed before keep filling it: the file says so when it is read (schema 13).
- **A list in a dialog could open behind it.** `egui` brings to the front whatever was pressed, which is the dialog, and also a list that opens. If a click is so short that it begins and ends in one picture, as a tap on a touchpad can, both want to the front, and the older order stays. The test found it in the new export window, and the languages in the settings had it since 0.13.0. Every list in a dialog says now that it belongs to it (`theme::list_of`).
- **The list of what works on this desktop is only on the page for the first start.** Together with it, the two lines about the bar left the page Recording, because the owner asked for all text under that title to go.
- **Checks of 0.16.0** (25 December 2026): `scripts/check.sh x11`: 312 tests passed. `scripts/test-bar.sh`: 251 checks. `scripts/test-editor.sh`: 924 checks. `scripts/test-languages.py`: 66 to 70 states of the editor and 23 of the bar in six languages, and nothing is cut off. `scripts/editor-sync.sh x11`: the editor adds at most 21 ms between sound and picture (limit 40). Two faults came out after the commit. Their repairs are in 0.17.0, and with them all checks pass:
  - **On CentOS 7 the editor did not open: 0 of 15 times, and 15 of 15 after the repair.** `winit` tells the window manager that a window wants to be large, or that it does not, in the moment before OpenGL gets its surface. Old versions of libX11 can end the program when an event arrives together with an answer there (`xcb_xlib_threads_sequence_lost`). So on X11 nobody asks `winit` for that any more, and `desktop::start_large` writes the wish through the window's own connection. The other three old systems never had it.
  - **An open list closed when the language changed,** because it was found by its translated name. Only the test does that. It is found by its place in the window now.

## Phase 3, step 11 of 11: local videos

A button in the bar opens a video of this computer in the editor, instead of recording one (R17). As the owner wanted it: at once, and without any zooms.

**Decision (25 December 2026): the video goes into the project as it is, and FFmpeg reads it.** The other way was to convert it into our own format first. Then one would wait for as long as an export takes, and it would look a little worse.

- **On the same disk, the video is there only once.** The project gets a second name for the same file (a hard link). That takes no time and no room, and the project still works if someone deletes the original. From another disk, such as a USB stick, it is copied, with a bar that shows how far it is.
- **Only two things have to be made:** a list of all pictures with their times, and the sound as a WAV file. Short videos open in 0.05 to 0.5 s, and a film of 20 minutes with 1.5 GB in 1.4 to 1.8 s.
- **FFmpeg runs as a program of its own,** as for exports, and sends finished pictures through a pipe. A damaged file can end that program, but never Swoomo.
- **Our FFmpeg can read much more now**: H.264, HEVC, VP8, VP9, AV1 (with dav1d 1.5.5, BSD), MPEG-2 and -4, ProRes, DNxHD, Motion JPEG and older ones, and the usual sounds. It still needs only glibc 2.17. It has 14.5 MB instead of 9.2, and the packages grow by about 1.6 MB.
- **What differs in such a project:** no pointer, no clicks, and so neither automatic zooms nor the groups “Cursor” and “Clicks”. A zoom made by hand stays at its spot, because there is no mouse to follow. The sound stays as it is, but can be cleaned. The background is the usual one, or that of the last video.

**Every kind of video has its own trap.** 37 made-up ones have their number in each picture and a beep each second, so a wrong picture or a late sound shows. Among them are B-frames, 1000 pictures between two whole ones, 29.97 pictures a second, pictures at any time, videos that were cut or turned without a new encoding, a sound that begins later, files that broke off, and GNOME’s own WebM files, which have no length. All of them show the right picture at every jump and while they play, and the beeps come at the same moment as from the system’s own FFmpeg.

- **Old television material** has two half pictures in each. FFmpeg puts them together (`bwdif`), so that moving things have no stripes.
- **Colours.** What the file says counts. If it says nothing, small videos have the colours of old television, and large ones ours. The test allows 4 of 255.
- **HDR, as new iPhones film it, needed code of our own** (`crates/media/src/hdr.rs`). FFmpeg’s own conversion needs 1.5 s of all cores for every start, and each jump is a start. White paper also became a light gray (0.67). A table with 65 points each way now does it: dark and middle tones stay, bright ones move closer together, and white paper gets 0.85.
- **A second sound.** New phones store one that only their own programs understand. The first one that can be read counts. If there is none, the bar says so before the editor opens.
- **What cannot be opened says why:** no pictures, not a video or damaged, or a kind that Swoomo cannot read. Then nothing of it stays on the disk. After a crash in the middle, the next one that is opened removes the rest.

Speed on the owner’s laptop, on mains, median of 40 jumps. “Playing” counts pictures of a video with 60 a second:

| | Playing | Jump | Making the small copy, for a minute | Jump with it |
| --- | --- | --- | --- | --- |
| H.264, 1080p, 30 a second, 19 Mbit/s | 167 | 0.32 s | | |
| H.264, 1080p, 60 a second, whole picture every 4 s | 109 | 0.42 s | 34 s | 3.4 ms |
| HEVC, 1080p, 30 a second | 174 | 0.24 s | 21 s | 3.5 ms |
| HEVC with HDR, 1080p, 30 a second | 95 | 0.35 s | | |
| H.264, 4K, 30 a second, 60 Mbit/s | 65 | 0.63 s | 42 s | 3.5 ms |

- **A jump is slow because FFmpeg starts anew each time.** The small copy (E21) hides that. With it, 97 to 100 of 100 jumps show the right picture within 20 ms (E6), and the sharp one follows. Making it takes less work than for our own recordings (36 to 151 s for a minute).
- **When a new start is quicker than reading on** was measured too: it takes 80 ms, and as long as reading 10 pictures. Pictures before the right one are only decoded then, which costs about a third (0.18 to 0.43). A jump of 6 s in a video that has only one whole picture takes 0.7 to 1.0 s since then, and not 1.1 to 1.7 s.
- **Whoever pulls the white line before the small copy is ready** gets pictures on the way. A start may bring its first picture before the next one ends it (`PATIENCE`). In a test with a small video, 12 different pictures show within half a second. Before, 6 took 9 s.
- **FFmpeg uses all threads.** With half of them, jumps are up to 22% quicker, but 4K plays 10% slower, and that just about plays.
- **After a cut, the small copy shows until FFmpeg has begun anew**, which takes 0.2 to 0.4 s. At first, the player believed the start to be only two pictures away. So it waited for it, and showed the picture from before the cut once more.
- **Where more than 75 pictures a second pass, the copy plays alone** (`MOST`), such as at double speed with 60 pictures a second. FFmpeg could not bring them: it fell up to 141 pictures behind, used all cores for pictures that nobody saw, and the preview showed only 30 to 47 a second. The same happens if a film has not caught up after a second (`CATCH_UP`). After a cut, it needs 0.75 to 0.84 s for that on battery, where this laptop is slowest.
- **Without a graphics card, a film always plays from the copy** (`Player::set_card`). There, the processor has to draw the pictures too, and FFmpeg took it away from that. On battery, FFmpeg read about 100 pictures a second, the film has 60, and each picture that showed was 15 further on. So it never caught up. For the first second only 9 pictures showed, up to 153 ms late. The preview is 960 points wide at most there, and so is the copy, so nothing gets less sharp. Now 19 to 20 pictures show from the start, as for our own recordings. A lower priority for FFmpeg changed nothing.
- **A film is as exact as our own recordings** (sound against picture, limit 40 ms). On the desktop without a graphics card, `FILM=1 scripts/editor-sync.sh x11` gives −39.6 to 15.0 ms and −37.5 to 19.2 ms, and our own recording −35.4 to 13.7 ms, both on battery. On mains, six runs with the film gave between −34.0 and 33.9 ms with 30 to 33 pictures a second, our own recording −1.8 to 15.7, and title cards −19.3 to 6.1. In half of the film runs the script found five flashes and not six. Nothing was lost: its last cut is at 15.6 s, and that is just where a flash begins, or begins a moment later. On GNOME’s desktop inside another one, films seemed up to 80 ms late. So both were measured there in turns, from the same recording and in the same box: the flash came 97 ms after the beep on average for our own recording (60 to 129), 88 ms for the film (43 to 153), and 85 ms for our own while a second FFmpeg worked just as hard. The player’s own log agrees: 618 of 621 moments had their exact picture, also right after cuts. So the rest belongs to that desktop, as was already seen in part 1.
- **The first half second was late on slow computers,** in every video, by 49 to 66 ms. The editor asks for each picture a little sooner, by as long as pictures take. It learned that too slowly. Now it measures the whole way of each picture, and the first ones count more (`Ahead` in `preview.rs`).
- **4K with HDR does not play at full speed on this laptop.** FFmpeg alone needs 1.9 s for 60 pictures there, which would play for 2 s. While it plays, the small copy shows instead.

Together with it came two wishes of the same day: the buttons of the export window are at its right side (X1), and the About page no longer lists the libraries inside (U7). Their licences are in every package as before.

**Without a mouse (U1).** The last check of Phase 3 that nobody had made was “All editing can be done with the keyboard”. Everything that is pulled with the mouse was missing: ends in the timeline, markers, title cards, the crop, and the frames in the picture.

- **Tab reaches each of them, and the arrow keys move it** by 8 points, with Alt by 1 and without jumping to what is near. They all go through one function (`theme::pulled`), so nothing had to be built twice, and new ones have it too.
- **The arrow keys still move the white line when nothing of that has the focus.** ↑ and ↓ do so also from the timeline, where nothing goes up or down.
- **One press is one step for undo, and so is a key that is held.**
- **Two faults came out:** a menu stayed open after Enter, because `egui` closes it only for the mouse. And in the crop, Enter always meant “Done”, also on Cancel, and on the button that had just opened it. Choosing an area of the screen had the second one too.
- **Only drawing with the pen needs a mouse.** Lines, arrows and boxes do not.

- **Tests.** `crates/export/tests/import.rs` makes its videos itself. Five with formats that our FFmpeg cannot write lie in `crates/export/tests/videos`, together 0.1 MB. `scripts/test-editor.sh x11-film gnome-film` edits a film and exports it, `scripts/test-bar.sh` opens some in every way, and `scripts/old-systems.sh` opens those five on the four old systems.
- **Found with them, and corrected:** a project whose name begins like 10:30 could not be exported with a short path, because FFmpeg took the name for an address. That was so for recordings too. A project now always knows its whole path. And in a film, Shift+Z spoke of a button that is only there for recordings.
- **The speed of exports has not changed.** That was open since 0.15.0. Now 0.14.0 and 0.17.0 were measured in turns, on the same recordings, and each time after the laptop had cooled down: 81 and 81 pictures a second against 80 and 82 for typing, 69 and 63 against 64 and 64 for scrolling. What is slower than on the first day is the laptop.
- **`scripts/editor-sync.sh` has a home of its own now.** Until then it left its small copies in the owner’s cache. They were all removed again, and nothing of the owner’s was touched.
- **Checks of 0.17.0** (25 December 2026), all on invisible desktops:
  - `scripts/check.sh x11`: licences, lints and build pass, 340 tests pass, and none fail. The six that `cargo test` leaves out need a screen or speakers; they pass on the invisible X11 desktops.
  - `scripts/test-editor.sh`: 1018 checks in 36 parts. One failed at first, “it plays on meanwhile”. The fault was in the test: the made-up speaker of the box works in blocks of two seconds when nobody plays, so playing began 0.4 to 2.3 s after the key, and always after 0.3 s with a speaker that was kept awake. The test now waits for the start. Both `design` parts then passed twice.
  - `scripts/test-bar.sh`: 266 checks on X11, GNOME and Wayland.
  - `scripts/test-languages.py`: in six languages: the editor with 74 to 78 states in five sizes and colours, and the bar with 27 states in three. Nothing is cut off, too wide or still English.
  - `scripts/package.sh`: .deb 23 MB, AppImage 30 MB, source 77 MB, glibc 2.17. `scripts/old-systems.sh` passes on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10, and opens five videos of other programs on each.
  - Not tried: the real screen, speakers and camera with this version, and Wayland outside a box.

## The checks of Phase 3

The plan had eight. All pass on 25 December 2026:

| Check | Result |
| --- | --- |
| Every edit can be undone and redone | **Pass**: 1,000 random changes undone and redone, each state equal (`e14_a_thousand_changes_can_be_undone_and_redone`). `scripts/test-editor.sh` undoes each kind of change in the window too |
| Cuts and speed leave zooms at their moment | **Pass**: zooms are saved in the time of the recording. 1,500 random changes with cuts and speeds from 0.5 to 4 leave all other zooms where they were (`z3_a_zoom_ends_up_exactly_where_it_was_pulled`), and so do title cards and deleting several things |
| 30 minutes on the timeline | **Pass**: a recording of 30 minutes with 60 cuts and 131 automatic zooms plays with 55 to 60 pictures a second in all 18 measured seconds after the first two, while someone zooms and scrolls the timeline all the time. The first two seconds after opening had 17 and 27. Longest wait after them: 50 ms. Measured with 0.17.0 on GNOME’s window manager with the graphics card |
| Another shape keeps the mouse in view | **Pass**: in at least 99 of 100 moments, in five shapes from 9:16 to 3:1 (`l3_every_shape_shows_where_the_mouse_is`) |
| All editing with the keyboard | **Pass**: `scripts/test-editor.sh x11-keyboard gnome-keyboard`, 23 checks on each desktop, with no mouse at all |
| Lips and voice | **Pass**: −16.1 to 17.2 ms with the real camera (limit 40), measured in part 2. For cameras that are later, there is a slider |
| A mask never shows what it covers | **Pass**: `e9_a_secret_under_a_mask_never_shows` looks for it in every picture, on the card and the processor, zoomed, cropped, cut and at other speeds, and after jumps in the editor |
| Nothing is cut off at 1024×600 | **Pass**: `scripts/test-languages.py`, in six languages, dark and light |

Other desktops (KDE, Sway, Hyprland, Xfce), other graphics cards and the beta were a part of Phase 3 once. The owner’s new plan of 25 December 2026 gives them a phase of their own.

## Phase 4, step 1 of 5: all projects

A window with all projects (U8), in the place of the short list in the bar. The owner chose cards with a switch to a list, the same name for project and folder, and the trash instead of deleting.

- **It is a process of its own,** like the editor. A second start brings the first window to the front. On Wayland only a new window may do that, so there the program begins again.
- **The trash is written by Swoomo itself,** after the rules of freedesktop.org, because the usual helper (`gio`) is missing on small desktops. It works without a desktop at all, and on other disks. If no trash can be written to, Swoomo asks first.
- **A lock on the folder (`flock`) tells whether a project is open somewhere.** It ends by itself when a program crashes, and leaves no file behind. Without it, an editor would go on saving into a folder that is no longer there.
- **The editor opens the recording again after it was renamed,** because its threads read files by their paths. What can be undone stays.
- **Small pictures** show the video a third into it, with its real look. They are kept beside the small copy, and one is drawn anew once `project.json` has not changed for 3 s. None are drawn while Swoomo records.
- **Only what can be seen is drawn,** and the pictures of the next half window are prepared.

On the owner’s laptop, on invisible desktops, with 200 made-up projects:

| | X11, without a graphics card | GNOME, with it |
| --- | --- | --- |
| From the start until all 200 are listed (limit 1 s) | 0.39 to 0.45 s | 0.25 to 0.34 s |
| The same while three other tests run | 0.76 s | 0.64 s |
| One small picture, the first time | 14 to 16 ms | 13 ms |
| Scrolling, pictures a second | 28 to 35 | 63 to 64 |
| Longest wait between two of them | 34 to 83 ms | 19 to 20 ms |

The files were already in memory, and the recordings are short. The first start after switching on the computer will take longer, and so do pictures of long recordings in 4K. Neither has been measured.

- **Found with the tests, and corrected:** the first arrow key chose a project, but `egui` moved the keyboard on to the button beside it, so F2 did nothing and Enter opened something else. Escape did not clear the search. End went to the first project when none was chosen. Tab stopped once at the empty ground, which has no name.
- **Checks of 0.18.0** (25 December 2026), all on invisible desktops:
  - `scripts/check.sh x11`: licences and build pass, 351 tests pass, and none fail. The lints found one type that was hard to read; they pass since it has a name.
  - `scripts/test-projects.sh`: 148 checks in 12 parts, on both X11 desktops.
  - `scripts/test-editor.sh`: 1018 checks in 36 parts. Two of them failed at first on both desktops, because the button for deleting has another name now. The test knows that since then, and those four parts passed again.
  - `scripts/test-bar.sh`: 263 checks on X11, GNOME and Wayland.
  - `scripts/test-languages.py`: the editor with 75 to 79 states in five sizes and colours, the bar with 25 in three, and the projects with 11 in two, in six languages.
  - `scripts/editor-sync.sh x11`: the editor adds −31.9 to 23.1 ms, with title cards −8.3 to 15.8, with a film −0.7 to 25.9 (limit 40).
  - `scripts/package.sh`: .deb 23 MB, AppImage 30 MB, source 75 MB. `scripts/old-systems.sh` passes on all four.
  - On an invisible Wayland desktop, the window lists all projects with their pictures, and a second start works. Nobody has clicked in it there.
  - Not tried: a trash on another disk, and the real screen, speakers and camera with this version.

## Phase 4, step 2 of 5: magnifying glass

A round glass that makes one spot larger (Z5). The owner approved three pictures of it first.

- **It reads the recording's own pixels and scales them once,** instead of enlarging the finished picture. So it is as sharp as a zoom, and the masks are already in what it reads. In a finished video and in the editor, a secret under a mask stays hidden inside a glass over its middle and over its corner.
- **At the mouse it keeps its size in every zoom.** Nearly every recording has automatic zooms, and a glass that grew with them would cover most of the picture. At a spot it grows with the zoom, so it always shows the same.
- **Over the edge of the recording it shows the background larger too,** as a real one would.
- **A highlight does not make it dark,** because whoever adds a glass wants to show something.
- **At most four show at once.** Of more, the newest ones count.
- **A thin grey line lies around the white edge,** or nobody would see the glass on a white page.
- **Where nobody knows the mouse,** as in a video of another program, it stays at a spot, and the choice is not offered.

On the owner’s laptop, on mains power:

| | Without | Usual size (30%) | As high as the picture |
| --- | --- | --- | --- |
| Export, graphics card, pictures a second | 58 to 60 | 58 | 51 |
| Export, processor alone | 34 | 31 | 22 |
| Preview, pictures a second at most | 374 | 348 | 249 |

Commands: `GLASS=0.3 scripts/export-speed.sh 8 scroll`, and the example `preview-speed` with a recording of 9 s.

- **Checks of 0.19.0** (26 December 2026), all on invisible desktops:
  - `scripts/check.sh x11`: licences, lints, build and the X11 tests pass. Of 354 tests one failed: a new message for programmers was not on the list of texts that stay English. It is now, and the 100 tests of the app pass.
  - The card and the processor draw a glass at most 1 of 255 apart, in six cases. A finished video and the preview match at 38.2 dB or better, with three glasses and a mask, in all camera views.
  - `scripts/test-editor.sh`: 1082 checks in 38 parts, with a new part for the glass.
  - `scripts/test-bar.sh`: 263 checks. `scripts/test-projects.sh`: all 12 parts.
  - `scripts/test-languages.py`: the editor with 77 to 81 states in five sizes and colours, in six languages.
  - `scripts/editor-sync.sh x11`: the editor adds −33.5 to −7.6 ms, with title cards −31.7 to −5.9, with a film −23.8 to 23.7 (limit 40).
  - `scripts/package.sh`: .deb 23 MB, AppImage 30 MB, source 75 MB. `scripts/old-systems.sh`: both packages pass on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10.
- Not tried: a glass on a real recording of the owner, and in a 4K video.

## Phase 4, step 3 of 5: pressed keys

Shortcuts such as Ctrl+S show in the video (C10). The owner approved three pictures of it first.

- **One small rule decides what may be saved,** for X11 and for Wayland: a key counts only together with Ctrl, Alt or Super. Shift alone writes capital letters, and AltGr writes signs such as @, so neither counts.
- **On Wayland a program of its own reads the keyboard,** and it forgets everything else before anything leaves it. Swoomo itself never sees a letter. Two other ways were not taken: the group `input` would open the keyboard to every program, and a rule for the logged-in user would do the same.
- **The permission is a command that the owner of the computer types,** not a button that asks for a password. The settings show all of it, also when its path is long.
- **Swoomo's own shortcuts are not saved,** or every video would end with Ctrl+Alt+R.
- **The keys have English names in all languages of the app,** because a video is watched by others.
- **The next one takes the place of the last.** Two at once would cover too much, and the same one again would flicker, so it only dips a little.
- **They stand still while the picture zooms,** above everything else.

Checks of 0.20.0 (26 December 2026), all on invisible desktops:

- `scripts/check.sh x11`: licences, build and the X11 tests pass, 376 tests pass and none fail. The lints found two places that could be shorter; they pass since those are.
- Typed text: on the invisible X11 screen, a test types "My password is Tr0ub4dor, and nobody saves it!" and presses four shortcuts. Only the shortcuts are in the project, and no part of the sentence is in any of its files.
- `scripts/test-editor.sh`: 1154 checks in 40 parts, with a new part for the pressed keys. `scripts/test-bar.sh`: 272 checks, with the permission on Wayland and a made-up helper. `scripts/test-projects.sh`: 148 checks.
- `scripts/test-languages.py`: the editor with 88 to 92 states in five sizes and colours, the bar with 26 in three, the projects with 11 in two, in six languages.
- `scripts/editor-sync.sh x11`: the editor adds −23.3 to 26.7 ms, with title cards −14.4 to −6.1, with a film −10.5 to −3.0 (limit 40).
- `scripts/package.sh`: .deb 24 MB, AppImage 32 MB, source 79 MB. `scripts/old-systems.sh`: both packages pass on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10.

- **Found with the tests, and corrected:** the names of hidden shortcuts lay under the bars beside them on the timeline, and one that had no room left could not be clicked any more. The box with the command was too high, and cut the command off.
- Not tried: the helper on Wayland with a real keyboard and the real permission, and shortcuts in a recording of the owner's screen.

## Phase 4, step 4 of 5: music and click sounds

Own music under the video (A3), and a sound with each click (C9). The owner approved three pictures of it first.

- **Swoomo brings no music itself.** Nobody then has to ask whether a video with it may be published.
- **The project keeps plain sound, and not the file as it was.** The preview only has to read samples, and FFmpeg is needed only once. It costs about 11.5 MB a minute, and an hour is the most.
- **The voice makes the music 12 dB quieter.** It goes down in the 0.3 s before the first word, because everything is known ahead. A short pause between two sentences does not bring it back, and that would sound restless.
- **Where it begins again, its end and its start sound together for 30 ms.** Both parts follow a sine and a cosine. A square root made a small step there.
- **The sounds of clicks are worked out, not recorded,** so there is no licence to keep. They belong to the look, and go along to the next video. Music does not.
- **Parts faster than 4× have no click sounds.** They would come as a rattle.

Checks of 0.21.0 (26 December 2026), all on invisible desktops:

- `scripts/check.sh x11`: licences, lints, build and the X11 tests pass. Of 389 tests one failed, because the test read its own file wrongly. It is repaired, and all 12 tests of the sound pass.
- Quieter under speech: steady music of 6000 falls to 1506 in the editor, which is 12.0 dB, and is back at 6000 about 1.6 s after the last word. In the finished video it is 6002 before the voice, 1813 as a mean over three seconds of it, and 6000 long after it.
- Click sounds begin on the sample of their click in the mixed sound.
- MP3, Ogg, Opus, FLAC, M4A, AAC, AIFF and WAV can be added.
- `scripts/test-editor.sh`: 1228 checks in 42 parts, with a new part for music and click sounds. `scripts/test-bar.sh`: 272 checks. `scripts/test-projects.sh`: 148 checks.
- `scripts/test-languages.py`: the editor with 93 to 97 states in five sizes and colours, the bar with 26 in three, the projects with 11 in two, in six languages.
- `scripts/editor-sync.sh x11`: the editor adds −15.4 to 19.6 ms, with title cards −14.0 to 21.4, with a film −14.8 to 15.2 (limit 40).
- `scripts/package.sh`: .deb 23 MB, AppImage 31 MB, source 75 MB. `scripts/old-systems.sh`: both packages pass on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10. New there: all eight kinds of music files are read, and an export has the music in it.

- **Found with the tests, and corrected:** files with one channel were 3 dB too quiet, and choosing a second click sound right after the first one played nothing.
- Not tried: real music on real speakers. Nobody has listened to the three click sounds yet.

## Phase 4, step 5 of 5: speak afterwards

A new voice while the editor plays the video (A8). The owner approved four pictures of it first. In the same version, everything went that changes the sound of the microphone.

**Decision (owner, 26 December 2026): the microphone sounds as it was recorded.** No cleaning and no noise removal, only volumes. With that, RNNoise, the crate `voice` and the choice of Clean, Podcast, Loud and Off are gone, and nothing is muted by itself any more.

- **It takes 149,342 lines of C and Rust out of the repository,** nearly all of it the numbers of RNNoise's network.
- **Swoomo still finds out when somebody speaks, only for the music.** `crates/export/src/voice.rs` compares the loudness with the quiet moments around it, and changes no sound. It listens only if there is music that gets quieter.
- **Older projects open as before.** Their old settings for the voice are ignored. Who had used Clean now hears the recording as it was, which is often quieter. A microphone that Swoomo had once muted by itself stays muted, because nobody can tell that apart from a wish.

About the new voice:

- **It belongs to its picture, and not to a time in the finished video.** So cuts, speeds and title cards that come later do not move it.
- **The old voice is only silent under it, and never changed.** Undo and delete bring it back.
- **The clock of the microphone is followed while it records,** about ten times a second. Otherwise a long voice would slowly drift away from the picture.
- **The other sounds are silent while somebody speaks,** as the microphone would hear them without headphones. A switch turns them on.

Checks of 0.22.0 (26 December 2026), all on invisible desktops and with a made-up microphone:

- `scripts/check.sh x11`: 393 tests, licences and the X11 tests pass. The lints found one line, which is repaired; the 115 tests of its crate passed again after that.
- `scripts/voice-sync.sh`: the same beeps were recorded and then spoken again. In the finished video, the new voice comes 0 to 1 ms after the old one on the simple desktop, and 0 ms on GNOME's (limit 40). Against the picture that is −4 to 8 ms on the simple one. On GNOME's it is 22 to 52 ms for both voices alike: that comes from the recording in a desktop inside another one, which differs from run to run.
- Music of 3000 falls to 835 under the old voice and to 840 under the new one, and is back at 3000 between them.
- `scripts/test-editor.sh`: 1286 checks in 46 parts, with two new parts for speaking. `scripts/test-bar.sh`: 272 checks. `scripts/test-projects.sh`: 148 checks.
- `scripts/test-languages.py`: the editor with 97 to 101 states in five sizes and colours, the bar with 26 in three, the projects with 11 in two, in six languages.
- `scripts/editor-sync.sh x11`: the editor adds −12.8 to 15.1 ms, with title cards −19.5 to 13.0, with a film −20.0 to 18.8 (limit 40).
- `scripts/package.sh`: .deb 21 MB, AppImage 29 MB, source 74 MB (before: 23, 31 and 75). `scripts/old-systems.sh`: both packages pass on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10. A recorded voice has −29.9 LUFS there and a later one −30.1, exactly like the same seconds of the file they come from.

- **Found with the tests, and corrected in them:** the test spoke for only one second, and with other work beside it a single click took 1.3 to 1.5 s. It speaks for three seconds now. The language test expected a project file that Swoomo used to write when it muted a silent microphone by itself. The test of the old systems counted the left and the right channel together, and so got 3 LUFS too much.
- Not tried: a real microphone, and a voice longer than a few seconds in the real window.

## Phase 5, step 1 of 4: install and update

One file for all systems, which updates itself after asking (U9). The owner approved six pictures of it first.

**Decisions (owner, 26 December 2026):** only the AppImage, from GitHub Releases. Swoomo asks before it updates. GitHub will build, and the owner signs with a key that is only on their computer.

- **It asks a file and not GitHub's API.** The API allows 60 requests an hour from one address. The link `releases/latest/download/` answered 75 requests in 42 s, all of them, in 0.36 s on average, and names no limit.
- **The certificates of the system, not our own list.** The list for Rust has a licence that `deny.toml` does not allow. Those of CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10 work with GitHub, also after its two redirections. On a very small system the package `ca-certificates` may be missing, and then Swoomo says that it cannot reach the server.
- **A file, and not unpacked each time.** The AppImage starts in 0.05 s as it is. Where FUSE is missing, `install` unpacks it once. `--appimage-extract-and-run` would leave 74 MB in `/tmp` at every start.
- **Adding to the menu copies the file into the home folder.** An entry that leads to the folder of downloads would break when somebody tidies up there.
- **The AppImage has 30 MB, before 29.** That is the part that speaks with the network.

Checks of 0.23.0 (26 December 2026), all on invisible desktops or in containers, with a made-up release on this computer:

- `scripts/test-update.sh`: 150 checks on this laptop, with the windows on both X11 desktops, and in CentOS 7 and Ubuntu 18.04. Install, update during a recording, go back, a file that has moved to another address, and remove. Refused are a changed file, a changed answer, the key of somebody else, an older version, half a download, a folder without permission and a full disk. Without a network, `swoomo update` says so and ends.
- `scripts/check.sh x11`: 401 tests, licences, lints and the X11 tests. The first run found one line for the lints, and a file name that a test took for a text without translation. Both are repaired, and the lints and the tests of the two crates ran again.
- `scripts/test-bar.sh`: 272 checks. `scripts/test-projects.sh`: 148. `scripts/test-editor.sh`: 1286 in 46 parts.
- `scripts/test-languages.py`: two new parts for the messages of new versions, with 12 states each. All 12 parts are clean in six languages, two of them only in a second run: with four parts at once, a click came before the page was there.
- `scripts/old-systems.sh`: both packages pass on CentOS 7, Ubuntu 16.04, Ubuntu 18.04 and Debian 10.

- **Found on the way, and repaired:** the button that adds the shortcuts to GNOME never worked, since 0.1.0. `gsettings` refuses a text that begins with a quote, and the path of the program did. It matters where the desktop itself gives no shortcuts, as GNOME 42 on Wayland. A test now writes them, reads them and removes them, in settings of its own.
- Not tried: a real release on GitHub, which comes in step 2. The button in GNOME 42 on Wayland, with the real desktop. A computer behind a proxy.

## Phase 5, step 2 of 4: GitHub builds, the owner signs

Two jobs at GitHub, and a script that only the owner can use (U9). **No GitHub Pages, only Releases** (owner, 26 December 2026).

- **The job that compiles may not change anything at GitHub.** It runs the code of about 500 packages of others. A second job, without any of that code, puts the files into the draft. Neither has the key.
- **All tools have fixed versions:** Rust, cargo-deny, the actions, and the container that builds FFmpeg. So a build of tomorrow is like that of today, and a changed tool is refused. A release does not use the cache of the checks.
- **The key has its password in 290 bytes.** One try at the password takes 1.1 s on this laptop, on purpose.
- **What GitHub built is not taken on trust.** The script compares every file of the source with the tag. But nobody can see from the AppImage alone that it was made from this source: two builds differ in small things. For that, one has to believe GitHub.

Checks (26 December 2026):

- `scripts/test-release.sh`: 12 checks with a made-up GitHub, in 54 s. Refused are another key, changed files, a changed source, a changed archive of others, one file too many, the news of another version, failed checks at GitHub, and a version that is published already. Without the typed words nothing is published.
- All 401 tests of that day pass on 4 of 8 threads and without a graphics card, in 7 minutes. Exports then take 329 s instead of 172. One test needs the whole processor, so GitHub leaves it out: `switches_to_jpeg_when_h264_is_too_slow`.
- **Found on the way, and repaired:** what is new comes from outside, so it can have Chinese letters that Swoomo does not carry. On a computer without any Chinese font they would be empty boxes. It shows in English there.

Checks of 0.23.1 (27 December 2026). It knows the owner's key, which the owner made alone:

- On the laptop: `scripts/test-update.sh` 150 checks, `scripts/test-release.sh` 12, `scripts/check.sh x11` 402 tests with lints, licences and X11, and `scripts/old-systems.sh` on all four systems.
- At GitHub, the build takes 15 minutes: 7 of them for FFmpeg, 8 for Swoomo. The AppImage has 30.5 MB and starts on glibc 2.17, like the one from the laptop. Its source archive is the same as the commit, file by file. These files pass the same 150 checks, and CentOS 7 and Ubuntu 16.04.
- `scripts/check.sh x11` passes there with 401 tests, in 21 minutes. The first run found two things: the fonts for Chinese and Arabic were missing on that computer, and the server of Docker did not answer once. The job now gets the fonts, and asks Docker up to four times.
- **The whole way was used for real:** the tag made a draft that visitors could not see, `scripts/release.sh 0.23.1` tested and signed it with the owner's key, and the owner published it on 27 December 2026. The one line from GitHub installs it, `swoomo update` believes the signature, and `--remove` takes it away.

## Phase 5, step 3 of 4: reports, README, version 0.24.0

A report that somebody reads, copies and pastes at GitHub themselves (U10), the page of the repository, and forms for problems, ideas and better translations. Swoomo sends nothing.

- **An error is cut down before it is written down at all.** Only sentences that Swoomo itself has are kept. The rest becomes "…", also in texts of the system in other languages. So a mistake in the report cannot show more than the file `errors.json` has. Of a crash, only the place in the source stays.
- **A test compares all errors in the source** with these sentences, so a new one cannot become "…" without being noticed.
- **The pictures and the video show a made-up page** in an invisible desktop, without the frame of the window, because that has the computer's name. The owner wanted the video to be **the editor itself while somebody adds the effects**, and not a finished recording (27 December 2026). It is recorded with Swoomo, and nothing is changed afterwards but a larger pointer and soft music that a script makes from numbers.
- The editor plays and Swoomo records it at the same time, on this laptop: 30 to 40 pictures a second.

Checks of 0.24.0 (27 December 2026):

- `scripts/check.sh x11`: 407 tests, lints, licences and X11. `scripts/test-editor.sh`: 1286 checks in 46 parts (1340 in 48 stood here first, probably with a part counted twice). `scripts/test-bar.sh`: 286. `scripts/test-projects.sh`: 148. `scripts/test-languages.py`: all windows in all six languages, with the report. `scripts/test-update.sh`: 150. `scripts/test-release.sh`: 12. `scripts/old-systems.sh`: all four systems.
- The report has no user name, computer name, folder, file name or project name: `scripts/test-bar.sh` looks for each of them, in the text and in `errors.json`, after an error that had them.
- **Found on the way, and repaired:** the page of the report was 1 pixel too high, so a bar to scroll lay over its switch. Two tests expected a world before 0.24.0: one had this number as the made-up next version, the other believed that nothing is published at GitHub yet. That one now checks the owner's signature on the real release.
- `strings` finds no name of the owner, the computer or a folder in the pictures, the GIF and the video. All of them were also looked at.
- **The newest systems work too:** the AppImage opens, records, exports, plays in the editor and reads videos of other programs in Ubuntu 26.04, Fedora 44, Arch and openSUSE Tumbleweed (`scripts/old-systems.sh new`, 27 December 2026). These are containers with an invisible X11 screen: they show that all libraries are found, but not how it looks on such a desktop. In Arch, that screen calls itself 1280×1024 inside 1920×1080, and Swoomo records what it says.
- Not tried: a report from another computer.

## Phase 5, step 4 of 4: KDE, Sway and Hyprland

`scripts/test-desktops.sh` uses the bar on all three like a person does, and records there. They come from Arch Linux in a container without a network: KWin 6.8.4, Sway 1.12, Hyprland 0.57.2, with their own portals and PipeWire 1.6. 27 December 2026: KDE 17, Sway 23 and Hyprland 20 checks pass, all at once in about 60 s.

- **The bar is a layer (R9).** It lies at the bottom middle, also above a newer window in full screen. Clicks and keys beside it reach the window below. If its screen goes away, it moves to another one and back.
- **Why a changed winit.** Other ways were weighed: commands for each desktop (KWin scripts, Sway's and Hyprland's own sockets) would be three solutions that break with every version, and a window loop of our own would replace what `eframe` does. The change is one new file and a few lines in five others.
- **The pointer (C1)** is at exactly the places where it was moved, on all three, and the pictures themselves have none. Sway's and Hyprland's portals offer only "hidden" or "in the picture", so the desktop itself says it. The owner chose this on 27 December 2026. With two screens on Sway, all five places on the second one are exact, and the first one has none. If the pointer cannot be followed (`SWOOMO_FAKE_POINTER=lost`), it lies in the picture, and the recording works.
- **Sway loses its first picture** if nothing on the screen changes right then: 8 of 8 tries with an idle screen. The next change brings it. A terminal, the countdown and the bar all cause one, so it only matters for a script on an empty screen.
- **Found on the way, and repaired:** Swoomo waited for the answer to a notification. With KDE installed beside Sway, the first one starts a program that waits for a KDE that never comes, and the bar stood still. Now nothing waits for it. On KDE, the still picture for choosing an area still showed KDE's own question.
- **The graphics driver of the newest Arch** wants a newer Linux than the 6.8 of this laptop, so the desktops in the container use this computer's own driver (`target/driver`).
- **Two programs could wipe out each other's entry** in `versions.json` (since 0.23.0): a window that writes "Later", and `swoomo update` that writes "ready". Now they take turns, and `u9_two_changes_at_once_both_stay` fails without that.
- **A test was wrong under load.** `e21_the_small_copy_shows_the_same_moments` expected that 14 jumps find every damaged piece. With two sections they do, but on a busy computer the recording has four or five, and one or two pieces were left.
- 27 December 2026, version 0.25.0: the editor 1286 (46 parts), the bar 286 and the window with projects 148 checks, all states in six languages, installing and updating, and the AppImage on CentOS 7, Ubuntu 16.04, 18.04 and 26.04, Debian 10, Fedora 44, Arch and openSUSE. All pass.
- **`install.sh` in awkward situations** (`scripts/test-install.sh`): 71 checks of odd homes, folders, programs and connections, and 48 on CentOS 7, Ubuntu 16.04, 18.04 and 26.04, Debian 10, Fedora 44, Arch and openSUSE. All pass. The one before failed where nothing may start in `/tmp`, where that is small or not there, with a `curl` from a snap, after one broken connection, and without `sha256sum`. Often it did not say why. Not tried: a real NixOS and a real disk of Windows.
- **The name in the American trademark list**, asked with its own search on 27 December 2026: nothing is called "Swoomo" or begins with it. The nearest living ones for software and devices (class 9) are SWOOM (6918392: earphones, cases and cables), WOOMO (7407526: cameras, video recorders and some software) and SWOON (8359788: an app for favourite places). The European list TMview refuses programs, so the owner looked there on the same day, and found nothing. This is no advice of a lawyer.
- **A real recording by the owner**, with microphone and camera on X11: no picture of the camera missing, and it ends 13 ms before the end. The clocks of both sounds are within 0.01%.
- **0.25.0 is public** since 27 December 2026. With the line from the README, a fresh install works on CentOS 7, Fedora 44, Arch and Ubuntu 22.04. From the public 0.23.1, `swoomo update` finds it, takes it and records with it, and `--back` returns. The draft of 0.24.0 was never published, and is deleted.
- **The test by other people** (two desktops and two graphics cards that we do not have) moved from Phase 5 to Phase 7. The owner decided that on 27 December 2026.
- Not tried: a real login into one of the three, several screens on KDE and Hyprland, and scaled screens there.

## 0.25.1: the bar at the top left

The owner saw it on 27 December 2026: on X11, the bar and the settings opened at the top left. 0.23.1 did the same, so the reason was not in the new version.

- **Our own test tool had damaged the desktop.** `scripts/desktops-box.sh` gave its container the real folder `/tmp/.X11-unix`. KDE in there took the first screen number that seemed free, 0, and replaced the file `X0` of the owner's screen. The next login makes that file anew.
- **Why only Swoomo noticed it.** On Linux, an X server can be reached through that file and also through an "abstract" address without a file. Most programs try the second one first, and `x11rb` knows only the file. So Swoomo believed that this was Wayland, where the desktop places windows. Recording and the shortcuts were gone too.
- **The repair:** `connect` in `crates/capture/src/x11.rs` tries both ways, and everything of ours goes through it. The clipboard library has an `x11rb` of its own: on such a damaged desktop, copying a text may still fail.
- **The boxes keep away from the real folder now.** Each has one of its own, and only a link with the number of its screen leads there.
- **It cannot come back unseen.** The parts `x11-nofile` and `gnome-nofile` of `scripts/test-bar.sh` take the file away. All desktops also check that the settings open above a low bar, below a high one, and at their button.

Checks of 0.25.1 (27 December 2026):

- `scripts/check.sh x11`: 409 tests, lints, licences and X11. `scripts/test-bar.sh`: 308 checks, 20 of them without the file of the screen. `scripts/test-desktops.sh`: 19 on KDE, 25 on Sway, 22 on Hyprland. `scripts/test-editor.sh`: 1286 in 46 parts. `scripts/test-projects.sh`: 148. `scripts/test-update.sh`: 150. `scripts/test-release.sh`: 15. `scripts/test-install.sh`: all ten parts. `scripts/old-systems.sh`: all four old and all four new systems.
- Without the file of the screen, the public 0.25.0 says that this is Wayland, and 0.25.1 finds the screen. On the owner's damaged desktop, `swoomo sources` says the same.
- `scripts/test-languages.py` failed first, in two of its 12 parts. With all parts at once, it clicked before a page was in its place. On one processor core, the old test missed a click in two parts of five. Now it waits until everything stands still before a click, and until something shows after it: twice clean on one core, and clean with all 12 parts at once. The other failure, a message that stayed open, never came again, so its reason is only likely: the settings have a "Close" of their own.

## Phase 0 checks

Machine: Ubuntu 22.04.5, GNOME 42.9, AMD Vega (Picasso/Raven 2), 1920×1080.

| Check | Status |
| --- | --- |
| Portal capture at 60 fps | **Fail** on GNOME 42 Wayland: 38 fps, 35 to 36% missed in three runs. Accepted by the owner as a known limit |
| Cursor in Metadata mode | **Pass**: position and image present, max error 0.50 px |
| Restore token | **Pass**: later runs answered in 0.02 to 0.03 s, without the picker |
| Clicks on Wayland | **Pass**: 20 virtual mouse clicks, 20 virtual taps and 158 scored real clicks, nearly all touchpad taps. Clocks agree within 7.7 ms (limit 16.7 ms) after removing the measured display delay |
| X11 capture | **Pass** on GNOME 42 X11: 59.9 fps, 0.25% of 60 fps slots without a new picture, cursor within 0.92 px, 40 of 40 virtual clicks, clocks within 10.3 ms |
| Preview inside the app window | **Pass** on GNOME 42 with AMD, natively with `egui`: 60.1 fps on X11 and 59.7 fps on Wayland. NVIDIA and Intel untested |
| Licences | **Pass**: `cargo deny check licenses` reports `licenses ok` (22 December 2026) |

The recording target drew 59.5 fps over 64 s, so it is fast enough for these checks.

## GNOME 42 limits Wayland capture to about 38 fps

Command: `spikes/capture-check.sh wayland-shm`, 60 s at 1920×1080 on a 60.05 Hz screen.

- 1,274 of 3,556 target frames were missed. Each capture advanced by exactly one frame (1,007 times) or two (1,274 times), steadily through the run.
- Cause, from the mutter 42.9 source (`meta-screen-cast-stream-src.c`, `maybe_record_frame`): a frame is skipped if less than 1/max-framerate has passed since the last one. That is 16.652 ms here, one refresh, so any frame that arrives slightly early is dropped.
- The app cannot raise the limit. GNOME offers 1 fps up to the screen's refresh rate and no more.
- DMA-BUF does not help: 38.3 fps over 60 s, with 36.1% missed (`wayland-dmabuf`).
- GNOME 47 has the same limiter, but uses the planned display time for DMA-BUF frames. That should avoid most drops. This comes from reading the code and is **untested**.
- X11 capture does not go through this code and reaches 60 fps.

## Click and video timing

From the first 20 (mouse) clicks of `wayland-shm`:

- From click to visible in the capture: median 42.1 ms, max 55.4 ms.
- Without the time the target took to draw: 22.9 to 31.7 ms.
- Display delay, from the target presenting a frame to the capture receiving it: median 23.1 ms, measured over all readable frames.
- What remains is the clock difference: median 2.0 ms, range -0.1 to 8.6 ms.
- For Phase 1: GNOME 42 gives no frame timestamps (`pts` is 0), so the app must subtract this delay itself, or video runs about 23 ms late against clicks and sound.

The second run, `wayland-dmabuf`, had 20 mouse clicks and 20 taps:

- Display delay was 15.6 ms with DMA-BUF, against 23.1 ms with shared memory. The app must measure it for each buffer type.
- libinput stamps a tap when the finger touches, but apps get the click when it lifts: 50 ms later here. Mouse clicks arrive within 1.0 ms of their stamp. **Store the arrival time of clicks**, not libinput's event time. `compare.py` uses arrival time since this run; with event time the check failed (up to 55.2 ms).
- Reading a whole DMA-BUF frame with the CPU, to save a still, stalled the capture for 1.5 s. The app must hand such frames to the GPU.

How the last two runs were scored with `spikes/compare.py`:

- `wayland-taps` (real input): the target got 171 clicks. Nine or ten came after recording stopped. Three fell in the 1.5 s stall caused by saving the still, and are left out. The remaining 158 all match.
- One reader click had no match: a mouse click and a tap 30 ms apart reached the target as one click. GNOME probably merges the same button held on two devices. **The app must merge overlapping presses too**, or it counts a click nobody saw.
- `x11`: the target ran at 154 fps, because nothing held it to the screen's refresh. Missed target frames mean nothing there, so the script counts 60 fps slots with no new picture. The X11 capture uses a timer, so it can tear; that was not measured.

## Cursor source by desktop

| Desktop | Cursor source | Status |
| --- | --- | --- |
| GNOME 42 Wayland | Portal Metadata mode | **Works** (22 December 2026) |
| GNOME 42 X11 | XFixes | **Works** (22 December 2026) |
| KDE 6.8 Wayland | Portal Metadata mode | **Works** (27 December 2026) |
| Sway 1.12, Hyprland 0.57 | `ext-image-copy-capture` | **Works** (27 December 2026) |
| Older Sway and Hyprland | Part of the picture | **Works**, imitated with `SWOOMO_FAKE_POINTER=none` |
| Xfce, COSMIC | See [`how-it-works.md`](how-it-works.md#what-linux-does-not-allow-and-what-swoomo-does-instead) | Untested |

## Interface: native `egui` instead of Tauri

Owner decision, 22 December 2026: the app must run on old distributions, so Tauri is dropped. It needs WebKitGTK 4.1, which old systems lack.

Command: `native-ui 15` and `native-ui 12`, a 1920 px wide "Dark studio" editor mock-up with a live 1280x720 preview, on X11.

| Version | Shown fps | CPU, share of one core |
| --- | --- | --- |
| Tauri (15 s, X11) | 56.9 | 255% |
| Tauri (60 s, Wayland) | 56.5 | 217% |
| **egui with wgpu on Vulkan (12 to 15 s)** | **60.1** | **22 to 24%** |
| egui with wgpu on Vulkan (three 8 s runs, Wayland) | 59.7 | 22 to 23% |
| egui with wgpu on OpenGL (15 s) | 60.1 | 26% |
| egui with plain OpenGL (12 s) | 60.0 | 15% |

The Tauri page had only a slider and a button around the preview, so the native window did more work for less.

**A covered window stops drawing on Wayland.** The first Wayland run froze for 6.0 s. Covering the window with a second one on purpose gave a 4.9 s gap, for as long as it was covered. So recording, timers and shortcuts must run on their own threads and never depend on the window's drawing loop.

One binary, built for glibc 2.17, tested with `spikes/native-ui/old-distros.sh`. These are containers with a virtual screen and software graphics, not real old PCs:

| System | glibc | Result |
| --- | --- | --- |
| CentOS 7 | 2.17 | **Opens and draws** with plain OpenGL |
| Ubuntu 18.04 | 2.27 | **Opens and draws** with plain OpenGL |
| Debian 10 | 2.28 | **Opens and draws** with plain OpenGL |
| Ubuntu 16.04 | 2.23 | **Fails**: its libxcb lacks `xcb_send_request_with_fds64`. Shipping a newer libxcb may fix it; untested |

- `wgpu` failed on CentOS 7 and Ubuntu 18.04 with software graphics, and ran at 1.3 fps on Debian 10. Plain OpenGL gave 15 to 20 fps on all three.
- Mesa 18.3 sends a stale GLX error that the window library treats as fatal. The app must ignore that one error.
- Only the interface was tested on old systems. Recording, sound and export there are untested.
- The plain OpenGL preview has square corners for now.

## Earlier Tauri measurements (dropped)

The test program is in commit `bd2fbeb`, under `spikes/preview`.

Chosen at the time: route 1 of the first plan, raw frames to a WebGL canvas, sent as NV12 (4:2:0 YUV) through Tauri's binary IPC with three requests in flight.

Command: `preview ipc 60 yuv`. Frames are 1280×720, rendered by wgpu 31 on Vulkan.

| Transport | Format | Length | Shown fps | Slider to picture, p95 / max | CPU, share of one core |
| --- | --- | --- | --- | --- | --- |
| IPC, one request at a time | RGBA | 15 s | 29.2 | 121 / 127 ms | not measured |
| Custom protocol, one at a time | RGBA | 15 s | 29.6 | 102 / 105 ms | not measured |
| IPC, three in flight | RGBA | 15 s | 16.5 | 251 / 252 ms | 313% |
| Custom protocol, three in flight | RGBA | 15 s | 15.4 | 266 / 278 ms | 314% |
| WebSocket on loopback | RGBA | 15 s | 54.6 | 100 / 102 ms | 265% |
| WebSocket on loopback | NV12 | 15 s | 59.1 | 65 / 88 ms | 268% |
| IPC, three in flight | NV12 | 15 s | 57.3 | 58 / 60 ms | 217% |
| **IPC, three in flight** | **NV12** | **60 s** | **56.5** | **60 / 68 ms** | **217%** |

- The first two rows were measured while the machine was still busy after a build.
- Limit: the copy from Rust to the page, not wgpu or WebGL. A thread profile shows the time in WebKit's message threads and the two main threads.
- IPC was chosen over the WebSocket because it opens no network port and responds faster.
- The slider test sets the value from script. Real pointer events were seen in one run only: 147 events, p95 18 ms, max 33 ms.
- NV12 conversion is covered by a test that compares it with the RGBA picture. Nobody has checked the window's colours by eye yet.

## Decisions

- **GNOME 42 on Wayland stays supported at about 38 fps** (owner, 22 December 2026). The app says so clearly and suggests an X11 session for 60 fps, which passed. A newer GNOME must be tested for 60 fps before Phase 1.

- **No `pipewire` crate version builds here.** Versions 0.7, 0.8, 0.9 and 0.10 all fail against libpipewire 0.3.48, in `libspa`. `spikes/portal-capture` uses a small C shim over the system library instead. This affects Phase 1: the real one needs a layer that loads libpipewire at runtime, for old systems.

- The test target draws its frame number and click count into the picture. Capture programs read them back, so missed frames and click delay are measured directly.
- GNOME 42 uses DMA-BUF only if the app offers the implicit modifier (`DRM_FORMAT_MOD_INVALID`) as mandatory.
- Input devices are tracked by path and discovery time, because a new device can reuse the path of an unplugged one.
- `virtual-input` is a separate program from the click reader, so it builds without libinput.

## Open before Phase 1

- Test 60 fps capture on a newer GNOME on Wayland, for example from a live USB. So far only the source code suggests it is better.
- KDE, Sway or Hyprland, Xfce, and NVIDIA or Intel graphics are untested. They must pass before the public beta (Phase 3). (Changed by the owner on 25 December 2026: before 1.0.0. The beta says openly what is untested.)

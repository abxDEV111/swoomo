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

Not tested yet: the shortcut portal (this desktop has none), two monitors, and the finished app on a real Wayland session.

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
| KDE, Sway, Hyprland, Xfce, COSMIC | See `plan.md` | Untested |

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

Chosen at the time: route 1 of `plan.md`, raw frames to a WebGL canvas, sent as NV12 (4:2:0 YUV) through Tauri's binary IPC with three requests in flight.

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
- KDE, Sway or Hyprland, Xfce, and NVIDIA or Intel graphics are untested. They must pass before the public beta (Phase 3).

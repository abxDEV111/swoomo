# Decisions and measurements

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

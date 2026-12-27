<p align="center"><img src="packaging/swoomo.svg" width="96" alt=""></p>

<h1 align="center">Swoomo</h1>

<p align="center">A screen recorder for Linux that zooms in where you click.</p>

<p align="center"><a href="docs/pictures/demo.mp4"><img src="docs/pictures/demo.gif" width="860" alt="The editor plays a recording. Somebody adds a zoom, a magnifying glass, a blur, a box, an arrow and a text."></a></p>

<p align="center">Adding a zoom, a magnifying glass, a blur, shapes and a text, twice as fast as it was. <a href="docs/pictures/demo.mp4">Watch the video</a> at its real speed.</p>

Record your screen, and Swoomo turns it into a video that is easy to follow: smooth zooms, a clean pointer and a nice background. Everything happens on your computer. There is no account and no watermark.

**This is a beta.** It is tested on GNOME and on X11. Please [tell us](https://github.com/abxDEV111/swoomo/issues/new?template=problem.yml) what does not work on your computer.

## Install

For 64-bit Intel and AMD computers:

```sh
curl -fsSL https://github.com/abxDEV111/swoomo/releases/latest/download/install.sh | sh
```

Or [download the AppImage](https://github.com/abxDEV111/swoomo/releases/latest/download/Swoomo-x86_64.AppImage), allow it to run in its properties, and open it with a double-click.

Swoomo tells you when there is a new version, and updates with one click.

To remove it, run the same line with `--remove`. Your recordings and settings stay:

```sh
curl -fsSL https://github.com/abxDEV111/swoomo/releases/latest/download/install.sh | sh -s -- --remove
```

## What it does

![The editor: the video at the top, and below it the timeline with zooms, texts, blurs, keys, voice and music](docs/pictures/editor.png)


- **Records** the screen, a window or an area, with your microphone, the computer's sound and your webcam
- **Zooms by itself** to where you click, and you can change every zoom or add your own
- **Edits:** cut, speed up, title cards, texts, arrows, highlights and a magnifying glass
- **Hides secrets** under masks that go into the finished video
- **Makes it look good:** backgrounds, sizes for YouTube or phones, pointer styles, and your own saved looks
- **Sound:** music that gets quieter when you speak, and a new voice for any part afterwards
- **Saves** as MP4 up to 4K, or as a GIF
- **Opens videos** of other programs too

| Record with the small bar | Find every recording again |
| --- | --- |
| ![The recording bar at the bottom of the screen](docs/pictures/bar.png) | ![The window with all projects](docs/pictures/projects.png) |

It speaks English, German, French, Italian, Russian and Chinese.

## Where it runs

| | |
| --- | --- |
| GNOME, on X11 and Wayland | Tested. GNOME 42 on Wayland gives only about 38 pictures a second |
| Other desktops on X11 | Tested with a simple one, but not with Xfce, Cinnamon or MATE |
| KDE, Sway and Hyprland on Wayland | Tested with KDE 6.8, Sway 1.12 and Hyprland 0.57, on invisible screens. Older versions of Sway and Hyprland cannot say where the pointer is: there it is part of the picture, and there are no automatic zooms |
| Graphics cards | Tested with AMD, and without any. NVIDIA and Intel are not tested yet |
| New and old systems | Tested in Ubuntu 26.04, Fedora 44, Arch and openSUSE Tumbleweed, and in old ones back to CentOS 7 and Ubuntu 16.04. Needs glibc 2.17 or newer |
| 32-bit, ARM, Alpine | Does not run there |

On Wayland, Linux does not tell programs where you click. Swoomo shows you the one command that allows it, and never asks for your password itself.

## Your privacy

Swoomo sends nothing about you. Your recordings stay in `~/Videos/Swoomo`. Once a day at most, it asks GitHub for the number of the newest version, and you can switch that off in the settings.

It never records what you type. If you switch it on, it can show shortcuts such as Ctrl+S.

## Help us

- **Something does not work:** open Settings › About › Report a problem. Swoomo writes down what helps us, you read it first, and send it yourself.
- **A translation sounds wrong:** [tell us the better words](https://github.com/abxDEV111/swoomo/issues/new?template=language.yml). Nobody who grew up with these languages has checked them yet.
- **Code:** please ask before you start. [How to help](CONTRIBUTING.md) says more.

## Build it yourself

You need Rust, Docker, `libpipewire-0.3-dev` and `squashfs-tools`:

```sh
scripts/build-ffmpeg.sh     # once
cargo build --release --workspace
target/release/swoomo-app
```

## Licence

Swoomo is free software under the [GNU AGPL](LICENSE), version 3 or later. It contains FFmpeg, x264, OpenH264 and dav1d. The source of each version lies beside its download.

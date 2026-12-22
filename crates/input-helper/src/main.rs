//! Reports clicks and touchpad taps to Swoomo while it records on Wayland.
//!
//! Prints `ready`, then `click <CLOCK_MONOTONIC ns> <button>` for each one,
//! and nothing else. Only mice and touchpads are opened: a device that udev
//! marks as a keyboard never is. Stops when its input closes.

use input::event::pointer::{ButtonState, PointerEvent};
use input::{Event, Libinput, LibinputInterface};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// New devices are looked for this often.
const SCAN_NS: i64 = 500_000_000;

struct ReadOnly;

impl LibinputInterface for ReadOnly {
    fn open_restricted(&mut self, path: &Path, flags: i32) -> Result<OwnedFd, i32> {
        OpenOptions::new()
            .read(true)
            .custom_flags(flags & !libc::O_ACCMODE)
            .open(path)
            .map(Into::into)
            .map_err(|e| e.raw_os_error().unwrap_or(libc::EIO))
    }
    fn close_restricted(&mut self, fd: OwnedFd) {
        drop(File::from(fd));
    }
}

fn is_pointer(udev: &str) -> bool {
    let has = |k: &str| udev.lines().any(|l| l == format!("E:{k}=1"));
    (has("ID_INPUT_MOUSE") || has("ID_INPUT_TOUCHPAD") || has("ID_INPUT_POINTINGSTICK")) && !has("ID_INPUT_KEYBOARD")
}

/// Path and udev's time of discovery. A path alone is not enough: a new device
/// can take over the path of one that was just unplugged.
type DeviceKey = (PathBuf, String);

fn pointer_devices() -> Vec<DeviceKey> {
    let mut found = vec![];
    for path in std::fs::read_dir("/dev/input").into_iter().flatten().flatten().map(|e| e.path()) {
        if !path.to_string_lossy().starts_with("/dev/input/event") {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        let (major, minor) = (libc::major(meta.rdev()), libc::minor(meta.rdev()));
        let db = std::fs::read_to_string(format!("/run/udev/data/c{major}:{minor}")).unwrap_or_default();
        if is_pointer(&db) {
            let seen = db.lines().find(|l| l.starts_with("I:")).unwrap_or_default().to_owned();
            found.push((path, seen));
        }
    }
    found
}

/// The desktop's own setting, so a tap counts here only if it counts there.
fn taps_click() -> bool {
    std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.peripherals.touchpad", "tap-to-click"])
        .stderr(std::process::Stdio::null())
        .output()
        .map_or(true, |o| !o.stdout.starts_with(b"false"))
}

/// Desktops send apps one press when two devices hold the same button.
#[derive(Default)]
struct Held(HashMap<u32, u32>);

impl Held {
    /// Whether apps see this as a new press.
    fn change(&mut self, button: u32, pressed: bool) -> bool {
        let n = self.0.entry(button).or_default();
        if pressed {
            *n += 1;
            *n == 1
        } else {
            *n = n.saturating_sub(1);
            false
        }
    }
}

/// Left 1, middle 2, right 3, as X11 counts them.
fn number(button: u32) -> u8 {
    match button {
        0x110 => 1,
        0x112 => 2,
        0x111 => 3,
        b => (b.saturating_sub(0x113) + 8).min(255) as u8,
    }
}

fn now_ns() -> i64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}

fn main() -> anyhow::Result<()> {
    let (mut stdin, mut out) = (std::io::stdin(), std::io::stdout());
    let mut li = Libinput::new_from_path(ReadOnly);
    let mut open = HashMap::new();
    let mut held = Held::default();
    let (mut next_scan, mut ready) = (0, false);
    let tap = taps_click();
    loop {
        if now_ns() >= next_scan {
            next_scan = now_ns() + SCAN_NS;
            let present = pointer_devices();
            open.retain(|k, _| present.contains(k));
            for key in present {
                if open.contains_key(&key) {
                    continue;
                }
                let device = li.path_add_device(&key.0.to_string_lossy());
                if let Some(mut d) = device.clone()
                    && d.config_tap_finger_count() > 0
                {
                    let _ = d.config_tap_set_enabled(tap);
                }
                open.insert(key, device);
            }
            anyhow::ensure!(ready || open.values().any(Option::is_some), "no permission to read mice and touchpads");
        }
        li.dispatch()?;
        for event in &mut li {
            if let Event::Pointer(PointerEvent::Button(b)) = event
                && held.change(b.button(), b.button_state() == ButtonState::Pressed)
                && ready
            {
                // The time now, not the event's own: libinput dates a tap to
                // when the finger landed, but apps get the click on lifting.
                writeln!(out, "click {} {}", now_ns(), number(b.button()))?;
                out.flush()?;
            }
        }
        if !ready {
            ready = true;
            writeln!(out, "ready")?;
            out.flush()?;
        }
        let mut fds = [PollFd::from_borrowed_fd(li.as_fd(), PollFlags::IN), PollFd::new(&stdin, PollFlags::IN)];
        let left = (next_scan - now_ns()).clamp(0, SCAN_NS);
        let _ = poll(&mut fds, Some(&Timespec { tv_sec: 0, tv_nsec: left }));
        // Swoomo keeps this open. When it goes away, even by a crash, stop.
        if !fds[1].revents().is_empty() && stdin.read(&mut [0; 64])? == 0 {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboards_are_never_opened() {
        assert!(is_pointer("E:ID_INPUT=1\nE:ID_INPUT_MOUSE=1\n"));
        assert!(is_pointer("E:ID_INPUT_TOUCHPAD=1"));
        assert!(!is_pointer("E:ID_INPUT_KEYBOARD=1"));
        assert!(!is_pointer("E:ID_INPUT_KEYBOARD=1\nE:ID_INPUT_MOUSE=1"));
        assert!(!is_pointer(""));
    }

    #[test]
    fn overlapping_presses_count_once() {
        let mut h = Held::default();
        assert!(h.change(0x110, true)); // mouse
        assert!(!h.change(0x110, true)); // touchpad, while the mouse holds it
        assert!(h.change(0x111, true)); // another button is its own click
        assert!(!h.change(0x110, false));
        assert!(!h.change(0x110, true));
        assert!(!h.change(0x110, false));
        assert!(!h.change(0x110, false));
        assert!(!h.change(0x110, false)); // one too many, at start-up
        assert!(h.change(0x110, true));
    }

    #[test]
    fn buttons_match_x11() {
        assert_eq!([0x110, 0x111, 0x112, 0x113, 0x114].map(number), [1, 3, 2, 8, 9]);
    }
}

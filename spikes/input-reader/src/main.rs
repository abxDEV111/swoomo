//! Reads clicks and taps through libinput. Opens mice and touchpads only:
//! any device that udev marks as a keyboard is never opened.
//!
//! Usage: input-reader [seconds]   (default 60)

use input::event::pointer::{ButtonState, PointerEvent};
use input::event::{Event, EventTrait};
use input::{Libinput, LibinputInterface};
use spike_common::{Csv, now_ns, run_dir};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::io::OwnedFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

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
    (has("ID_INPUT_MOUSE") || has("ID_INPUT_TOUCHPAD") || has("ID_INPUT_POINTINGSTICK"))
        && !has("ID_INPUT_KEYBOARD")
}

/// Path and udev's time of discovery. A path alone is not enough: a new device
/// can take over the path of one that was just unplugged.
type DeviceKey = (PathBuf, String);

fn pointer_devices() -> anyhow::Result<Vec<DeviceKey>> {
    let mut found = vec![];
    for e in std::fs::read_dir("/dev/input")? {
        let path = e?.path();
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
    Ok(found)
}

fn tap_enabled() -> bool {
    std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.peripherals.touchpad", "tap-to-click"])
        .output()
        .is_ok_and(|o| o.stdout.starts_with(b"true"))
}

fn main() -> anyhow::Result<()> {
    let secs: i64 = std::env::args().nth(1).map_or(Ok(60), |s| s.parse())?;
    let end = now_ns() + secs * 1_000_000_000;
    let tap = tap_enabled();
    let mut csv = Csv::create(&run_dir()?, "clicks.csv", "time_ns,received_ns,button,device")?;
    let mut li = Libinput::new_from_path(ReadOnly);
    let mut open = HashMap::new();
    let (mut n, mut next_scan) = (0, 0);
    while now_ns() < end {
        if now_ns() >= next_scan {
            next_scan = now_ns() + 300_000_000;
            let now = pointer_devices()?;
            open.retain(|k, _| now.contains(k));
            for key in now {
                if open.contains_key(&key) {
                    continue;
                }
                let path = &key.0;
                let Some(mut dev) = li.path_add_device(&path.to_string_lossy()) else {
                    eprintln!("cannot open {}", path.display());
                    open.insert(key, None);
                    continue;
                };
                let touchpad = dev.config_tap_finger_count() > 0;
                if touchpad && dev.config_tap_set_enabled(tap).is_err() {
                    eprintln!("cannot set tapping on {}", dev.name());
                }
                println!("reading {} ({})", dev.name(), if touchpad { "touchpad" } else { "mouse" });
                open.insert(key, Some(dev));
            }
        }
        li.dispatch()?;
        for ev in &mut li {
            if let Event::Pointer(PointerEvent::Button(b)) = ev
                && b.button_state() == ButtonState::Pressed
            {
                use input::event::pointer::PointerEventTrait;
                n += 1;
                let name = b.device().name().replace(',', " ");
                csv.row(format_args!("{},{},{:#x},{name}", b.time_usec() as i64 * 1000, now_ns(), b.button()))?;
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    csv.flush()?;
    println!("{n} clicks; tap-to-click: {tap}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::is_pointer;

    #[test]
    fn keyboards_are_never_opened() {
        assert!(is_pointer("E:ID_INPUT=1\nE:ID_INPUT_MOUSE=1\n"));
        assert!(is_pointer("E:ID_INPUT_TOUCHPAD=1"));
        assert!(!is_pointer("E:ID_INPUT_KEYBOARD=1"));
        assert!(!is_pointer("E:ID_INPUT_KEYBOARD=1\nE:ID_INPUT_MOUSE=1"));
        assert!(!is_pointer(""));
    }
}

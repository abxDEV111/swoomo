//! C10. Runs `swoomo-keys`, which reads the keyboard on Wayland and tells only
//! shortcuts. It is a program of its own that somebody has to allow first, with
//! `swoomo allow-keys`.

use crate::keymap::Keymap;
use std::io::{BufRead, BufReader};
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use swoomo_keys::Held;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_keyboard, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use xkbcommon_dl::{xkb_context_flags, xkb_keymap_compile_flags, xkb_keymap_format, xkbcommon_option};

/// Where `swoomo allow-keys` puts it. Only there it may read the keyboard.
pub const ALLOWED: &str = "/usr/local/lib/swoomo/swoomo-keys";

/// Whether somebody has allowed it here. Starts it for a moment, which is the only
/// sure test.
pub fn may_hear_keys() -> bool {
    Keys::start(false).is_some()
}

pub struct Keys {
    child: Child,
    lines: Receiver<String>,
    keymap: Keymap,
    alone: bool,
}

impl Keys {
    /// `None` when the keyboard may not be read here.
    pub fn start(alone: bool) -> Option<Self> {
        // Tests have a made-up one.
        let program = std::env::var_os("SWOOMO_KEYS").map_or(PathBuf::from(ALLOWED), PathBuf::from);
        let mut c = Command::new(program);
        c.args(alone.then_some("--alone"));
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let out = child.stdout.take()?;
        let (tx, lines) = channel();
        let mut this = Self { child, lines, keymap: Keymap::default(), alone };
        std::thread::Builder::new()
            .name("keys".into())
            .spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        // The number says how it speaks. An old one may lie there still.
        if this.lines.recv_timeout(Duration::from_secs(2)).ok()? != "ready 1" {
            return None;
        }
        this.keymap = keymap().unwrap_or_default();
        Some(this)
    }

    /// New shortcuts, and when they were pressed.
    pub fn take(&mut self) -> Vec<(i64, Vec<String>)> {
        self.lines.try_iter().filter_map(|l| parse(&l, &self.keymap, self.alone)).collect()
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        // It ends when this closes. It may belong to a group that we do not, but
        // it is still our child.
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// "keys <time> <numbers>". The keymap knows more about them than the helper,
/// for example that Alt writes letters here, so the rule is asked once more.
fn parse(line: &str, map: &Keymap, alone: bool) -> Option<(i64, Vec<String>)> {
    let mut parts = line.strip_prefix("keys ")?.split(' ');
    let t = parts.next()?.parse().ok()?;
    let codes = parts.map(|p| p.parse().ok()).collect::<Option<Vec<u32>>>()?;
    let (key, with) = codes.split_last()?;
    let mut held = Held::default();
    for w in with {
        map.press(&mut held, *w, 0, alone);
    }
    // Nobody tells a window without the keyboard which layout is in use. The
    // first one is the one from the settings.
    Some((t, map.press(&mut held, *key, 0, alone)?))
}

/// The desktop gives every program the keymap, also one without a window.
struct Asking(Option<(OwnedFd, u32)>);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Asking {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_seat::WlSeat, ()> for Asking {
    fn event(_: &mut Self, seat: &wl_seat::WlSeat, e: wl_seat::Event, (): &(), _: &Connection, queue: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = e
            && c.contains(wl_seat::Capability::Keyboard)
        {
            seat.get_keyboard(queue, ());
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Asking {
    fn event(this: &mut Self, _: &wl_keyboard::WlKeyboard, e: wl_keyboard::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_keyboard::Event::Keymap { format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1), fd, size } = e {
            this.0 = Some((fd, size));
        }
    }
}

fn keymap() -> Option<Keymap> {
    let conn = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<Asking>(&conn).ok()?;
    let _seat: wl_seat::WlSeat = globals.bind(&queue.handle(), 1..=5, ()).ok()?;
    let mut got = Asking(None);
    // The seat says what it has, and then the keyboard comes.
    queue.roundtrip(&mut got).ok()?;
    queue.roundtrip(&mut got).ok()?;
    let (fd, size) = got.0?;
    read(&text(&fd, size as usize)?)
}

/// The text of the keymap, with the zero at its end.
fn text(fd: &OwnedFd, size: usize) -> Option<Vec<u8>> {
    use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
    // A keymap has some 60 kB.
    if !(1..=8 << 20).contains(&size) || std::fs::metadata(format!("/proc/self/fd/{}", fd.as_raw_fd())).ok()?.len() < size as u64 {
        return None;
    }
    // SAFETY: a new place, only for reading, and as long as the file is. It is
    // copied and given back at once.
    let mut all = unsafe {
        let at = mmap(std::ptr::null_mut(), size, ProtFlags::READ, MapFlags::PRIVATE, fd, 0).ok()?;
        let all = std::slice::from_raw_parts(at.cast::<u8>(), size).to_vec();
        let _ = munmap(at, size);
        all
    };
    let end = all.iter().position(|b| *b == 0).unwrap_or(all.len());
    all.truncate(end);
    all.push(0);
    Some(all)
}

fn read(text: &[u8]) -> Option<Keymap> {
    let x = xkbcommon_option()?;
    let mut map = Keymap::default();
    // SAFETY: `text` ends with a zero. Everything made here is given back here,
    // and `symbols` belongs to the keymap.
    unsafe {
        let context = (x.xkb_context_new)(xkb_context_flags::XKB_CONTEXT_NO_FLAGS);
        if context.is_null() {
            return None;
        }
        let keys = (x.xkb_keymap_new_from_string)(context, text.as_ptr().cast(), xkb_keymap_format::XKB_KEYMAP_FORMAT_TEXT_V1, xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS);
        if !keys.is_null() {
            // The kernel's numbers begin 8 lower.
            for code in 1..=248 {
                let of = |layout, level| {
                    let mut symbols = std::ptr::null();
                    let n = (x.xkb_keymap_key_get_syms_by_level)(keys, code + 8, layout, level, &raw mut symbols);
                    if n > 0 && !symbols.is_null() { *symbols } else { 0 }
                };
                let layouts = (x.xkb_keymap_num_layouts_for_key)(keys, code + 8);
                if layouts > 0 {
                    map.insert(code, (0..layouts).map(|l| [of(l, 0), of(l, 1)]).collect());
                }
            }
            (x.xkb_keymap_unref)(keys);
        }
        (x.xkb_context_unref)(context);
    }
    Some(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c10_only_shortcuts_are_read() {
        let map = Keymap::default();
        let of = |line, alone| parse(line, &map, alone).map(|(t, k)| (t, k.join("+")));
        assert_eq!(of("keys 5 29 42 25", false), Some((5, "Ctrl+Shift+P".into())));
        assert_eq!((of("keys 5 1", true), of("keys 5 1", false)), (Some((5, "Esc".into())), None));
        // A letter must not come through, whoever sends it.
        for bad in ["keys 5 30", "keys 5 42 30", "keys 5 100 29 30", "keys 5 29", "keys 5", "keys x 29 30", "keys 5 29 x", "ready 1", ""] {
            assert_eq!(of(bad, true), None, "{bad}");
        }
    }
}

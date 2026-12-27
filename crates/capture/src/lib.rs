//! Captures a screen or window, its cursor, clicks and shortcuts.
//!
//! Every backend sends the same `Captured` values, stamped with
//! `CLOCK_MONOTONIC` nanoseconds. The cursor is no part of the picture, unless
//! `has_pointer` says so.

mod fake;
mod frame;
mod keymap;
pub mod portal;
pub mod x11;

pub use fake::{Fake, read_marker};
pub use frame::{Buffers, Frame};

use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone)]
pub enum Captured {
    /// Only sent when the picture changed.
    Frame(Frame),
    /// A picture was lost because every buffer was still being encoded.
    Dropped { t: i64 },
    /// Position in picture pixels, and which image the pointer shows.
    Cursor { t: i64, x: f32, y: f32, serial: u64 },
    /// The pointer left the picture or is hidden.
    CursorHidden { t: i64 },
    /// Sent before the first `Cursor` that uses it.
    CursorImage(CursorImage),
    Click { t: i64, button: u8 },
    /// C10. A shortcut, such as "Ctrl" and "S". Never what somebody types.
    Keys { t: i64, keys: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorImage {
    pub serial: u64,
    pub width: u32,
    pub height: u32,
    pub hot_x: i32,
    pub hot_y: i32,
    /// Straight (not premultiplied) alpha.
    pub rgba: Vec<u8>,
}

/// Why a capture ended by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// `stop` was set.
    Stopped,
    /// The window was closed or the screen was unplugged.
    SourceGone,
}

pub trait CaptureBackend: Send {
    /// Whether clicks will be reported.
    fn has_clicks(&self) -> bool;

    /// C1. False if the pointer is a part of the pictures, because this desktop cannot
    /// tell where it is.
    fn has_pointer(&self) -> bool {
        true
    }

    /// C10. From now on, `run` reports shortcuts, and with `alone` also the few
    /// keys that write nothing. False if that does not work here.
    fn hear_keys(&mut self, _alone: bool) -> bool {
        false
    }

    /// Captures until `stop` is set or the source disappears. `out` runs on
    /// the capture thread, so it must return quickly.
    fn run(&mut self, out: &mut dyn FnMut(Captured), stop: &AtomicBool) -> anyhow::Result<End>;
}

pub fn now_ns() -> i64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}

/// Steady 60 fps deadlines. Late ones are skipped, never bunched together.
struct Ticker {
    step: i64,
    due: i64,
}

impl Ticker {
    fn new(fps: u32) -> Self {
        Self { step: 1_000_000_000 / i64::from(fps), due: now_ns() }
    }

    fn wait(&mut self) {
        self.due += self.step;
        let left = self.due - now_ns();
        if left > 0 {
            std::thread::sleep(std::time::Duration::from_nanos(left as u64));
        } else {
            self.due += -left / self.step * self.step;
        }
    }
}

/// Every new size starts a new section, but a window passes through many sizes
/// while it is dragged or animated. Waits until the size settles.
#[derive(Default)]
struct Size {
    current: Option<(u32, u32)>,
    /// The next size, when it appeared, and when the change began.
    next: Option<((u32, u32), i64, i64)>,
}

impl Size {
    const SETTLED_NS: i64 = 200_000_000;
    const LONGEST_NS: i64 = 500_000_000;

    /// Whether to record a picture of this size now.
    fn accept(&mut self, size: (u32, u32), now: i64) -> bool {
        let Some(current) = self.current else {
            self.current = Some(size);
            return true;
        };
        if size == current {
            self.next = None;
            return true;
        }
        let (seen, began) = match self.next {
            Some((s, seen, began)) if s == size => (seen, began),
            Some((_, _, began)) => (now, began),
            None => (now, now),
        };
        self.next = Some((size, seen, began));
        let done = now - seen >= Self::SETTLED_NS || now - began >= Self::LONGEST_NS;
        if done {
            (self.current, self.next) = (Some(size), None);
        }
        done
    }
}

/// Premultiplied to straight alpha, as PNG needs it.
fn straight([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    let alpha = u32::from(a);
    let c = |v: u8| (u32::from(v) * 255 + alpha / 2).checked_div(alpha).unwrap_or(0).min(255) as u8;
    [c(r), c(g), c(b), a]
}

/// One picture of the source, as RGBA. For choosing an area.
pub struct Still {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Takes the first picture and stops. The backend cannot be used again.
pub fn still(mut from: impl CaptureBackend) -> anyhow::Result<Still> {
    let stop = AtomicBool::new(false);
    let mut found = None;
    from.run(
        &mut |c| {
            if let (Captured::Frame(f), None) = (c, &found) {
                let rows = f.data().chunks(f.stride).take(f.height as usize);
                let rgba = rows.flat_map(|r| r[..f.width as usize * 4].as_chunks::<4>().0).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
                found = Some(Still { width: f.width, height: f.height, rgba });
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        },
        &stop,
    )?;
    found.ok_or_else(|| anyhow::anyhow!("the screen sent no picture"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_colours_lose_premultiplication() {
        assert_eq!(straight([0x10, 0x20, 0x30, 0xff]), [0x10, 0x20, 0x30, 0xff]);
        assert_eq!(straight([0x40, 0x40, 0x40, 0x80]), [0x80, 0x80, 0x80, 0x80]);
        assert_eq!(straight([0; 4]), [0; 4]);
    }

    #[test]
    fn a_new_size_is_used_once_it_settles() {
        let ms = |v: i64| v * 1_000_000;
        let mut s = Size::default();
        assert!(s.accept((100, 100), 0));
        // An animation, one size per 20 ms, then still.
        for i in 1..=8u32 {
            assert!(!s.accept((100 + i, 100), ms(20 * i64::from(i))));
        }
        assert!(!s.accept((108, 100), ms(300)));
        assert!(s.accept((108, 100), ms(361)));
        assert!(s.accept((108, 100), ms(362)));
        // A long drag still shows a new size twice a second.
        let shown = (0..100u32).filter(|i| s.accept((200 + i, 100), ms(1000 + 20 * i64::from(*i)))).count();
        assert!((3..=4).contains(&shown), "{shown}");
        // Changing back at once is not a new size.
        let mut s = Size::default();
        assert!(s.accept((5, 5), 0) && !s.accept((6, 6), ms(10)) && s.accept((5, 5), ms(20)));
    }
}

use crate::{Buffers, CaptureBackend, Captured, CursorImage, End, Ticker, now_ns};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// A generated screen for tests. Each picture carries its own number, which
/// `read_marker` reads back after encoding.
#[derive(Debug, Clone)]
pub struct Fake {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Of every 120 frames, this many at the end stay unchanged. The pointer
    /// rests, too.
    pub still: u32,
    /// Changes to this size after a number of frames, like a resized window.
    pub resize: Option<(u32, u32, u32)>,
    /// Fills the picture with noise, which H.264 cannot encode in time.
    pub noise: bool,
    /// C10. Presses Ctrl+S and others in turn, one in a second.
    pub keys: bool,
    /// C1. False imitates a desktop that cannot say where the pointer is.
    pub pointer: bool,
}

impl Default for Fake {
    fn default() -> Self {
        Self { width: 640, height: 360, fps: 60, still: 0, resize: None, noise: false, keys: false, pointer: true }
    }
}

const BITS: usize = 24;
/// Each bit is a block this many pixels wide and high, so it survives encoding.
const BLOCK: usize = 16;

fn draw(out: &mut [u8], w: usize, h: usize, number: u32, noise: bool) {
    let mut seed = number | 1;
    for (i, p) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let v = if noise {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        } else {
            40 + ((i % w + i / w + number as usize * 2) / 8 % 16) as u8
        };
        *p = [v, v / 2, 60, 0];
    }
    for bit in 0..BITS {
        let v = if number >> bit & 1 == 1 { 255 } else { 0 };
        for y in 0..BLOCK.min(h) {
            for x in bit * BLOCK..((bit + 1) * BLOCK).min(w) {
                out[(y * w + x) * 4..][..4].copy_from_slice(&[v, v, v, 0]);
            }
        }
    }
}

/// The number drawn into a fake picture, from its BGRx pixels.
pub fn read_marker(data: &[u8], stride: usize) -> u32 {
    (0..BITS).fold(0, |n, bit| {
        let at = BLOCK / 2 * stride + (bit * BLOCK + BLOCK / 2) * 4;
        n | u32::from(data.get(at + 1).is_some_and(|v| *v > 127)) << bit
    })
}

impl CaptureBackend for Fake {
    fn has_clicks(&self) -> bool {
        true
    }

    fn has_pointer(&self) -> bool {
        self.pointer
    }

    fn hear_keys(&mut self, _: bool) -> bool {
        self.keys = true;
        true
    }

    fn run(&mut self, out: &mut dyn FnMut(Captured), stop: &AtomicBool) -> anyhow::Result<End> {
        let most = self.resize.map_or((0, 0), |(_, w, h)| (w, h));
        let size = (self.width * self.height).max(most.0 * most.1) as usize * 4;
        let buffers = Buffers::new((0..10).map(|_| vec![0u8; size]));
        let rgba = [255, 255, 255, 255].repeat(16 * 16);
        if self.pointer {
            out(Captured::CursorImage(CursorImage { serial: 1, width: 16, height: 16, hot_x: 2, hot_y: 2, rgba }));
        }
        let mut tick = Ticker::new(self.fps);
        let mut number = 0u32;
        while !stop.load(Relaxed) {
            let t = now_ns();
            let (w, h) = match self.resize {
                Some((after, w, h)) if number >= after => (w, h),
                _ => (self.width, self.height),
            };
            let still = number % 120 >= 120 - self.still;
            if !still {
                match buffers.take() {
                    Some(mut b) => {
                        let (w, h) = (w as usize, h as usize);
                        draw(&mut b[..w * h * 4], w, h, number, self.noise);
                        out(Captured::Frame(buffers.lend(b, t, w as u32, h as u32, w * 4)));
                    }
                    None => out(Captured::Dropped { t }),
                }
            }
            if !still && self.pointer {
                let (x, y) = ((number * 3 % w) as f32, (number % h) as f32);
                out(Captured::Cursor { t, x, y, serial: 1 });
            }
            if number % 60 == 30 && self.pointer {
                out(Captured::Click { t, button: 1 });
            }
            if self.keys && number % 60 == 45 {
                let all: [&[&str]; 4] = [&["Ctrl", "S"], &["Ctrl", "Shift", "P"], &["Alt", "Tab"], &["Ctrl", "C"]];
                out(Captured::Keys { t, keys: all[number as usize / 60 % 4].iter().map(|k| (*k).to_owned()).collect() });
            }
            number += 1;
            tick.wait();
        }
        Ok(End::Stopped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_read_back() {
        let mut b = vec![0; 640 * 360 * 4];
        for n in [0, 1, 0x5a5a5a, 0xffffff] {
            for noise in [false, true] {
                draw(&mut b, 640, 360, n, noise);
                assert_eq!(read_marker(&b, 640 * 4), n);
            }
        }
    }

    #[test]
    fn runs_in_real_time_and_pauses_when_still() {
        let stop = AtomicBool::new(false);
        let (mut frames, mut cursors, mut clicks) = (vec![], 0, 0);
        let mut fake = Fake { still: 60, ..Fake::default() };
        fake.run(
            &mut |c| match c {
                Captured::Frame(f) => frames.push((f.t, read_marker(f.data(), f.stride))),
                Captured::Cursor { .. } => {
                    cursors += 1;
                    stop.store(cursors == 61, Relaxed);
                }
                Captured::Click { .. } => clicks += 1,
                _ => {}
            },
            &stop,
        )
        .unwrap();
        assert_eq!((frames.len(), cursors, clicks), (61, 61, 2));
        assert!(frames[..60].iter().enumerate().all(|(i, f)| f.1 == i as u32) && frames[60].1 == 120);
        for (from, to) in [(0, 59), (59, 60)] {
            let took = frames[to].0 - frames[from].0;
            assert!((900_000_000..1_300_000_000).contains(&took), "{from} to {to} took {took} ns");
        }
    }
}

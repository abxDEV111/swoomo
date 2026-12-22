//! Shared by the Phase 0 spikes: clock, output files and the on-screen marker.
//!
//! The test target draws its frame number and click count as black and white
//! cells. Capture programs read them back, which shows exactly which target
//! frame each captured frame holds and when a click became visible.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

pub fn now_ns() -> i64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}

/// `target/spikes/<run>`, where the run name comes from `SPIKE_RUN`.
pub fn run_dir() -> anyhow::Result<PathBuf> {
    let run = std::env::var("SPIKE_RUN").unwrap_or_else(|_| "default".into());
    let dir = Path::new("target/spikes").join(run);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub struct Csv(BufWriter<File>);

impl Csv {
    pub fn create(dir: &Path, name: &str, header: &str) -> anyhow::Result<Self> {
        let mut w = BufWriter::new(File::create(dir.join(name))?);
        writeln!(w, "{header}")?;
        Ok(Self(w))
    }
    pub fn row(&mut self, args: std::fmt::Arguments) -> anyhow::Result<()> {
        self.0.write_fmt(args)?;
        self.0.write_all(b"\n")?;
        Ok(())
    }
    pub fn flush(&mut self) -> anyhow::Result<()> {
        Ok(self.0.flush()?)
    }
}

pub fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> anyhow::Result<()> {
    let mut e = png::Encoder::new(BufWriter::new(File::create(path)?), w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()?.write_image_data(rgba)?;
    Ok(())
}

pub const CELL: usize = 16;
pub const MARK_X: usize = 64;
pub const MARK_Y: usize = 64;
const BITS: usize = 40;
const MAGIC: u64 = 0xA5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marker {
    pub frame: u16,
    pub clicks: u8,
}

impl Marker {
    /// 8 bits magic, 16 bits frame, 8 bits clicks, 8 bits checksum.
    fn encode(self) -> u64 {
        let body = (MAGIC << 24) | ((self.frame as u64) << 8) | self.clicks as u64;
        (body << 8) | checksum(body)
    }

    /// Draws into a tightly packed 0RGB buffer. Does nothing if it cannot fit.
    pub fn draw(self, buf: &mut [u32], width: usize, height: usize) {
        if width < MARK_X + BITS * CELL || height < MARK_Y + CELL {
            return;
        }
        let code = self.encode();
        for bit in 0..BITS {
            let on = code >> (BITS - 1 - bit) & 1 == 1;
            let color = if on { 0x00ff_ffff } else { 0 };
            for y in MARK_Y..MARK_Y + CELL {
                let start = y * width + MARK_X + bit * CELL;
                buf[start..start + CELL].fill(color);
            }
        }
    }

    /// Reads from 4-byte pixels. Returns `None` if the marker is absent or torn.
    pub fn read(data: &[u8], stride: usize) -> Option<Self> {
        let mut code = 0u64;
        for bit in 0..BITS {
            let x = MARK_X + bit * CELL + CELL / 2;
            // Byte 1 is green in both BGRx and RGBx.
            let g = *data.get((MARK_Y + CELL / 2) * stride + x * 4 + 1)?;
            code = code << 1 | (g > 127) as u64;
        }
        let body = code >> 8;
        (body >> 24 == MAGIC && checksum(body) == code & 0xff)
            .then_some(Self { frame: (body >> 8) as u16, clicks: body as u8 })
    }
}

fn checksum(body: u64) -> u64 {
    body.to_le_bytes().iter().fold(0x5Au8, |a, b| a.rotate_left(3) ^ b) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_round_trip_and_rejects_damage() {
        let (w, h) = (1920, 200);
        for m in [
            Marker { frame: 0, clicks: 0 },
            Marker { frame: 65535, clicks: 255 },
            Marker { frame: 1234, clicks: 7 },
        ] {
            let mut px = vec![0x0020_2020u32; w * h];
            assert_eq!(read(&px, w), None);
            m.draw(&mut px, w, h);
            assert_eq!(read(&px, w), Some(m));
            for y in MARK_Y..MARK_Y + CELL {
                px[y * w + MARK_X + 20 * CELL..][..CELL].iter_mut().for_each(|p| *p ^= 0xff_ffff);
            }
            assert_eq!(read(&px, w), None);
        }
    }

    fn read(px: &[u32], w: usize) -> Option<Marker> {
        let bytes: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
        Marker::read(&bytes, w * 4)
    }
}

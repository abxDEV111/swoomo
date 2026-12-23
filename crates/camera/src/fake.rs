use crate::{Shot, now_ns};
use anyhow::bail;
use std::path::PathBuf;
use std::time::Duration;
use swoomo_media::{Image, JpegEncoder};

/// A made-up camera with a friendly face. Every picture carries its number.
#[derive(Debug, Clone, PartialEq)]
pub struct Fake {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Pulls the plug after this many pictures.
    pub unplug: Option<u32>,
    /// Another program writes into this file when the picture should be white:
    /// from and until, in nanoseconds.
    pub flash: Option<PathBuf>,
}

impl Default for Fake {
    fn default() -> Self {
        Self { width: 1280, height: 720, fps: 30, unplug: None, flash: None }
    }
}

const BITS: u32 = 24;
const BLOCK: u32 = 8;

impl Fake {
    /// Lets tests of the whole program use a made-up camera.
    pub fn from_env() -> Option<Self> {
        let v = std::env::var("SWOOMO_FAKE_CAMERA").ok().filter(|v| !v.is_empty())?;
        let (unplug, flash) = (v.strip_prefix("unplug:").and_then(|n| n.parse().ok()), v.strip_prefix("flash:").map(PathBuf::from));
        Some(Self { unplug, flash, ..Self::default() })
    }

    pub(crate) fn start(self) -> anyhow::Result<Running> {
        let image = Image { data: vec![0; (self.width * self.height * 4) as usize], width: self.width, height: self.height };
        let mut face = image.clone();
        paint(&mut face);
        Ok(Running { encoder: JpegEncoder::new(85)?, image, face, number: 0, due: now_ns(), fake: self })
    }
}

pub(crate) struct Running {
    fake: Fake,
    encoder: JpegEncoder,
    image: Image,
    /// Painted once. A real camera costs little, so this one must not either.
    face: Image,
    number: u32,
    due: i64,
}

impl Running {
    pub fn fps(&self) -> f32 {
        self.fake.fps as f32
    }

    pub fn next(&mut self) -> anyhow::Result<Option<Shot>> {
        if self.fake.unplug.is_some_and(|n| self.number >= n) {
            bail!("the camera was unplugged");
        }
        // A little slower with flashes. They come every 2 seconds, and would
        // always meet the same moment between two pictures otherwise.
        let slower = if self.fake.flash.is_some() { 370_000 } else { 0 };
        let step = 1_000_000_000 / i64::from(self.fake.fps) + slower;
        self.due += step;
        let left = self.due - now_ns();
        if left > 0 {
            std::thread::sleep(Duration::from_nanos(left as u64));
        } else {
            let late = -left / step;
            (self.due, self.number) = (self.due + late * step, self.number + late as u32);
        }
        let t = now_ns();
        let white = self.fake.flash.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|s| {
            let v: Vec<i64> = s.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            v.len() == 2 && (v[0]..v[1]).contains(&t)
        });
        if white {
            self.image.data.fill(255);
        } else {
            draw(&mut self.image, &self.face, self.number, self.fake.flash.is_some());
        }
        self.number += 1;
        Ok(Some(Shot { t, jpeg: self.encoder.encode(&self.image.as_picture())? }))
    }
}

/// Someone who sways slowly. With `dark`, nobody is there.
fn draw(out: &mut Image, face: &Image, number: u32, dark: bool) {
    if dark {
        out.data.fill(0);
        return;
    }
    // The background is the same from left to right, so turning each row
    // around moves only the face.
    let sway = (number as f32 / 30.0).sin() * out.height as f32 * 0.03;
    let by = sway.round().rem_euclid(out.width as f32) as usize * 4;
    let row = out.width as usize * 4;
    for (to, from) in out.data.chunks_exact_mut(row).zip(face.data.chunks_exact(row)) {
        to[by..].copy_from_slice(&from[..row - by]);
        to[..by].copy_from_slice(&from[row - by..]);
    }
    for bit in 0..BITS.min(out.width / BLOCK) {
        let v = if number >> bit & 1 == 1 { 255 } else { 0 };
        for (x, y) in (0..BLOCK * BLOCK).map(|i| (bit * BLOCK + i % BLOCK, i / BLOCK)) {
            let at = ((y * out.width + x) * 4) as usize;
            out.data[at..at + 3].fill(v);
        }
    }
}

fn paint(out: &mut Image) {
    let (w, h) = (out.width as f32, out.height as f32);
    let (cx, cy, r) = (w * 0.5, h * 0.42, h * 0.2);
    let blend = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)) };
    for (y, row) in out.data.chunks_exact_mut(out.width as usize * 4).enumerate() {
        let fy = y as f32 + 0.5;
        for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let fx = x as f32 + 0.5;
            // Blue, green, red.
            let mut c = blend([168.0, 138.0, 96.0], [120.0, 92.0, 62.0], fy / h);
            let oval = |ox: f32, oy: f32, rx: f32, ry: f32| (1.0 - ((fx - ox) / rx).hypot((fy - oy) / ry)) * rx.min(ry);
            c = blend(c, [96.0, 110.0, 214.0], oval(cx, h * 1.02, h * 0.42, h * 0.36));
            c = blend(c, [44.0, 52.0, 74.0], oval(cx, cy - r * 0.12, r * 1.06, r * 1.12));
            c = blend(c, [150.0, 184.0, 232.0], oval(cx, cy + r * 0.1, r * 0.86, r));
            for side in [-1.0, 1.0] {
                c = blend(c, [40.0, 40.0, 48.0], oval(cx + side * r * 0.32, cy, r * 0.09, r * 0.12));
            }
            let smile = oval(cx, cy + r * 0.38, r * 0.4, r * 0.32).min(-oval(cx, cy + r * 0.28, r * 0.46, r * 0.32));
            c = blend(c, [70.0, 60.0, 150.0], smile);
            *p = [c[0] as u8, c[1] as u8, c[2] as u8, 0];
        }
    }
}

/// The number in a made-up picture.
pub fn read_marker(i: &Image) -> u32 {
    (0..BITS).fold(0, |n, bit| {
        let at = ((BLOCK / 2 * i.width + bit * BLOCK + BLOCK / 2) * 4 + 1) as usize;
        n | u32::from(i.data.get(at).is_some_and(|v| *v > 127)) << bit
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Choice};
    use swoomo_media::JpegDecoder;

    #[test]
    fn r5_the_made_up_camera_runs_in_real_time_until_it_is_unplugged() {
        let mut c = Camera::open(&Choice::Fake(Fake { unplug: Some(30), ..Fake::default() })).unwrap();
        assert_eq!((c.width, c.height, c.fps()), (1280, 720, Some(30.0)));
        let (mut d, mut image, mut shots) = (JpegDecoder::new().unwrap(), Image::default(), vec![]);
        let why = loop {
            match c.shot() {
                Ok(s) => shots.extend(s),
                Err(e) => break e.to_string(),
            }
        };
        assert!(why.contains("unplugged"));
        for s in &shots {
            d.decode(&s.jpeg, &mut image).unwrap();
            let n = read_marker(&image);
            let off = s.t - shots[0].t - i64::from(n) * 1_000_000_000 / 30;
            assert!(off.abs() < 40_000_000, "picture {n} is {off} ns off");
        }
        assert!(shots.windows(2).all(|s| s[0].t < s[1].t));
    }
}

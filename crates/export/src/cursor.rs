use crate::picture::Place;
use anyhow::ensure;
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use swoomo_media::Image;
use swoomo_project::{Event, Project};

struct Picture {
    width: usize,
    height: usize,
    hot: (f32, f32),
    rgba: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Sample {
    t: i64,
    /// Position and image, or hidden.
    at: Option<(f32, f32, u32)>,
}

/// Draws the pointer where it was, in its own size.
pub struct Cursor {
    pictures: HashMap<u32, Picture>,
    samples: Vec<Sample>,
    /// The last sample at or before the time asked for.
    now: usize,
}

/// Movements between samples closer than this are filled in. Longer gaps mean
/// that the pointer rested and then jumped.
const JOIN_NS: i64 = 60_000_000;

impl Cursor {
    pub fn new(project: &Project, events: &[Event]) -> anyhow::Result<Self> {
        let (mut pictures, mut samples) = (HashMap::new(), vec![]);
        for e in events {
            match *e {
                Event::Cursor { t, x, y, image } => samples.push(Sample { t, at: Some((x, y, image)) }),
                Event::CursorHidden { t } => samples.push(Sample { t, at: None }),
                Event::CursorImage { image, hot_x, hot_y, .. } => {
                    // A missing picture hides the pointer and nothing else.
                    if let Ok(p) = load(&project.cursor_image(image), (hot_x as f32, hot_y as f32)) {
                        pictures.insert(image, p);
                    }
                }
                _ => {}
            }
        }
        samples.sort_by_key(|s| s.t);
        Ok(Self { pictures, samples, now: 0 })
    }

    /// Position on the recording and image at time `t`, which only moves on.
    fn at(&mut self, t: i64) -> Option<(f32, f32, u32)> {
        while self.samples.get(self.now + 1).is_some_and(|s| s.t <= t) {
            self.now += 1;
        }
        let a = self.samples.get(self.now).filter(|s| s.t <= t)?;
        let (x, y, image) = a.at?;
        let next = self.samples.get(self.now + 1).filter(|b| b.t - a.t < JOIN_NS);
        let Some((b, (bx, by, _))) = next.and_then(|b| Some((b, b.at?))) else { return Some((x, y, image)) };
        let part = (t - a.t) as f32 / (b.t - a.t).max(1) as f32;
        Some((x + (bx - x) * part, y + (by - y) * part, image))
    }

    pub fn draw(&mut self, t: i64, place: &Place, out: &mut Image) {
        let Some((x, y, image)) = self.at(t) else { return };
        let Some(p) = self.pictures.get(&image) else { return };
        let left = (x - place.from.0 - p.hot.0) * place.scale + place.to.0;
        let top = (y - place.from.1 - p.hot.1) * place.scale + place.to.1;
        // Whole pixels keep an unscaled pointer sharp.
        let (left, top) = (left.round() as i64, top.round() as i64);
        let (w, h) = ((p.width as f32 * place.scale).ceil() as i64, (p.height as f32 * place.scale).ceil() as i64);
        let (width, height) = (i64::from(out.width), i64::from(out.height));
        for oy in top.max(0)..(top + h).min(height) {
            for ox in left.max(0)..(left + w).min(width) {
                let Some([r, g, b, a]) = p.sample((ox - left) as f32 / place.scale, (oy - top) as f32 / place.scale) else {
                    continue;
                };
                let d = &mut out.data[((oy * width + ox) * 4) as usize..][..3];
                for (d, s) in d.iter_mut().zip([b, g, r]) {
                    *d = (f32::from(*d) + (s - f32::from(*d)) * a).round() as u8;
                }
            }
        }
    }
}

impl Picture {
    /// Smoothly blended colour, with alpha from 0.0 to 1.0.
    fn sample(&self, x: f32, y: f32) -> Option<[f32; 4]> {
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let (mut sum, mut alpha) = ([0f32; 3], 0f32);
        for (dx, dy, part) in [(0, 0, (1. - fx) * (1. - fy)), (1, 0, fx * (1. - fy)), (0, 1, (1. - fx) * fy), (1, 1, fx * fy)] {
            let (px, py) = (x0 + dx, y0 + dy);
            if part == 0.0 || px >= self.width || py >= self.height {
                continue;
            }
            let p = &self.rgba[(py * self.width + px) * 4..][..4];
            let a = f32::from(p[3]) / 255.0 * part;
            alpha += a;
            for (s, v) in sum.iter_mut().zip(p) {
                *s += f32::from(*v) * a;
            }
        }
        (alpha > 0.0).then(|| [sum[0] / alpha, sum[1] / alpha, sum[2] / alpha, alpha])
    }
}

fn load(path: &std::path::Path, hot: (f32, f32)) -> anyhow::Result<Picture> {
    let mut d = png::Decoder::new(BufReader::new(File::open(path)?));
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = d.read_info()?;
    let (width, height) = (r.info().width as usize, r.info().height as usize);
    ensure!(width <= 1024 && height <= 1024, "this cursor is too large");
    let mut rgba = vec![0; width * height * 4];
    let info = r.next_frame(&mut rgba)?;
    ensure!(info.color_type == png::ColorType::Rgba, "unexpected cursor format");
    Ok(Picture { width, height, hot, rgba })
}

use anyhow::{Context, ensure};
use fast_image_resize::images::{Image as Pixels, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use std::cell::RefCell;
use swoomo_media::{Decoder, Image, MkvReader, Packet};
use swoomo_project::{Project, Rect, Section};

/// Plays one section's pictures in step with the output.
pub struct SectionVideo {
    reader: MkvReader,
    decoder: Decoder,
    next: Option<Packet>,
    image: Image,
    /// The true size. H.264 pads odd sizes by one pixel.
    size: (u32, u32),
}

/// Pictures up to half a frame ahead count as now. Capture times wobble by a
/// few milliseconds, and without this some would show twice and others never.
const AHEAD_NS: i64 = 8_000_000;

impl SectionVideo {
    pub fn open(project: &Project, s: &Section) -> anyhow::Result<Self> {
        let mut reader = MkvReader::open(&project.media(&s.screen)?)?;
        let decoder = Decoder::new(reader.codec, &reader.private)?;
        let next = reader.next_packet()?;
        ensure!(next.is_some(), "{} has no pictures", s.screen);
        let mut this = Self { reader, decoder, next, image: Image::default(), size: (s.width, s.height) };
        this.step()?;
        Ok(this)
    }

    fn step(&mut self) -> anyhow::Result<()> {
        if let Some(p) = self.next.take() {
            self.decoder.decode(&p.data, &mut self.image)?;
            let (w, h) = self.size;
            ensure!(w > 0 && h > 0 && w <= self.image.width && h <= self.image.height, "a picture has the wrong size");
            self.next = self.reader.next_packet()?;
        }
        Ok(())
    }

    /// Moves to the picture shown `t` after the section's start.
    pub fn advance(&mut self, t: i64) -> anyhow::Result<()> {
        while self.next.as_ref().is_some_and(|p| p.t <= t + AHEAD_NS) {
            self.step()?;
        }
        Ok(())
    }

    pub fn current(&self) -> (&Image, (u32, u32)) {
        (&self.image, self.size)
    }
}

/// Where the recording sits in the output: output = (source - from) * scale + to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub from: (f32, f32),
    pub scale: f32,
    pub to: (f32, f32),
}

/// The output picture. All sections are fitted into it.
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    crop: Option<Rect>,
    resizer: RefCell<Resizer>,
}

impl Canvas {
    pub fn new(width: u32, height: u32, crop: Option<Rect>) -> Self {
        // Video needs even sizes. Dropping a pixel keeps everything sharp.
        let even = |v: u32| (v & !1).max(16);
        Self { width: even(width), height: even(height), crop, resizer: RefCell::default() }
    }

    pub fn draw(&self, (src, size): (&Image, (u32, u32)), out: &mut Image) -> anyhow::Result<Place> {
        let (cw, ch) = (self.width as usize, self.height as usize);
        (out.width, out.height) = (self.width, self.height);
        out.data.resize(cw * ch * 4, 0);
        let whole = Rect { x: 0, y: 0, width: size.0, height: size.1 };
        let part = match self.crop {
            Some(c) => overlap(c, whole).context("the chosen area lies outside the picture")?,
            None => whole,
        };
        let stride = src.width as usize * 4;
        // Same size, apart from one dropped pixel: copy without scaling.
        if part.width & !1 == self.width && part.height & !1 == self.height {
            for (y, row) in out.data.chunks_exact_mut(cw * 4).enumerate() {
                let at = (part.y as usize + y) * stride + part.x as usize * 4;
                row.copy_from_slice(&src.data[at..at + cw * 4]);
            }
            return Ok(Place { from: (part.x as f32, part.y as f32), scale: 1.0, to: (0.0, 0.0) });
        }
        let scale = (self.width as f32 / part.width as f32).min(self.height as f32 / part.height as f32);
        let w = ((part.width as f32 * scale).round() as u32).clamp(1, self.width);
        let h = ((part.height as f32 * scale).round() as u32).clamp(1, self.height);
        let (x, y) = ((self.width - w) / 2, (self.height - h) / 2);
        let from = ImageRef::new(src.width, src.height, &src.data, PixelType::U8x4)?;
        let mut small = Pixels::new(w, h, PixelType::U8x4);
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::CatmullRom))
            .use_alpha(false)
            .crop(part.x.into(), part.y.into(), part.width.into(), part.height.into());
        self.resizer.borrow_mut().resize(&from, &mut small, &options)?;
        out.data.fill(0);
        for (i, row) in small.buffer().chunks_exact(w as usize * 4).enumerate() {
            let at = ((y as usize + i) * cw + x as usize) * 4;
            out.data[at..at + row.len()].copy_from_slice(row);
        }
        Ok(Place { from: (part.x as f32, part.y as f32), scale, to: (x as f32, y as f32) })
    }
}

fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let right = a.x.saturating_add(a.width).min(b.x + b.width);
    let bottom = a.y.saturating_add(a.height).min(b.y + b.height);
    (right > x && bottom > y).then(|| Rect { x, y, width: right - x, height: bottom - y })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red goes up with x and green with y.
    fn ramp(w: u32, h: u32) -> Image {
        let data = (0..h).flat_map(|y| (0..w).flat_map(move |x| [0, y as u8, x as u8, 0])).collect();
        Image { data, width: w, height: h }
    }

    fn at(i: &Image, x: u32, y: u32) -> [u8; 4] {
        i.data[((y * i.width + x) * 4) as usize..][..4].try_into().unwrap()
    }

    #[test]
    fn an_area_is_cut_out_exactly() {
        let c = Canvas::new(41, 30, Some(Rect { x: 50, y: 20, width: 41, height: 30 }));
        let mut out = Image::default();
        let p = c.draw((&ramp(200, 100), (200, 100)), &mut out).unwrap();
        assert_eq!((out.width, out.height), (40, 30));
        assert_eq!((at(&out, 0, 0), at(&out, 39, 29)), ([0, 20, 50, 0], [0, 49, 89, 0]));
        assert_eq!(p, Place { from: (50.0, 20.0), scale: 1.0, to: (0.0, 0.0) });
        // An area that lies partly or fully outside, from a damaged project.
        let far = Canvas::new(20, 20, Some(Rect { x: u32::MAX, y: 5, width: 20, height: 20 }));
        assert!(far.draw((&ramp(200, 100), (200, 100)), &mut out).is_err());
    }

    #[test]
    fn another_size_is_fitted_and_centred() {
        let c = Canvas::new(200, 100, None);
        let mut out = Image::default();
        // Half the width, same height: bars left and right.
        let p = c.draw((&ramp(100, 100), (100, 100)), &mut out).unwrap();
        assert_eq!(p, Place { from: (0.0, 0.0), scale: 1.0, to: (50.0, 0.0) });
        assert_eq!((at(&out, 10, 50), at(&out, 190, 50)), ([0; 4], [0; 4]));
        assert_eq!(at(&out, 100, 50), [0, 50, 50, 0]);
        // Twice as large: scaled down.
        let p = c.draw((&ramp(400, 200), (400, 200)), &mut out).unwrap();
        assert_eq!((p.scale, p.to), (0.5, (0.0, 0.0)));
    }
}

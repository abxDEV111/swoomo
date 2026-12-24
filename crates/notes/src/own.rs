//! E19. Own pictures, such as a logo.

use crate::{Painter, shapes};
use anyhow::{Context, ensure};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, imageops::FilterType};
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use swoomo_project::{Note, write_atomic};
use tiny_skia::{FillRule, FilterQuality, IntSize, Paint, Pattern, Pixmap, PremultipliedColorU8, SpreadMode, Transform};

/// Larger ones get smaller when they are added.
const MOST: u32 = 4096;

/// A picture that is in the project now.
#[derive(Debug, Clone, PartialEq)]
pub struct Added {
    /// For `Note::file`.
    pub file: String,
    /// Width by height.
    pub shape: f32,
}

fn read(path: &Path) -> anyhow::Result<DynamicImage> {
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = Limits::default();
    // Someone else's file must not fill the memory.
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(20_000), Some(20_000), Some(800 << 20));
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    // Photos of a phone say which side is up.
    let turned = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(turned);
    Ok(image)
}

/// Copies a picture into the folder of the project, as a PNG. Nothing else that
/// is in the file comes along, such as the place where a photo was taken.
pub fn add_picture(from: &Path, folder: &Path) -> anyhow::Result<Added> {
    let mut image = read(from).with_context(|| format!("cannot read {}", from.display()))?;
    ensure!(image.width() > 0 && image.height() > 0, "the picture is empty");
    if image.width().max(image.height()) > MOST {
        image = image.resize(MOST, MOST, FilterType::CatmullRom);
    }
    let mut png = vec![];
    DynamicImage::ImageRgba8(image.to_rgba8()).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)?;
    std::fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
    let file = (1..).map(|n| format!("{n}.png")).find(|n| !folder.join(n).exists()).context("no free name")?;
    write_atomic(&folder.join(&file), &png)?;
    Ok(Added { file, shape: image.width() as f32 / image.height() as f32 })
}

/// The picture, and smaller ones: each half as large as the one before. Scaling
/// down in one step would leave out most of its pixels.
fn load(path: &Path) -> anyhow::Result<Vec<Pixmap>> {
    let image = read(path)?.to_rgba8();
    let size = IntSize::from_wh(image.width(), image.height()).context("the picture is empty")?;
    let mut data = image.into_raw();
    for p in data.as_chunks_mut::<4>().0 {
        let c = tiny_skia::ColorU8::from_rgba(p[0], p[1], p[2], p[3]).premultiply();
        *p = [c.red(), c.green(), c.blue(), c.alpha()];
    }
    let mut all = vec![Pixmap::from_vec(data, size).context("the picture is empty")?];
    while let Some(half) = all.last().filter(|p| p.width().min(p.height()) >= 4).and_then(half) {
        all.push(half);
    }
    Ok(all)
}

fn half(p: &Pixmap) -> Option<Pixmap> {
    let mut out = Pixmap::new(p.width() / 2, p.height() / 2)?;
    let (from, stride, width) = (p.pixels(), p.width() as usize, out.width() as usize);
    for (i, to) in out.pixels_mut().iter_mut().enumerate() {
        let at = i / width * 2 * stride + i % width * 2;
        let four = [from[at], from[at + 1], from[at + stride], from[at + stride + 1]];
        let mean = |of: fn(PremultipliedColorU8) -> u8| ((four.iter().map(|c| u16::from(of(*c))).sum::<u16>() + 2) / 4) as u8;
        let a = mean(PremultipliedColorU8::alpha);
        let c = |of| mean(of).min(a);
        *to = PremultipliedColorU8::from_rgba(c(PremultipliedColorU8::red), c(PremultipliedColorU8::green), c(PremultipliedColorU8::blue), a)?;
    }
    Some(out)
}

impl Painter {
    /// None if there is no such picture any more.
    fn own(&mut self, file: &str) -> Option<Arc<Vec<Pixmap>>> {
        if let Some(known) = self.pictures.get(file) {
            return Some(known.clone());
        }
        let read = Arc::new(load(&self.folder.join(file)).ok()?);
        self.pictures.insert(file.to_owned(), read.clone());
        Some(read)
    }

    pub(crate) fn picture(&mut self, to: &mut Pixmap, n: &Note, w: f32, h: f32, at: Transform) -> Option<()> {
        let all = self.own(&n.file)?;
        // The smallest one that still has enough pixels.
        let wanted = w * at.sx;
        let p = all.iter().rev().find(|p| p.width() as f32 >= wanted * 0.99).unwrap_or(&all[0]);
        let put = Transform::from_row(w / p.width() as f32, 0.0, 0.0, h / p.height() as f32, -w / 2.0, -h / 2.0);
        let paint = Paint { shader: Pattern::new(p.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, put), anti_alias: true, ..Paint::default() };
        to.fill_path(&shapes::round_box(w, h, n.corners)?, &paint, FillRule::Winding, at, None);
        Some(())
    }
}

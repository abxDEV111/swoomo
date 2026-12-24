//! E19. Own pictures, such as a logo.

use crate::{Painter, shapes};
use anyhow::{Context, ensure};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, imageops::FilterType};
use std::collections::HashSet;
use std::io::{BufRead, Cursor, Seek};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use swoomo_project::{Color, Note, write_atomic};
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
    decode(ImageReader::open(path)?)
}

fn decode<R: BufRead + Seek>(reader: ImageReader<R>) -> anyhow::Result<DynamicImage> {
    let mut reader = reader.with_guessed_format()?;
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
    let (png, shape) = write(read(from).with_context(|| format!("cannot read {}", from.display()))?)?;
    Ok(Added { file: keep(&png, folder)?, shape })
}

/// L13. The same for a picture that came inside of another file.
pub fn clean(picture: &[u8]) -> anyhow::Result<Vec<u8>> {
    write(decode(ImageReader::new(Cursor::new(picture)))?).map(|p| p.0)
}

/// As a PNG that is not too large, and the picture's shape.
fn write(mut image: DynamicImage) -> anyhow::Result<(Vec<u8>, f32)> {
    ensure!(image.width() > 0 && image.height() > 0, "the picture is empty");
    if image.width().max(image.height()) > MOST {
        image = image.resize(MOST, MOST, FilterType::CatmullRom);
    }
    let mut png = vec![];
    DynamicImage::ImageRgba8(image.to_rgba8()).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)?;
    Ok((png, image.width() as f32 / image.height() as f32))
}

/// Two pictures at the same moment must not get the same name.
static ONE_BY_ONE: Mutex<()> = Mutex::new(());

/// The pictures in this folder, with the numbers that are their names.
fn numbered(folder: &Path) -> std::io::Result<Vec<(u32, String)>> {
    let names = std::fs::read_dir(folder)?.flatten().filter_map(|e| e.file_name().into_string().ok());
    Ok(names.filter_map(|n| Some((n.strip_suffix(".png")?.parse().ok()?, n))).collect())
}

/// Puts a finished PNG into the folder, and gives its name there. The same
/// picture twice is only one file.
pub fn keep(png: &[u8], folder: &Path) -> anyhow::Result<String> {
    let _one = ONE_BY_ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let there = || format!("cannot create {}", folder.display());
    std::fs::create_dir_all(folder).with_context(there)?;
    let all = numbered(folder).with_context(there)?;
    let long = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.len() == png.len() as u64);
    let same = |(_, file): &&(u32, String)| long(&folder.join(file)) && std::fs::read(folder.join(file)).is_ok_and(|b| b == png);
    if let Some((_, file)) = all.iter().find(same) {
        return Ok(file.clone());
    }
    // Never a name from before, also not of one that is gone. Open windows
    // remember pictures by their names.
    let file = format!("{}.png", all.iter().map(|a| a.0).max().unwrap_or(0).wrapping_add(1));
    write_atomic(&folder.join(&file), png)?;
    Ok(file)
}

/// Deletes the pictures that are not used any more. The last one stays, or
/// `keep` would give its name to another one. New ones stay too, because someone
/// may be about to use them.
pub fn clear(folder: &Path, used: &HashSet<String>) {
    const NEW: Duration = Duration::from_secs(60);
    let _one = ONE_BY_ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = numbered(folder).unwrap_or_default();
    all.sort_unstable();
    all.pop();
    for path in all.iter().filter(|(_, file)| !used.contains(file)).map(|(_, file)| folder.join(file)) {
        let old = path.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > NEW));
        if old {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// L1. A picture that fills this size, cut at two sides if its shape is another
/// one. Every pixel is opaque: below clear ones are these two colours, from the
/// top left corner to the bottom right one.
pub fn behind(path: &Path, size: (u32, u32), colors: (Color, Color)) -> anyhow::Result<Vec<u8>> {
    fill(read(path)?, size, colors)
}

/// The same for a picture that is inside of another file.
pub fn behind_of(picture: &[u8], size: (u32, u32), colors: (Color, Color)) -> anyhow::Result<Vec<u8>> {
    fill(decode(ImageReader::new(Cursor::new(picture)))?, size, colors)
}

fn fill(image: DynamicImage, (width, height): (u32, u32), colors: (Color, Color)) -> anyhow::Result<Vec<u8>> {
    ensure!(image.width() > 0 && image.height() > 0, "the picture is empty");
    let mut image = image.resize_to_fill(width, height, FilterType::CatmullRom).into_rgba8();
    for (x, y, p) in image.enumerate_pixels_mut().filter(|(.., p)| p[3] < 255) {
        let k = ((x as f32 + 0.5) / width as f32 + (y as f32 + 0.5) / height as f32) / 2.0;
        let clear = 1.0 - f32::from(p[3]) / 255.0;
        for c in 0..3 {
            let below = f32::from(colors.0[c]) * (1.0 - k) + f32::from(colors.1[c]) * k;
            p[c] = (f32::from(p[c]) * (1.0 - clear) + below * clear + 0.5) as u8;
        }
        p[3] = 255;
    }
    Ok(image.into_raw())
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

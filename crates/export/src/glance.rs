//! E6. Very small pictures of the recording, for the timeline.

use crate::Movie;
use crate::picture::at;
use crate::small::{Reader, Small};
use anyhow::Context;
use std::sync::Arc;
use swoomo_media::{Decoder, Frame, Image, MkvReader};
use swoomo_project::Crop;
use swoomo_render::Area;

/// Reads them one by one. It has its own files open, so it holds up nobody.
pub struct Glance {
    movie: Arc<Movie>,
    small: Arc<Small>,
    reader: Reader,
    original: Option<(usize, MkvReader, Decoder)>,
    whole: Frame,
    spare: Frame,
}

pub struct Little {
    pub image: Image,
    /// It shows the right moment. If not, a better one can come later.
    pub right: bool,
}

impl Glance {
    pub fn new(movie: Arc<Movie>, small: Arc<Small>) -> Self {
        Self { movie, reader: Reader::new(small.clone()), small, original: None, whole: Frame::default(), spare: Frame::default() }
    }

    /// The picture at this moment of the recording, with this many rows. It is
    /// the exact one, or else one that is quick to read, at most a tenth of a
    /// second before. Without the small copy, it can be earlier.
    pub fn at(&mut self, t: i64, crop: Option<Crop>, rows: u32, exact: bool) -> anyhow::Result<Little> {
        let s = self.movie.span(t);
        let part = &self.small.parts[s];
        let want = at(&part.frames, t - part.start, i64::MAX);
        let area = self.movie.source(s, crop)?;
        let copy = if exact { Some(want) } else { self.reader.whole(s, want) };
        if let Some((frame, k)) = copy.and_then(|i| self.reader.show(s, i)) {
            return Ok(Little { image: little(frame, area, k as f32, rows, &mut self.spare)?, right: true });
        }
        let key = part.frames[..=want].iter().rposition(|f| f.key).unwrap_or(0);
        if self.original.as_ref().is_none_or(|o| o.0 != s) {
            let r = MkvReader::open(&part.path)?;
            let d = Decoder::new(r.codec, &r.private)?;
            self.original = Some((s, r, d));
        }
        let (_, reader, decoder) = self.original.as_mut().expect("opened above");
        reader.jump(&part.frames[key])?;
        let p = reader.next_packet()?.context("the recording is shorter than expected")?;
        decoder.decode_frame(&p.data, &mut self.whole)?;
        Ok(Little { image: little(&self.whole, area, 1.0, rows, &mut self.spare)?, right: key == want })
    }
}

/// `area` is in pixels of the recording, and `frame` is `k` times smaller.
fn little(frame: &Frame, area: Area, k: f32, rows: u32, spare: &mut Frame) -> anyhow::Result<Image> {
    let area = Area::new(area.x / k, area.y / k, area.width / k, area.height / k);
    // Whole steps first. They count every pixel, so nothing flickers.
    let by = ((area.height / rows as f32) as usize).clamp(1, 16);
    frame.smaller(by, spare)?;
    let mut all = Image::default();
    match &*spare {
        Frame::Yuv(p) => p.to_image(&mut all)?,
        Frame::Bgrx(p) => all = p.clone(),
    }
    let by = by as f32;
    Ok(part(&all, Area::new(area.x / by, area.y / by, area.width / by, area.height / by), rows))
}

/// A part of a picture in another size.
fn part(from: &Image, a: Area, rows: u32) -> Image {
    let width = ((rows as f32 * a.width / a.height.max(1.0)).round() as u32).clamp(1, 4096);
    let mut data = Vec::with_capacity(width as usize * rows as usize * 4);
    // The two pixels beside a place, and how much of the second one.
    let beside = |i: u32, n: u32, at: f32, size: f32, all: u32| {
        let v = (at + (i as f32 + 0.5) / n as f32 * size - 0.5).clamp(0.0, all as f32 - 1.0);
        (v as usize, (v as usize + 1).min(all as usize - 1), v.fract())
    };
    let across: Vec<_> = (0..width).map(|x| beside(x, width, a.x, a.width, from.width)).collect();
    for y in 0..rows {
        let (top, bottom, down) = beside(y, rows, a.y, a.height, from.height);
        let row = |y: usize| &from.data[y * from.width as usize * 4..][..from.width as usize * 4];
        let (top, bottom) = (row(top), row(bottom));
        for (left, right, part) in &across {
            for c in 0..4 {
                let mix = |row: &[u8]| f32::from(row[left * 4 + c]) * (1.0 - part) + f32::from(row[right * 4 + c]) * part;
                data.push((mix(top) * (1.0 - down) + mix(bottom) * down + 0.5) as u8);
            }
        }
    }
    Image { data, width, height: rows }
}

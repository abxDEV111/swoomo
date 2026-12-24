//! Pictures as video files store them, at less than half the size of BGRx.
//! Export stays in this form from the recording to the MP4 where it can.

use crate::{Image, Picture};
use anyhow::{Context, ensure};
use std::ops::Range;
use yuv::{BufferStoreMut, YuvChromaSubsampling, YuvConversionMode, YuvPlanarImage, YuvPlanarImageMut, YuvRange, YuvStandardMatrix};

/// BT.709 colours with one colour value for every 2x2 pixels. Both sizes are
/// even. First come the rows with the brightness. Then come half as many rows
/// with the colour: U in the left half, V in the right half.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Yuv {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Yuv {
    /// Bytes in a picture of this size.
    pub fn len(width: u32, height: u32) -> usize {
        width as usize * height as usize * 3 / 2
    }

    pub fn check(&self) -> anyhow::Result<()> {
        ensure!(self.width > 0 && self.height > 0 && self.width.is_multiple_of(2) && self.height.is_multiple_of(2), "bad picture size");
        ensure!(self.data.len() == Self::len(self.width, self.height), "the picture is incomplete");
        Ok(())
    }

    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        (self.width, self.height) = (width, height);
        self.data.resize(Self::len(width, height), 0);
    }

    /// Brightness, and the rows with colour.
    pub(crate) fn planes(&self) -> (&[u8], &[u8]) {
        self.data.split_at(self.width as usize * self.height as usize)
    }

    /// Writes some rows as BGRx. The first one must be even.
    pub fn rows_to_bgrx(&self, rows: Range<usize>, out: &mut [u8]) -> anyhow::Result<()> {
        self.check()?;
        let w = self.width as usize;
        ensure!(rows.start.is_multiple_of(2) && rows.start < rows.end && rows.end <= self.height as usize && out.len() == rows.len() * w * 4, "bad rows");
        let (light, color) = self.planes();
        let color = &color[rows.start / 2 * w..rows.end.div_ceil(2) * w];
        let img = YuvPlanarImage {
            y_plane: &light[rows.start * w..rows.end * w],
            y_stride: self.width,
            u_plane: color,
            u_stride: self.width,
            v_plane: &color[w / 2..],
            v_stride: self.width,
            width: self.width,
            height: rows.len() as u32,
        };
        yuv::yuv420_to_bgra(&img, out, self.width * 4, YuvRange::Limited, YuvStandardMatrix::Bt709).map_err(wrong)
    }

    /// `k` times smaller each way. Every pixel is the middle colour of a square.
    pub fn smaller(&self, k: usize, out: &mut Self) -> anyhow::Result<()> {
        self.check()?;
        ensure!((1..=16).contains(&k), "bad factor");
        let (w, h) = (self.width as usize, self.height as usize);
        let (width, height) = (w.div_ceil(k).next_multiple_of(2), h.div_ceil(k).next_multiple_of(2));
        out.resize(width as u32, height as u32);
        let ((light, color), (small, small_color)) = (self.planes(), out.data.split_at_mut(width * height));
        let mut sums = vec![];
        squares::<1>(light, (w, h), w, k, small, (width, height), width, &mut sums);
        for i in 0..2 {
            squares::<1>(&color[i * w / 2..], (w / 2, h / 2), w, k, &mut small_color[i * width / 2..], (width / 2, height / 2), width, &mut sums);
        }
        Ok(())
    }

    pub fn to_image(&self, out: &mut Image) -> anyhow::Result<()> {
        out.resize(self.width, self.height);
        self.rows_to_bgrx(0..self.height as usize, &mut out.data)
    }
}

/// Averages squares of `k` by `k` pixels with `N` bytes each. Past the edge,
/// the last column and row go on. The strides are in bytes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn squares<const N: usize>(from: &[u8], (w, h): (usize, usize), stride: usize, k: usize, to: &mut [u8], (width, height): (usize, usize), to_stride: usize, sums: &mut Vec<u16>) {
    let all = (k * k) as u32;
    for y in 0..height {
        sums.clear();
        sums.resize(w * N, 0);
        for j in 0..k {
            let row = &from[(y * k + j).min(h - 1) * stride..][..w * N];
            sums.iter_mut().zip(row).for_each(|(s, v)| *s += u16::from(*v));
        }
        let row = &mut to[y * to_stride..][..width * N];
        for (x, out) in row.as_chunks_mut::<N>().0.iter_mut().enumerate() {
            let mut sum = [0u32; N];
            for i in 0..k {
                let at = (x * k + i).min(w - 1) * N;
                sum.iter_mut().zip(&sums[at..at + N]).for_each(|(s, v)| *s += u32::from(*v));
            }
            *out = sum.map(|s| ((s + all / 2) / all) as u8);
        }
    }
}

/// Converts an even number of BGRx rows with an even width. `light` and
/// `color` are the matching rows of a `Yuv`.
pub fn bgrx_to_yuv(p: &Picture, light: &mut [u8], color: &mut [u8], spare: &mut Vec<u8>) -> anyhow::Result<()> {
    p.check()?;
    let (w, h) = (p.width as usize, p.height as usize);
    ensure!(w.is_multiple_of(2) && h.is_multiple_of(2) && light.len() == w * h && color.len() == w * h / 2, "bad rows");
    // The converter wants U and V apart.
    spare.resize(w * h / 2, 0);
    let (u, v) = spare.split_at_mut(w * h / 4);
    let mut img = YuvPlanarImageMut {
        y_plane: BufferStoreMut::Borrowed(light),
        y_stride: p.width,
        u_plane: BufferStoreMut::Borrowed(u),
        u_stride: p.width / 2,
        v_plane: BufferStoreMut::Borrowed(v),
        v_stride: p.width / 2,
        width: p.width,
        height: p.height,
    };
    to_planes(p, &mut img)?;
    for (y, row) in color.chunks_exact_mut(w).enumerate() {
        let (left, right) = row.split_at_mut(w / 2);
        left.copy_from_slice(&spare[y * w / 2..][..w / 2]);
        right.copy_from_slice(&spare[w * h / 4 + y * w / 2..][..w / 2]);
    }
    Ok(())
}

pub(crate) fn to_planes(p: &Picture, out: &mut YuvPlanarImageMut<u8>) -> anyhow::Result<()> {
    yuv::bgra_to_yuv420(out, p.data, p.stride as u32, YuvRange::Limited, YuvStandardMatrix::Bt709, YuvConversionMode::Balanced).map_err(wrong)
}

pub(crate) fn planes(width: u32, height: u32) -> YuvPlanarImageMut<'static, u8> {
    YuvPlanarImageMut::alloc(width, height, YuvChromaSubsampling::Yuv420)
}

fn wrong(e: yuv::YuvError) -> anyhow::Error {
    anyhow::anyhow!("colour conversion failed: {e}")
}

/// Copies planes that a decoder owns.
pub(crate) fn from_planes(planes: [&[u8]; 3], strides: [usize; 3], (w, h): (u32, u32), out: &mut Yuv) -> anyhow::Result<()> {
    ensure!(w.is_multiple_of(2) && h.is_multiple_of(2), "bad picture size");
    out.resize(w, h);
    let (w, h) = (w as usize, h as usize);
    let (light, color) = out.data.split_at_mut(w * h);
    let short = "the picture is incomplete";
    for (y, row) in light.chunks_exact_mut(w).enumerate() {
        row.copy_from_slice(planes[0].get(y * strides[0]..y * strides[0] + w).context(short)?);
    }
    for (y, row) in color.chunks_exact_mut(w).enumerate() {
        for (i, half) in row.chunks_exact_mut(w / 2).enumerate() {
            half.copy_from_slice(planes[i + 1].get(y * strides[i + 1]..y * strides[i + 1] + w / 2).context(short)?);
        }
    }
    Ok(())
}

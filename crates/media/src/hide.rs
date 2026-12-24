//! E9. Takes what is secret out of a picture. This happens to the recording's
//! own pixels, before anything is scaled or drawn. So nothing can shine through
//! at an edge or during a zoom, whoever draws the picture.

use crate::{Frame, Image, Yuv, bgrx_to_yuv};
use std::ops::Range;

/// A part of a picture, in pixels, and how it is hidden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    pub x: Range<u32>,
    pub y: Range<u32>,
    pub how: Hide,
}

/// The two numbers are how many blocks there are across and down. Only the
/// middle colour of each block is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hide {
    /// Red, green and blue.
    Cover([u8; 3]),
    Pixels(u32, u32),
    /// The same blocks, but the colours run softly from one to the next.
    Blur(u32, u32),
}

/// A part of a plane with some bytes for each pixel.
struct Part<'a> {
    plane: &'a mut [u8],
    /// Bytes from one row to the next.
    stride: usize,
    x: Range<usize>,
    y: Range<usize>,
}

impl Frame {
    /// Copies the picture and keeps the memory that `out` has.
    pub fn copy_to(&self, out: &mut Self) {
        match (self, &mut *out) {
            (Self::Yuv(Yuv { data, width, height }), Self::Yuv(o)) => {
                (o.width, o.height) = (*width, *height);
                o.data.clone_from(data);
            }
            (Self::Bgrx(Image { data, width, height }), Self::Bgrx(o)) => {
                (o.width, o.height) = (*width, *height);
                o.data.clone_from(data);
            }
            _ => *out = self.clone(),
        }
    }

    /// Hides a part for good. It grows to even pixels, because in a video one
    /// colour belongs to two rows and two columns.
    pub fn hide(&mut self, m: &Mask) -> anyhow::Result<()> {
        self.check()?;
        let (width, height) = self.size();
        let even = |r: &Range<u32>, most: u32| (r.start.min(most) & !1) as usize..r.end.min(most).next_multiple_of(2).min(most) as usize;
        let (x, y) = (even(&m.x, width), even(&m.y, height));
        if x.is_empty() || y.is_empty() {
            return Ok(());
        }
        let stride = width as usize;
        match self {
            Self::Bgrx(p) => {
                let part = Part { plane: &mut p.data, stride: stride * 4, x, y };
                match m.how {
                    Hide::Cover([r, g, b]) => part.fill([b, g, r, 255]),
                    how => part.blocks::<4>(how, 2),
                }
            }
            Self::Yuv(p) => {
                let (light, color) = p.data.split_at_mut(stride * height as usize);
                let (hx, hy) = (x.start / 2..x.end / 2, y.start / 2..y.end / 2);
                // U is the left half of the rows with colour, V the right one.
                let v = hx.start + stride / 2..hx.end + stride / 2;
                match m.how {
                    Hide::Cover([r, g, b]) => {
                        let one = Image { data: [b, g, r, 0].repeat(4), width: 2, height: 2 };
                        let (mut l, mut c) = ([0; 4], [0; 2]);
                        bgrx_to_yuv(&one.as_picture(), &mut l, &mut c, &mut vec![])?;
                        Part { plane: light, stride, x, y }.fill([l[0]]);
                        Part { plane: color, stride, x: hx, y: hy.clone() }.fill([c[0]]);
                        Part { plane: color, stride, x: v, y: hy }.fill([c[1]]);
                    }
                    how => {
                        Part { plane: light, stride, x, y }.blocks::<1>(how, 2);
                        Part { plane: color, stride, x: hx, y: hy.clone() }.blocks::<1>(how, 1);
                        Part { plane: color, stride, x: v, y: hy }.blocks::<1>(how, 1);
                    }
                }
            }
        }
        Ok(())
    }
}

/// Where the blocks begin and end. All are about as large, because a narrow one
/// at the edge would show finer details. `step` keeps them on even pixels.
fn borders(size: usize, count: u32, step: usize) -> Vec<usize> {
    let steps = size.div_ceil(step);
    let count = (count as usize).clamp(1, steps);
    (0..=count).map(|i| (i * steps / count * step).min(size)).collect()
}

/// The four blocks around a pixel, and how much of each one belongs to it. The
/// curve is a cubic B-spline: it has no corners at all.
fn around(i: usize, size: usize, count: usize) -> ([usize; 4], [f32; 4]) {
    let at = (i as f32 + 0.5) / size as f32 * count as f32 - 0.5;
    let (first, f) = (at.floor(), at - at.floor());
    let block = |k: f32| (first + k).clamp(0.0, count as f32 - 1.0) as usize;
    let (f2, f3) = (f * f, f * f * f);
    let weights = [1.0 - 3.0 * f + 3.0 * f2 - f3, 4.0 - 6.0 * f2 + 3.0 * f3, 1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3, f3];
    ([-1.0, 0.0, 1.0, 2.0].map(block), weights.map(|w| w / 6.0))
}

impl Part<'_> {
    fn rows<const N: usize>(&mut self) -> impl Iterator<Item = &mut [[u8; N]]> {
        let (x, count) = (self.x.start * N..self.x.end * N, self.y.len());
        self.plane.chunks_mut(self.stride).skip(self.y.start).take(count).map(move |r| r[x.clone()].as_chunks_mut::<N>().0)
    }

    fn fill<const N: usize>(mut self, color: [u8; N]) {
        self.rows::<N>().for_each(|r| r.fill(color));
    }

    /// Nothing of the picture is used but the middle colour of each block.
    fn blocks<const N: usize>(mut self, how: Hide, step: usize) {
        let ((across, down), soft) = match how {
            Hide::Pixels(a, d) => ((a, d), false),
            Hide::Blur(a, d) => ((a, d), true),
            Hide::Cover(_) => return,
        };
        let (width, height) = (self.x.len(), self.y.len());
        let (columns, lines) = (borders(width, across, step), borders(height, down, step));
        let mut middles: Vec<Vec<[f32; N]>> = Vec::with_capacity(lines.len());
        let mut all = self.rows::<N>();
        for l in lines.windows(2) {
            let mut sums = vec![[0u64; N]; columns.len() - 1];
            for row in all.by_ref().take(l[1] - l[0]) {
                for (sum, c) in sums.iter_mut().zip(columns.windows(2)) {
                    let mut own = [0u32; N];
                    for p in &row[c[0]..c[1]] {
                        own.iter_mut().zip(p).for_each(|(o, v)| *o += u32::from(*v));
                    }
                    sum.iter_mut().zip(own).for_each(|(s, o)| *s += u64::from(o));
                }
            }
            let middle = |(s, c): (&[u64; N], &[usize])| s.map(|s| s as f32 / ((c[1] - c[0]) * (l[1] - l[0])) as f32);
            middles.push(sums.iter().zip(columns.windows(2)).map(middle).collect());
        }
        drop(all);
        if !soft {
            let mut rows = self.rows::<N>();
            for (l, middles) in lines.windows(2).zip(&middles) {
                for row in rows.by_ref().take(l[1] - l[0]) {
                    for (m, c) in middles.iter().zip(columns.windows(2)) {
                        row[c[0]..c[1]].fill(m.map(|v| (v + 0.5) as u8));
                    }
                }
            }
            return;
        }
        // Each line of blocks as wide as the part, then four of them for a row.
        let across: Vec<_> = (0..width).map(|x| around(x, width, columns.len() - 1)).collect();
        let wide: Vec<Vec<[f32; N]>> = middles.iter().map(|m| across.iter().map(|(k, w)| std::array::from_fn(|c| (0..4).map(|i| m[k[i]][c] * w[i]).sum())).collect()).collect();
        for (y, row) in self.rows::<N>().enumerate() {
            let (k, w) = around(y, height, lines.len() - 1);
            let [a, b, c, d] = k.map(|k| &wide[k][..width]);
            for (x, p) in row.iter_mut().enumerate() {
                for i in 0..N {
                    p[i] = (a[x][i] * w[0] + b[x][i] * w[1] + c[x][i] * w[2] + d[x][i] * w[3] + 0.5) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 200;
    const H: usize = 120;

    fn random(seed: &mut u64) -> u8 {
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (*seed >> 40) as u8
    }

    /// The same picture in both forms, with noise in it.
    fn noise(mut seed: u64) -> [Frame; 2] {
        let mut data = |n: usize| (0..n).map(|_| random(&mut seed)).collect::<Vec<u8>>();
        [Frame::Yuv(Yuv { data: data(W * H * 3 / 2), width: W as u32, height: H as u32 }), Frame::Bgrx(Image { data: data(W * H * 4), width: W as u32, height: H as u32 })]
    }

    /// Bytes for a pixel, the first byte, bytes from one row to the next, and by
    /// how much the plane is smaller.
    type Plane = (usize, usize, usize, usize);

    fn planes(f: &Frame) -> (&[u8], Vec<Plane>) {
        match f {
            Frame::Yuv(p) => (&p.data, vec![(1, 0, W, 1), (1, W * H, W, 2), (1, W * H + W / 2, W, 2)]),
            Frame::Bgrx(p) => (&p.data, vec![(4, 0, W * 4, 1)]),
        }
    }

    fn all_ways() -> [Hide; 3] {
        [Hide::Cover([200, 40, 90]), Hide::Pixels(7, 3), Hide::Blur(7, 3)]
    }

    #[test]
    fn e9_only_the_part_changes_and_it_changes_to_the_last_pixel() {
        for how in all_ways() {
            // Odd places grow to even ones.
            let m = Mask { x: 31..150, y: 17..80, how };
            for f in noise(3) {
                let mut now = f.clone();
                now.hide(&m).unwrap();
                let ((a, all), (b, _)) = (planes(&f), planes(&now));
                for (bytes, first, stride, k) in all {
                    let (mut inside, mut same) = (0, 0);
                    for y in 0..H / k {
                        for x in 0..W / k {
                            let at = first + y * stride + x * bytes;
                            let equal = a[at..at + bytes] == b[at..at + bytes];
                            if (30 / k..150 / k).contains(&x) && (16 / k..80 / k).contains(&y) {
                                (inside, same) = (inside + 1, same + usize::from(equal));
                            } else {
                                assert!(equal, "{how:?} {x} {y}");
                            }
                        }
                    }
                    assert!(same * 20 < inside, "{how:?}: {same} of {inside} are as before");
                }
            }
        }
    }

    #[test]
    fn e9_nothing_finer_than_a_block_is_left() {
        let (blocks_x, blocks_y) = (borders(120, 7, 2), borders(64, 3, 2));
        assert_eq!((blocks_x.len(), blocks_y.len()), (8, 4));
        assert!(blocks_x.windows(2).all(|b| b[1] - b[0] >= 16) && blocks_y.windows(2).all(|b| b[1] - b[0] >= 20));
        let (x0, y0) = (30, 16);
        for how in all_ways() {
            let m = Mask { x: 30..150, y: 16..80, how };
            for f in noise(5) {
                // Every block upside down: another picture with the same middles.
                let mut other = f.clone();
                let (_, all) = planes(&f);
                let data = match &mut other { Frame::Yuv(p) => &mut p.data, Frame::Bgrx(p) => &mut p.data };
                for (bytes, first, stride, k) in &all {
                    for by in blocks_y.windows(2) {
                        for bx in blocks_x.windows(2) {
                            let (w, h) = ((bx[1] - bx[0]) / k, (by[1] - by[0]) / k);
                            let at = |i: usize| first + ((y0 + by[0]) / k + i / w) * stride + ((x0 + bx[0]) / k + i % w) * bytes;
                            for i in 0..w * h / 2 {
                                (0..*bytes).for_each(|c| data.swap(at(i) + c, at(w * h - 1 - i) + c));
                            }
                        }
                    }
                }
                assert!(other != f);
                let mut now = f.clone();
                now.hide(&m).unwrap();
                other.hide(&m).unwrap();
                assert!(now == other, "{how:?} lets details through");
            }
        }
    }

    #[test]
    fn e9_a_cover_has_its_colour_and_a_blur_is_soft() {
        for mut f in noise(7) {
            f.hide(&Mask { x: 0..W as u32, y: 0..H as u32, how: Hide::Cover([200, 40, 90]) }).unwrap();
            let mut i = Image::default();
            match &f { Frame::Yuv(p) => p.to_image(&mut i).unwrap(), Frame::Bgrx(p) => i = p.clone() }
            assert!(i.data.as_chunks::<4>().0.iter().all(|p| p[0].abs_diff(90) < 4 && p[1].abs_diff(40) < 4 && p[2].abs_diff(200) < 4));
        }
        // Black on the left, white on the right.
        let mut f = Frame::Bgrx(Image { data: (0..W * H).flat_map(|i| [if i % W < W / 2 { 0 } else { 255 }; 4]).collect(), width: W as u32, height: H as u32 });
        f.hide(&Mask { x: 0..W as u32, y: 0..H as u32, how: Hide::Blur(10, 6) }).unwrap();
        let Frame::Bgrx(p) = f else { unreachable!() };
        let row: Vec<u8> = (0..W).map(|x| p.data[x * 4]).collect();
        assert!(row.windows(2).all(|w| w[0] <= w[1] && w[1] - w[0] < 12) && row[0] == 0 && row[W - 1] == 255, "{row:?}");
    }

    #[test]
    fn e9_odd_places_and_too_many_blocks_do_no_harm() {
        for how in [Hide::Cover([0; 3]), Hide::Pixels(0, 9999), Hide::Blur(9999, 0)] {
            for (x, y) in [(0..0, 0..9), (190..900, 100..900), (900..999, 0..9), (7..8, 7..8)] {
                for mut f in noise(1) {
                    f.hide(&Mask { x: x.clone(), y: y.clone(), how }).unwrap();
                }
            }
        }
        // A window can have an odd size.
        let mut f = Frame::Bgrx(Image { data: vec![9; 21 * 11 * 4], width: 21, height: 11 });
        f.hide(&Mask { x: 3..21, y: 1..11, how: Hide::Cover([1, 2, 3]) }).unwrap();
        let Frame::Bgrx(p) = f else { unreachable!() };
        assert_eq!(p.data[21 * 11 * 4 - 4..], [3, 2, 1, 255]);
    }
}

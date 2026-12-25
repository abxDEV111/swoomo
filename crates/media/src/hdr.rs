//! R17. New phones film in HDR: with lights that are brighter than a usual screen
//! can show, and with stronger colours. Here that becomes a usual picture. Dark
//! and middle tones stay as they are, and bright ones move closer together.
//!
//! FFmpeg can do this too, but it needs 1.5 s of all cores for every start, and a
//! jump in a video is a start.

use crate::Yuv;
use std::sync::OnceLock;

/// How the numbers in a file become light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Curve {
    /// Most phones.
    Hlg,
    /// Films, and some phones.
    Pq,
}

/// So many steps of the file lie between two points of the table. With 32, a strong
/// blue had 21 instead of 30 parts of red.
const STEP: usize = 16;
/// Points of the table each way.
const N: usize = 1024 / STEP + 1;
/// White paper has 203 candelas per square metre there, and is 1.0 here. The
/// brightest light that still shows has 1000.
const PEAK: f32 = 1000.0 / 203.0;
/// From here on, tones move closer together.
const KNEE: f32 = 0.65;

/// For both colours of the file and its brightness, from dark to light: how bright
/// that is here, and in which colour.
pub(crate) struct Table {
    light: Vec<[f32; N]>,
    color: Vec<[[f32; 2]; N]>,
}

/// Works it out once for each curve.
pub(crate) fn table(curve: Curve) -> &'static Table {
    static ALL: [OnceLock<Table>; 2] = [const { OnceLock::new() }; 2];
    ALL[curve as usize].get_or_init(|| {
        let at = |i: usize| (i * STEP) as f32;
        let all: Vec<[[f32; 3]; N]> = (0..N * N).map(|i| std::array::from_fn(|y| usual(curve, [at(y), at(i % N), at(i / N)]))).collect();
        Table { light: all.iter().map(|c| c.map(|p| p[0])).collect(), color: all.iter().map(|c| c.map(|p| [p[1], p[2]])).collect() }
    })
}

/// The same with a sign, for the points of the table that no real colour has.
fn both_ways(v: f32, f: impl Fn(f32) -> f32) -> f32 {
    f(v.abs()).copysign(v)
}

fn hlg(v: f32) -> f32 {
    if v <= 0.5 { v * v / 3.0 } else { (((v - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_92) / 12.0 }
}

fn pq(v: f32) -> f32 {
    let p = v.powf(1.0 / 78.843_75);
    ((p - 0.835_937_5).max(0.0) / (18.851_563 - 18.687_5 * p).max(1e-6)).powf(1.0 / 0.159_301_76)
}

/// Bright tones on the way to what a usual screen can show: white paper gets 0.85.
fn soft(v: f32) -> f32 {
    let most = PEAK.powf(1.0 / 2.2);
    if v <= KNEE {
        return v;
    }
    // It goes on as steeply as below, and ends at 1.0.
    let (part, steep) = (((v - KNEE) / (most - KNEE)).min(1.0), (most - KNEE) / (1.0 - KNEE));
    KNEE + (1.0 - KNEE) * part * steep / (1.0 + (steep - 1.0) * part)
}

/// One colour of the file, in its 10 bits, as brightness and colours in our 8 bits.
fn usual(curve: Curve, [y, u, v]: [f32; 3]) -> [f32; 3] {
    let (y, u, v) = ((y - 64.0) / 876.0, (u - 512.0) / 896.0, (v - 512.0) / 896.0);
    let (r, b) = (y + 1.4746 * v, y + 1.8814 * u);
    let signal = [r, (y - 0.2627 * r - 0.0593 * b) / 0.678, b];
    let light = match curve {
        Curve::Hlg => {
            let l = signal.map(|s| both_ways(s, |s| hlg(s.min(1.1))));
            let k = (0.2627 * l[0] + 0.678 * l[1] + 0.0593 * l[2]).max(0.0).powf(0.2) * PEAK;
            l.map(|l| l * k)
        }
        Curve::Pq => signal.map(|s| both_ways(s, |s| pq(s.min(1.0)) * 10_000.0 / 203.0)),
    };
    // Into the colours of a usual screen.
    let of = |k: [f32; 3]| k[0] * light[0] + k[1] * light[1] + k[2] * light[2];
    let light = [of([1.660_491, -0.587_641, -0.072_85]), of([-0.124_55, 1.132_9, -0.008_349]), of([-0.018_151, -0.100_579, 1.118_73])];
    // All three by the same, so that no colour becomes another one.
    let most = light.into_iter().fold(1e-6, f32::max);
    let k = soft(most.powf(1.0 / 2.2)).powf(2.2) / most;
    let [r, g, b] = light.map(|l| (l * k).clamp(0.0, 1.0).powf(1.0 / 2.2));
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    [16.0 + 219.0 * y, 128.0 + 224.0 * (b - y) / 1.8556, 128.0 + 224.0 * (r - y) / 1.5748]
}

impl Table {
    /// Fills a picture that has its size already. `from` has all of its brightness,
    /// then U, then V, each in two bytes.
    pub fn fill(&self, from: &[u8], out: &mut Yuv, threads: usize) {
        let (w, h) = (out.width as usize, out.height as usize);
        let (light, color) = out.data.split_at_mut(w * h);
        let (from_light, from_color) = from.split_at(w * h * 2);
        let (from_u, from_v) = from_color.split_at(w * h / 2);
        let rows = (h / 2).div_ceil(threads.max(1));
        std::thread::scope(|scope| {
            let parts = light.chunks_mut(rows * 2 * w).zip(color.chunks_mut(rows * w));
            let from = from_light.chunks(rows * 4 * w).zip(from_u.chunks(rows * w)).zip(from_v.chunks(rows * w));
            for ((light, color), ((y, u), v)) in parts.zip(from) {
                scope.spawn(move || self.rows([y, u, v], light, color, w));
            }
        });
    }

    fn rows(&self, [y, u, v]: [&[u8]; 3], light: &mut [u8], color: &mut [u8], w: usize) {
        // Which point of the table is below, and how far away it is.
        let step = |v: [u8; 2]| {
            let v = usize::from(u16::from_le_bytes(v).min(1023));
            (v / STEP, (v % STEP) as f32 / STEP as f32)
        };
        // Between two points. The last step makes a whole number of it: there, a
        // number that large has no room for any part.
        let between = |a: f32, b: f32, f: f32| (a + (b - a) * f + 8_388_608.0).to_bits() as u8;
        let half = w / 2;
        let (y, u, v) = (y.as_chunks::<4>().0.chunks_exact(w), u.as_chunks::<2>().0.chunks_exact(half), v.as_chunks::<2>().0.chunks_exact(half));
        let to = light.as_chunks_mut::<2>().0.chunks_exact_mut(w).zip(color.chunks_exact_mut(w));
        for (((y, u), v), (light, color)) in y.zip(u).zip(v).zip(to) {
            // Two rows of pixels have one row of colours.
            let ((above, below), (to_above, to_below), (to_u, to_v)) = (y.split_at(half), light.split_at_mut(half), color.split_at_mut(half));
            let pixels = above.iter().zip(below).zip(u.iter().zip(v));
            let to = to_above.iter_mut().zip(to_below).zip(to_u.iter_mut().zip(to_v));
            for (((above, below), (u, v)), ((to_above, to_below), (to_u, to_v))) in pixels.zip(to) {
                let ((iu, fu), (iv, fv)) = (step(*u), step(*v));
                let near = [(iv * N + iu, (1.0 - fu) * (1.0 - fv)), (iv * N + iu + 1, fu * (1.0 - fv)), ((iv + 1) * N + iu, (1.0 - fu) * fv), ((iv + 1) * N + iu + 1, fu * fv)];

                let ([a, b, c, d], [e, f, g, h]) = (*above, *below);
                let four = [step([a, b]), step([c, d]), step([e, f]), step([g, h])];
                // They are mostly nearly as bright. Then these points do for all.
                let low = four.iter().fold(N - 4, |l, s| l.min(s.0));
                let mut points = [0.0; 4];
                for (i, k) in near {
                    let t = &self.light[i][low..low + 4];
                    points = std::array::from_fn(|n| points[n] + t[n] * k);
                }
                let one = |(i, f): (usize, f32)| match i - low {
                    n @ 0..3 => between(points[n], points[n + 1], f),
                    _ => {
                        let at = |i: usize| near.iter().map(|(c, k)| self.light[*c][i] * k).sum();
                        between(at(i), at(i + 1), f)
                    }
                };
                (*to_above, *to_below) = ([one(four[0]), one(four[1])], [one(four[2]), one(four[3])]);

                let middle = four.iter().map(|s| s.0 as f32 + s.1).sum::<f32>() / 4.0;
                let (i, f) = (middle as usize, middle.fract());
                let mut points = [0.0; 4];
                for (c, k) in near {
                    let [a, b] = [self.color[c][i], self.color[c][i + 1]];
                    let t = [a[0], a[1], b[0], b[1]];
                    points = std::array::from_fn(|n| points[n] + t[n] * k);
                }
                (*to_u, *to_v) = (between(points[0], points[2], f), between(points[1], points[3], f));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How a phone would store a colour of a usual screen, where white paper is
    /// `white`.
    fn stored(curve: Curve, rgb: [f32; 3], white: f32) -> [u16; 3] {
        let l = rgb.map(|c| (c / 255.0).powf(2.2) * white);
        let of = |k: [f32; 3]| k[0] * l[0] + k[1] * l[1] + k[2] * l[2];
        let wide = [of([0.627_404, 0.329_283, 0.043_313]), of([0.069_097, 0.919_541, 0.011_362]), of([0.016_391, 0.088_013, 0.895_595])];
        let signal = match curve {
            Curve::Pq => wide.map(|l| {
                let p = (l * 203.0 / 10_000.0).powf(0.159_301_76);
                ((0.835_937_5 + 18.851_563 * p) / (1.0 + 18.687_5 * p)).powf(78.843_75)
            }),
            Curve::Hlg => {
                let l = wide.map(|l| l / PEAK);
                let y = 0.2627 * l[0] + 0.678 * l[1] + 0.0593 * l[2];
                let k = if y > 0.0 { y.powf(-0.2 / 1.2) } else { 0.0 };
                l.map(|l| if l * k <= 1.0 / 12.0 { (3.0 * l * k).sqrt() } else { 0.178_832_77 * (12.0 * l * k - 0.284_668_92).ln() + 0.559_910_7 })
            }
        };
        let y = 0.2627 * signal[0] + 0.678 * signal[1] + 0.0593 * signal[2];
        [64.0 + 876.0 * y, 512.0 + 896.0 * (signal[2] - y) / 1.8814, 512.0 + 896.0 * (signal[0] - y) / 1.4746].map(|v| v.round() as u16)
    }

    /// The colour that shows then.
    fn shown(curve: Curve, [y, u, v]: [u16; 3]) -> [i32; 3] {
        let (w, h) = (8, 6);
        let all = [y].repeat(w * h).into_iter().chain([u].repeat(w * h / 4)).chain([v].repeat(w * h / 4));
        let bytes: Vec<u8> = all.flat_map(u16::to_le_bytes).collect();
        let mut out = Yuv::default();
        out.resize(w as u32, h as u32);
        table(curve).fill(&bytes, &mut out, 3);
        let mut image = crate::Image::default();
        out.to_image(&mut image).unwrap();
        assert!(image.data.as_chunks::<4>().0.iter().all(|p| p[..] == image.data[..4]), "every pixel is the same");
        [image.data[2], image.data[1], image.data[0]].map(i32::from)
    }

    #[test]
    fn r17_middle_tones_of_hdr_stay_as_they_were() {
        for curve in [Curve::Hlg, Curve::Pq] {
            for color in [[0, 0, 0], [20, 20, 20], [128, 128, 128], [150, 40, 30], [40, 150, 60], [30, 60, 160], [120, 30, 130], [160, 120, 100], [60, 140, 150]] {
                let is = shown(curve, stored(curve, color.map(|c| c as f32), 1.0));
                assert!(is.iter().zip(color).all(|(a, b)| (a - b).abs() <= 4), "{curve:?}: {is:?} instead of {color:?}");
            }
        }
    }

    #[test]
    fn r17_bright_lights_of_hdr_do_not_burn_out() {
        for curve in [Curve::Hlg, Curve::Pq] {
            // White paper, then brighter and brighter lights.
            let all = [1.0, 1.5, 2.0, 3.0, PEAK].map(|white| shown(curve, stored(curve, [255.0; 3], white)));
            assert!((210..225).contains(&all[0][0]) && all[4][0] >= 252, "{curve:?}: {all:?}");
            assert!(all.windows(2).all(|p| p[0][0] < p[1][0]), "{curve:?}: {all:?}");
            assert!(all.iter().all(|p| p.iter().all(|c| (c - p[0]).abs() <= 2)), "gray stays gray: {all:?}");
            // An orange lamp stays orange.
            let [r, g, b] = shown(curve, stored(curve, [255.0, 150.0, 40.0], 3.0));
            assert!(r > 235 && (125..175).contains(&g) && b < 70, "{curve:?}: {r} {g} {b}");
        }
    }
}

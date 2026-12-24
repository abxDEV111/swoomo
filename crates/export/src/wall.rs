//! L1. Pictures behind the recording: our own wallpapers, which are drawn here
//! and need no files, and those of the user.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use swoomo_project::{Color, Edit, Look, Wall};
use swoomo_render::NoteImage;

type Rgb = [f32; 3];

/// Their names in the settings. A name never changes, and none is removed, or
/// old projects would look different.
pub const PAPERS: [&str; 12] = ["dawn", "lagoon", "orchid", "meadow", "silk", "ember", "tide", "paper", "ridges", "dunes", "forest", "aurora"];

/// From 0 to 1, always the same for the same place.
fn chance(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

/// Soft hills and valleys from 0 to 1.
fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let ease = |v: f32| v * v * v * (v * (v * 6.0 - 15.0) + 10.0);
    let (px, py) = (ease(x - ix), ease(y - iy));
    let at = |dx: i32, dy: i32| chance(ix as i32 + dx, iy as i32 + dy, seed);
    let line = |dy: i32| at(0, dy) + (at(1, dy) - at(0, dy)) * px;
    line(0) + (line(1) - line(0)) * py
}

/// The same with finer and finer ones on top.
fn rough(x: f32, y: f32, seed: u32, times: u32) -> f32 {
    let (mut sum, mut all, mut size, mut by) = (0.0, 0.0, 1.0, 1.0);
    for i in 0..times {
        sum += noise(x * by, y * by, seed + i) * size;
        all += size;
        (size, by) = (size * 0.5, by * 2.03);
    }
    sum / all
}

fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

const fn rgb(v: u32) -> Rgb {
    [(v >> 16 & 255) as f32 / 255.0, (v >> 8 & 255) as f32 / 255.0, (v & 255) as f32 / 255.0]
}

/// Along a row of colours.
fn along(colors: &[Rgb], at: f32) -> Rgb {
    let v = at.clamp(0.0, 1.0) * (colors.len() - 1) as f32;
    let i = (v as usize).min(colors.len() - 2);
    mix(colors[i], colors[i + 1], v - i as f32)
}

/// Clouds of colour that run into each other.
fn clouds(x: f32, y: f32, seed: u32, ground: Rgb, all: &[(f32, f32, f32, Rgb)]) -> Rgb {
    let (dx, dy) = (rough(x * 0.9, y * 0.9, seed, 2) - 0.5, rough(x * 0.9 + 7.0, y * 0.9, seed + 9, 2) - 0.5);
    let (x, y) = (x + dx * 0.9, y + dy * 0.9);
    let (mut sum, mut weight) = (ground.map(|v| v * 0.22), 0.22);
    for (cx, cy, size, color) in all {
        let near = (-((x - cx) * (x - cx) + (y - cy) * (y - cy)) / (size * size)).exp();
        weight += near;
        sum = std::array::from_fn(|i| sum[i] + color[i] * near);
    }
    sum.map(|v| v / weight)
}

/// Where the edges of layers lie in one column, from the one at the back.
type Edges = [f32; 8];

/// Sheets of coloured paper, each with a soft shadow on the one behind it.
fn sheets(y: f32, edges: &Edges, count: usize, colors: &[Rgb], shade: f32) -> Rgb {
    let mut c = along(colors, 0.0);
    for (i, edge) in edges[..count].iter().enumerate() {
        let below = y - edge;
        if below < 0.0 {
            c = c.map(|v| v * (1.0 - shade * (below * 8.0).exp()));
        }
        let own = along(colors, (i + 1) as f32 / count as f32);
        let lit = mix(own, [1.0; 3], 0.2 * (-below.max(0.0) * 5.0).exp());
        // A soft edge of about one pixel, whatever the size.
        c = mix(c, lit, (below * 700.0 + 0.5).clamp(0.0, 1.0));
    }
    c
}

/// Hills behind hills in the haze, below a sky.
fn hills(y: f32, edges: &Edges, count: usize, sky: &[Rgb], far: Rgb, near: Rgb) -> Rgb {
    let mut c = along(sky, 0.5 + 0.5 * ((y + 0.35) * 3.0).tanh());
    for (i, edge) in edges[..count].iter().enumerate() {
        let (k, below) = (i as f32 / (count - 1) as f32, y - edge);
        // The foot of each lies in the haze.
        let haze = (below * 2.6).clamp(0.0, 1.0) * (1.0 - k) * 0.6;
        c = mix(c, mix(mix(far, near, k), along(sky, 0.9), haze), (below * 700.0 + 0.5).clamp(0.0, 1.0));
    }
    c
}

/// Curtains of light over the night. After their feet come their rays.
fn lights(y: f32, edges: &Edges) -> Rgb {
    let mut c = along(&[rgb(0x050a1c), rgb(0x0b1a38), rgb(0x12304a)], y + 0.5);
    for (i, (color, strong)) in [(rgb(0x3df0a8), 0.85), (rgb(0x35b8ff), 0.5), (rgb(0xa35cff), 0.6)].into_iter().enumerate() {
        let up = edges[i] - y;
        let glow = if up > 0.0 { (-up * 3.4).exp() } else { (up * 26.0).exp() };
        c = std::array::from_fn(|n| c[n] + (1.0 - c[n]) * color[n] * glow * edges[3 + i] * strong);
    }
    c
}

/// What a wallpaper needs to know about a column. It takes the longest, and
/// is the same for all rows.
fn column(name: &str, x: f32) -> Edges {
    let hill = |i: usize, count: usize, seed: u32, steep: f32| {
        let k = i as f32 / (count - 1) as f32;
        -0.12 + k * 0.52 - (rough(x * (1.0 + 0.5 * k) + i as f32 * 5.3, i as f32 * 1.7, seed + i as u32, 4) - 0.5) * steep * (0.55 + 0.45 * k)
    };
    let sheet = |i: usize, count: usize, seed: u32, slope: f32| {
        let (k, n) = (i as f32 / (count - 1) as f32, i as f32);
        -0.42 + 0.84 * k + (x * slope) + 0.13 * (x * (2.3 + 0.25 * n) + n * 1.9 + seed as f32).sin() + 0.22 * (rough(x * 0.8 + n * 3.1, n * 0.6, seed, 2) - 0.5)
    };
    std::array::from_fn(|i| match name {
        "silk" if i < 6 => sheet(i, 6, 71, -0.32),
        "ember" if i < 5 => sheet(i, 5, 83, 0.38),
        "tide" if i < 7 => sheet(i, 7, 97, -0.12),
        "paper" if i < 5 => sheet(i, 5, 101, 0.3),
        "ridges" if i < 6 => hill(i, 6, 131, 0.5),
        "dunes" if i < 5 => hill(i, 5, 149, 0.36),
        "forest" if i < 6 => hill(i, 6, 167, 0.46),
        "aurora" if i < 3 => [0.10, -0.02, -0.12][i] + (rough(x * 0.9 + 2.0 * i as f32, 0.3, 60 + i as u32 * 7, 3) - 0.5) * 0.85,
        "aurora" if i < 6 => 0.55 + 0.45 * noise(x * 9.0 + rough(x * 2.0, 0.2, 42 + i as u32 * 7, 2) * 3.0, 0.4, 40 + i as u32 * 7),
        _ => 0.0,
    })
}

/// The colour of a wallpaper at a place, seen from its middle. The shorter side
/// goes from -0.5 to 0.5.
fn paint(name: &str, x: f32, y: f32, edges: &Edges) -> Option<Rgb> {
    Some(match name {
        "dawn" => clouds(x, y, 11, rgb(0xf7a08a), &[(-0.7, -0.4, 0.55, rgb(0x6a5cff)), (0.1, -0.5, 0.45, rgb(0xff7eb3)), (0.75, -0.2, 0.5, rgb(0xffb36b)), (-0.3, 0.45, 0.5, rgb(0xff6f91)), (0.6, 0.5, 0.5, rgb(0xffd98e))]),
        "lagoon" => clouds(x, y, 23, rgb(0x1f7fb8), &[(-0.7, -0.4, 0.5, rgb(0x0d3b8c)), (0.0, -0.3, 0.45, rgb(0x19a7ce)), (0.7, -0.45, 0.5, rgb(0x5fe3c0)), (-0.4, 0.5, 0.5, rgb(0x27d3c3)), (0.7, 0.4, 0.55, rgb(0x1257a8))]),
        "orchid" => clouds(x, y, 37, rgb(0x5a2ea6), &[(-0.65, -0.35, 0.5, rgb(0x2a1a6e)), (0.2, -0.45, 0.45, rgb(0x9c4dff)), (0.75, 0.0, 0.5, rgb(0xff5fa8)), (-0.35, 0.45, 0.5, rgb(0xc74bd8)), (0.45, 0.55, 0.45, rgb(0x3f2bb0))]),
        "meadow" => clouds(x, y, 43, rgb(0x8fd18a), &[(-0.7, -0.3, 0.5, rgb(0x2fae8e)), (0.0, -0.5, 0.45, rgb(0xc9ee9a)), (0.7, -0.3, 0.5, rgb(0xfdf0a6)), (-0.2, 0.5, 0.5, rgb(0x5cc9a7)), (0.7, 0.5, 0.5, rgb(0x9fdf8f))]),
        "silk" => sheets(y, edges, 6, &[rgb(0xe3ccff), rgb(0xa894ff), rgb(0x6a5ef0), rgb(0x3f36b8), rgb(0x241f78)], 0.4),
        "ember" => sheets(y, edges, 5, &[rgb(0xffd08a), rgb(0xff9a5a), rgb(0xe8553a), rgb(0x9c2a35), rgb(0x3d1424)], 0.38),
        "tide" => sheets(y, edges, 7, &[rgb(0xc8f2e4), rgb(0x6fd6cf), rgb(0x24a0b5), rgb(0x0f6590), rgb(0x0a2f57)], 0.36),
        "paper" => sheets(y, edges, 5, &[rgb(0xf6f7fa), rgb(0xe9ebf1), rgb(0xdadde6)], 0.16),
        "ridges" => hills(y, edges, 6, &[rgb(0x2b3a72), rgb(0x6f6aa6), rgb(0xe0a3a0), rgb(0xffdcb0)], rgb(0x8a86b4), rgb(0x1c2140)),
        "dunes" => hills(y, edges, 5, &[rgb(0xf8dfb8), rgb(0xf9c790), rgb(0xf3a06c)], rgb(0xeaa26a), rgb(0x7a3420)),
        "forest" => hills(y, edges, 6, &[rgb(0xdaece9), rgb(0xbfdfd6), rgb(0x9ccabd)], rgb(0x8fbfae), rgb(0x0d2f2c)),
        "aurora" => lights(y, edges),
        _ => return None,
    })
}

/// Shares rows between a few threads.
fn rows(data: &mut [u8], row: usize, work: impl Fn(usize, &mut [u8]) + Sync) {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(6);
    let pieces = Mutex::new(data.chunks_mut(row * 8).enumerate());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let next = pieces.lock().unwrap_or_else(PoisonError::into_inner).next();
                let Some((i, piece)) = next else { break };
                piece.chunks_mut(row).enumerate().for_each(|(k, r)| work(i * 8 + k, r));
            });
        }
    });
}

/// One of our wallpapers in this size. None if this version does not know it.
pub fn paper(name: &str, (width, height): (u32, u32)) -> Option<NoteImage> {
    paint(name, 0.0, 0.0, &Edges::default())?;
    let k = 1.0 / width.min(height) as f32;
    let columns: Vec<(f32, Edges)> = (0..width).map(|x| (x as f32 + 0.5 - width as f32 / 2.0) * k).map(|x| (x, column(name, x))).collect();
    let mut rgba = vec![255; width as usize * height as usize * 4];
    rows(&mut rgba, width as usize * 4, |y, row| {
        let y = (y as f32 + 0.5 - height as f32 / 2.0) * k;
        for ((x, p), (from, edges)) in row.as_chunks_mut::<4>().0.iter_mut().enumerate().zip(&columns) {
            let c = paint(name, *from, y, edges).unwrap_or_default();
            // Less than one step, or wide gradients show bands.
            let grain = chance(x as i32, (y * 4096.0) as i32, 5) - 0.5;
            (0..3).for_each(|i| p[i] = (c[i] * 255.0 + 0.5 + grain).clamp(0.0, 255.0) as u8);
        }
    });
    Some(NoteImage { width, height, rgba })
}

/// Three times the mean of `reach` pixels to both sides, in one direction.
fn smear(from: &[u8], to: &mut [u8], (count, step): (usize, usize), (lines, line): (usize, usize), reach: usize) {
    let n = (2 * reach + 1) as u32;
    for l in 0..lines {
        for c in 0..3 {
            let at = |i: isize| u32::from(from[l * line + i.clamp(0, count as isize - 1) as usize * step + c]);
            let mut sum: u32 = (-(reach as isize)..=reach as isize).map(at).sum();
            for i in 0..count {
                to[l * line + i * step + c] = ((sum + n / 2) / n) as u8;
                sum = sum + at((i + reach + 1) as isize) - at(i as isize - reach as isize);
            }
        }
    }
}

/// `by` is from 0.0 to 1.0. All pictures must be opaque.
fn blurred(i: NoteImage, by: f32) -> NoteImage {
    let reach = by * 0.045 * i.width.min(i.height) as f32;
    if reach < 0.5 {
        return i;
    }
    // Nobody sees the difference, and it is many times faster.
    if reach >= 8.0 && i.width.min(i.height) >= 16 {
        return blurred(half(&i), by).twice((i.width, i.height));
    }
    let (w, h) = (i.width as usize, i.height as usize);
    let (mut a, mut b) = (i.rgba, vec![255; w * h * 4]);
    let reach = reach.ceil() as usize;
    for _ in 0..3 {
        smear(&a, &mut b, (w, 4), (h, w * 4), reach);
        smear(&b, &mut a, (h, w * 4), (w, 4), reach);
    }
    NoteImage { rgba: a, ..i }
}

fn half(i: &NoteImage) -> NoteImage {
    let (width, height) = (i.width.div_ceil(2), i.height.div_ceil(2));
    let from = i.rgba.as_chunks::<4>().0;
    let at = |x: u32, y: u32| from[(y.min(i.height - 1) * i.width + x.min(i.width - 1)) as usize];
    let rgba = (0..height).flat_map(|y| (0..width).flat_map(move |x| {
        let four = [at(2 * x, 2 * y), at(2 * x + 1, 2 * y), at(2 * x, 2 * y + 1), at(2 * x + 1, 2 * y + 1)];
        std::array::from_fn::<u8, 4, _>(|c| (four.iter().map(|p| u32::from(p[c])).sum::<u32>() / 4) as u8)
    })).collect();
    NoteImage { width, height, rgba }
}

trait Twice {
    fn twice(self, size: (u32, u32)) -> NoteImage;
}

impl Twice for NoteImage {
    /// In between, colours run evenly from one pixel to the next.
    fn twice(self, (width, height): (u32, u32)) -> NoteImage {
        let from = self.rgba.as_chunks::<4>().0;
        let near = |v: u32, most: u32| {
            let v = ((v as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, (most - 1) as f32);
            (v as u32, (v as u32 + 1).min(most - 1), v.fract())
        };
        let mut rgba = vec![255; width as usize * height as usize * 4];
        rows(&mut rgba, width as usize * 4, |y, row| {
            let (a, b, down) = near(y as u32, self.height);
            for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (l, r, across) = near(x as u32, self.width);
                let at = |x: u32, y: u32, c: usize| f32::from(from[(y * self.width + x) as usize][c]);
                for (c, v) in p[..3].iter_mut().enumerate() {
                    let line = |y| at(l, y, c) * (1.0 - across) + at(r, y, c) * across;
                    *v = (line(a) * (1.0 - down) + line(b) * down + 0.5) as u8;
                }
            }
        });
        NoteImage { width, height, rgba }
    }
}

/// L1. A picture of one's own as it lies behind a recording, for a window that
/// wants to show it.
pub fn picture_behind(path: &Path, size: (u32, u32), colors: (Color, Color)) -> anyhow::Result<NoteImage> {
    Ok(NoteImage { width: size.0, height: size.1, rgba: swoomo_notes::behind(path, size, colors)? })
}

/// L13. The same for a look that nobody wears yet. None if two colours are its
/// background.
pub fn look_behind(look: &Look, size: (u32, u32)) -> Option<NoteImage> {
    let f = look.edit.frame.as_ref()?;
    match f.wall.as_ref()? {
        Wall::Drawn(name) => paper(name, size),
        Wall::Own(_) => Some(NoteImage { width: size.0, height: size.1, rgba: swoomo_notes::behind_of(look.picture.as_ref()?, size, f.background).ok()? }),
    }
}

/// Two colours like the ones of this wallpaper, for what cannot show it: title
/// cards, and an older Swoomo.
pub fn paper_colors(name: &str) -> Option<(Color, Color)> {
    const SIZE: (u32, u32) = (48, 27);
    let p = paper(name, SIZE)?;
    let middle = |left: u32, top: u32| {
        let (wide, high) = (SIZE.0 / 3, SIZE.1 / 3);
        let all = (top..top + high).flat_map(|y| (left..left + wide).map(move |x| ((y * SIZE.0 + x) * 4) as usize));
        let mut sum = [0u32; 3];
        all.for_each(|i| (0..3).for_each(|c| sum[c] += u32::from(p.rgba[i + c])));
        sum.map(|v| (v / (wide * high)) as u8)
    };
    Some((middle(0, 0), middle(SIZE.0 * 2 / 3, SIZE.1 * 2 / 3)))
}

/// L13. How a video looks, as something that can travel. `pictures` is the
/// folder with its pictures.
pub fn pack(name: &str, edit: &Edit, pictures: &Path) -> Look {
    let mut edit = edit.look();
    let mut picture = None;
    if let Some(f) = &mut edit.frame
        && let Some(Wall::Own(file)) = &f.wall
    {
        picture = std::fs::read(pictures.join(file)).ok();
        // The two colours are left when it is gone.
        if picture.is_none() {
            f.wall = None;
        }
    }
    Look { name: name.into(), edit, picture }
}

/// The settings of a look, once its picture lies in this folder.
pub fn unpack(look: Look, pictures: &Path) -> anyhow::Result<Edit> {
    let Look { mut edit, picture, .. } = look;
    if let Some(f) = &mut edit.frame
        && let Some(Wall::Own(file)) = &mut f.wall
    {
        match &picture {
            Some(p) => *file = swoomo_notes::keep(p, pictures)?,
            None => f.wall = None,
        }
    }
    Ok(edit)
}

/// What a picture behind the recording depends on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Behind {
    pub wall: Wall,
    pub blur: f32,
    /// Below the clear parts of an own picture.
    pub colors: (Color, Color),
}

/// Makes these pictures once for every size, and remembers the last ones.
pub(crate) struct Walls {
    folder: PathBuf,
    kept: Mutex<Vec<Kept>>,
}

struct Kept {
    what: Behind,
    size: (u32, u32),
    /// None: it is missing, and nobody has to look for it again.
    image: Option<Arc<NoteImage>>,
}

/// The preview needs one size, and an export beside it another. Each may be
/// there with blur and without.
const MOST: usize = 6;
/// Lines of the sizes that are made, or a window that gets larger would need a
/// new picture for every step of the mouse.
const STEPS: [u32; 7] = [360, 540, 720, 900, 1080, 1440, 2160];

/// How large to make the picture for a video of this size.
pub(crate) fn sized(canvas: (f32, f32), size: (u32, u32)) -> (u32, u32) {
    let lines = size.0.min(size.1);
    match STEPS.iter().find(|s| **s >= lines) {
        Some(s) if *s != lines => {
            let k = *s as f32 / canvas.0.min(canvas.1);
            ((canvas.0 * k).round() as u32, (canvas.1 * k).round() as u32)
        }
        _ => size,
    }
}

impl Walls {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, kept: Mutex::default() }
    }

    pub fn get(&self, what: &Behind, size: (u32, u32)) -> Option<Arc<NoteImage>> {
        self.make(&mut self.kept.lock().unwrap_or_else(PoisonError::into_inner), what, size)
    }

    fn make(&self, kept: &mut Vec<Kept>, what: &Behind, size: (u32, u32)) -> Option<Arc<NoteImage>> {
        if let Some(i) = kept.iter().position(|k| k.size == size && k.what == *what) {
            let known = kept.remove(i);
            let image = known.image.clone();
            kept.insert(0, known);
            return image;
        }
        let image = if what.blur > 0.0 {
            // While someone moves the slider, nothing is read again.
            let sharp = self.make(kept, &Behind { blur: 0.0, ..what.clone() }, size);
            sharp.map(|i| Arc::new(blurred((*i).clone(), what.blur)))
        } else {
            let made = match &what.wall {
                Wall::Drawn(name) => paper(name, size),
                Wall::Own(file) => swoomo_notes::behind(&self.folder.join(file), size, what.colors).ok().map(|rgba| NoteImage { width: size.0, height: size.1, rgba }),
            };
            made.map(Arc::new)
        };
        kept.truncate(MOST - 1);
        kept.insert(0, Kept { what: what.clone(), size, image: image.clone() });
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l1_every_wallpaper_is_smooth_and_the_same_in_every_size() {
        for name in PAPERS {
            let (large, small) = (paper(name, (640, 360)).unwrap(), paper(name, (320, 180)).unwrap());
            let at = |i: &NoteImage, x: u32, y: u32| -> [i32; 3] { std::array::from_fn(|c| i32::from(i.rgba[((y * i.width + x) * 4) as usize + c])) };
            let mut far = 0;
            for (x, y) in (0..180).step_by(9).flat_map(|y| (0..320).step_by(7).map(move |x| (x, y))) {
                let (a, b) = (at(&large, 2 * x, 2 * y), at(&small, x, y));
                far += i32::from((0..3).any(|c| (a[c] - b[c]).abs() > 12));
            }
            // Only at the edges of hills.
            assert!(far < 60, "{name}: {far} of 920");
            assert!(paper(name, (90, 160)).is_some_and(|i| i.rgba.len() == 90 * 160 * 4), "{name}");
        }
        assert_eq!(paper("of the future", (16, 16)), None);
    }

    #[test]
    fn l1_pictures_are_made_once_for_a_size_and_a_window_needs_few_sizes() {
        let walls = Walls::new("/nowhere".into());
        let of = |wall, blur| Behind { wall, blur, colors: ([0; 3], [9; 3]) };
        let dawn = of(Wall::Drawn("dawn".into()), 0.0);
        let first = walls.get(&dawn, (320, 180)).unwrap();
        for i in 5..20 {
            assert!(walls.get(&Behind { blur: i as f32 / 20.0, ..dawn.clone() }, (320, 180)).is_some_and(|b| b != first));
            assert!(Arc::ptr_eq(&first, &walls.get(&dawn, (320, 180)).unwrap()));
        }
        assert!(walls.kept.lock().unwrap().len() <= MOST);
        // A picture that is gone, and a wallpaper of a later version.
        assert_eq!(walls.get(&of(Wall::Own("1.png".into()), 0.3), (320, 180)), None);
        assert_eq!(walls.get(&of(Wall::Drawn("later".into()), 0.0), (320, 180)), None);

        let canvas = (1920.0, 1080.0);
        assert_eq!([(640, 360), (1280, 720), (1920, 1080), (3840, 2160), (7680, 4320)].map(|s| sized(canvas, s)), [(640, 360), (1280, 720), (1920, 1080), (3840, 2160), (7680, 4320)]);
        assert_eq!([(900, 506), (905, 509), (960, 540)].map(|s| sized(canvas, s)), [(960, 540); 3]);
        assert_eq!(sized((1080.0, 1920.0), (500, 889)), (540, 960));
    }

    #[test]
    fn l13_a_picture_travels_with_its_look() {
        use swoomo_project::Frame;
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        // The other recording has another picture under this name.
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("1.png"), b"another").unwrap();
        let file = swoomo_notes::keep(b"mine", &a).unwrap();
        let edit = |wall| Edit { frame: Some(Frame { wall, ..Frame::default() }), cursor_size: 3.0, ..Edit::default() };
        let look = pack("x", &edit(Some(Wall::Own(file))), &a);
        let look = Look::from_bytes(&look.to_bytes().unwrap()).unwrap();
        for _ in 0..2 {
            assert_eq!(unpack(look.clone(), &b).unwrap(), edit(Some(Wall::Own("2.png".into()))));
        }
        assert_eq!(std::fs::read(b.join("2.png")).unwrap(), b"mine");
        assert_eq!(pack("x", &edit(Some(Wall::Own("9.png".into()))), &a).edit, edit(None));
        let ours = edit(Some(Wall::Drawn("silk".into())));
        assert_eq!(unpack(pack("x", &ours, &a), &b).unwrap(), ours);
    }

    #[test]
    fn l1_blur_keeps_the_brightness_and_takes_the_edges() {
        let (w, h) = (300u32, 200u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| if i % w < 150 { [0, 0, 0, 255] } else { [200, 100, 50, 255] }).collect();
        let sharp = NoteImage { width: w, height: h, rgba };
        assert_eq!(blurred(sharp.clone(), 0.0), sharp);
        for by in [0.1, 0.5, 1.0] {
            let b = blurred(sharp.clone(), by);
            assert_eq!((b.width, b.height, b.rgba.len()), (w, h, sharp.rgba.len()));
            let row: Vec<i32> = (0..w).map(|x| i32::from(b.rgba[((100 * w + x) * 4) as usize])).collect();
            assert!(row.windows(2).all(|v| v[0] <= v[1] + 1 && v[1] - v[0] < 60), "{by}: {row:?}");
            assert!(row[0] < 3 && row[299] > 197 && (90..=110).contains(&((row[149] + row[150]) / 2)), "{by}: {} {} {}", row[0], row[150], row[299]);
        }
    }
}

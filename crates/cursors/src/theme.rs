//! Learns a pointer's shape by comparing its picture with the cursor themes
//! on this computer. Themes come as Xcursor files on X11 and Wayland alike.

use crate::Shape;
use crate::built_in::BUILT_IN;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The average difference per pixel up to which two pictures are the same.
/// Wayland recordings are off by up to 2.4 of 255.
const SAME: f32 = 6.0;
/// Pictures of another size are compared through a small one of this width.
const SMALL: usize = 12;
const ALIKE: f32 = 20.0;

struct Known {
    shape: Shape,
    width: u32,
    height: u32,
    /// Blue, green, red and alpha, multiplied by alpha.
    pixels: Vec<u8>,
}

/// Pictures of all cursor themes found on this computer.
pub struct Themes(Vec<Known>);

fn folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let extra = std::env::var("XCURSOR_PATH").unwrap_or_default();
    let mut out: Vec<PathBuf> = extra.split(':').filter(|p| p.starts_with('/')).map(PathBuf::from).collect();
    if let Some(h) = home {
        out.extend([h.join(".icons"), h.join(".local/share/icons")]);
    }
    out.extend(data.split(':').filter(|p| p.starts_with('/')).map(|p| Path::new(p).join("icons")));
    out.push("/usr/share/icons".into());
    out
}

impl Themes {
    /// Reads the themes in which these picture sizes can occur.
    pub fn load(sizes: &HashSet<(u32, u32)>) -> Self {
        Self::load_from(&folders(), sizes)
    }

    fn load_from(folders: &[PathBuf], sizes: &HashSet<(u32, u32)>) -> Self {
        // Many names are links to one file.
        let mut files: HashMap<PathBuf, Vec<(u32, u32, Vec<u8>)>> = HashMap::new();
        let mut themes: Vec<PathBuf> = vec![];
        for f in folders {
            let mut inside: Vec<PathBuf> = std::fs::read_dir(f).into_iter().flatten().flatten().map(|e| e.path().join("cursors")).collect();
            inside.sort();
            for t in inside.into_iter().filter(|t| t.is_dir()) {
                let t = t.canonicalize().unwrap_or(t);
                if !themes.contains(&t) {
                    themes.push(t);
                }
            }
        }
        let mut known = vec![];
        for theme in themes {
            for shape in Shape::ALL {
                let mut seen = HashSet::new();
                for name in shape.names() {
                    let Ok(path) = theme.join(name).canonicalize() else { continue };
                    if !seen.insert(path.clone()) {
                        continue;
                    }
                    let images = files.entry(path.clone()).or_insert_with(|| std::fs::read(&path).map(|b| parse(&b, sizes)).unwrap_or_default());
                    known.extend(images.iter().map(|(w, h, p)| Known { shape, width: *w, height: *h, pixels: p.clone() }));
                }
            }
        }
        Self(known)
    }

    /// The shape of a picture whose colours are not multiplied by alpha. None
    /// for pointers that an app draws itself.
    pub fn shape(&self, width: u32, height: u32, rgba: &[u8]) -> Option<Shape> {
        let len = width as usize * height as usize * 4;
        if len == 0 || rgba.len() != len {
            return None;
        }
        let pixels: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, a]| {
            let m = |v: u8| (u16::from(v) * u16::from(a) / 255) as u8;
            [m(b), m(g), m(r), a]
        }).collect();
        let best = |all: &mut dyn Iterator<Item = (Shape, f32)>, most: f32| {
            // The first one wins when several are equally close.
            all.filter(|d| d.1 <= most).reduce(|a, b| if b.1 < a.1 - 0.01 { b } else { a }).map(|d| d.0)
        };
        let same_size = self.0.iter().filter(|k| (k.width, k.height) == (width, height));
        best(&mut same_size.map(|k| (k.shape, difference(&k.pixels, &pixels))), SAME).or_else(|| {
            // Scaled by the desktop.
            let small = shrink(&pixels, width, height);
            best(&mut self.0.iter().map(|k| (k.shape, difference(&shrink(&k.pixels, k.width, k.height), &small))), ALIKE)
        }).or_else(|| built_in(width, height, &pixels))
    }
}

fn built_in(width: u32, height: u32, pixels: &[u8]) -> Option<Shape> {
    let row = |p: &[[u8; 4]]| p.iter().fold(0, |r, p| r << 1 | u32::from(p[3] >= 128));
    let same = |b: &&(Shape, u32, &[u32])| {
        (b.1, b.2.len()) == (width, height as usize) && pixels.as_chunks::<4>().0.chunks_exact(width as usize).map(row).eq(b.2.iter().copied())
    };
    BUILT_IN.iter().find(same).map(|b| b.0)
}

fn difference(a: &[u8], b: &[u8]) -> f32 {
    let sum: u64 = a.iter().zip(b).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    sum as f32 / (a.len() as f32 / 2.0)
}

/// The mean colours of `SMALL` x `SMALL` parts.
fn shrink(pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut sum = vec![[0u32; 4]; SMALL * SMALL];
    let mut count = vec![0u32; SMALL * SMALL];
    for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let at = (i / w * SMALL / h) * SMALL + i % w * SMALL / w;
        count[at] += 1;
        for (s, v) in sum[at].iter_mut().zip(p) {
            *s += u32::from(*v);
        }
    }
    sum.iter().zip(count).flat_map(|(s, n)| s.map(|v| (v / n.max(1)) as u8)).collect()
}

/// Images of an Xcursor file in the wanted sizes, or else its largest ones.
/// Animated cursors have many.
fn parse(file: &[u8], sizes: &HashSet<(u32, u32)>) -> Vec<(u32, u32, Vec<u8>)> {
    let number = |at: usize| Some(u32::from_le_bytes(file.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize);
    let read = || -> Option<Vec<(u32, u32, Vec<u8>)>> {
        if file.get(..4)? != b"Xcur" {
            return None;
        }
        let (head, count) = (number(4)?, number(12)?.min(10_000));
        let mut all = vec![];
        for i in 0..count {
            let entry = head.checked_add(i * 12)?;
            if number(entry)? != 0xFFFD_0002 {
                continue;
            }
            let at = number(entry + 8)?;
            let (w, h) = (number(at.checked_add(16)?)?, number(at + 20)?);
            if (1..=1024).contains(&w) && (1..=1024).contains(&h) {
                all.push((w as u32, h as u32, at + 36));
            }
        }
        let any = all.iter().any(|a| sizes.contains(&(a.0, a.1)));
        let largest = all.iter().map(|a| (a.0, a.1)).max()?;
        let wanted = |s: (u32, u32)| if any { sizes.contains(&s) } else { s == largest };
        Some(all.into_iter().filter(|a| wanted((a.0, a.1))).filter_map(|(w, h, at)| Some((w, h, file.get(at..at + (w * h * 4) as usize)?.to_vec()))).collect())
    };
    read().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An Xcursor file with these pictures.
    fn file(images: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
        let mut out = b"Xcur".to_vec();
        let put = |out: &mut Vec<u8>, v: &[u32]| v.iter().for_each(|v| out.extend(v.to_le_bytes()));
        put(&mut out, &[16, 0x10000, images.len() as u32]);
        let mut at = 16 + 12 * images.len() as u32;
        for (w, h, _) in images {
            put(&mut out, &[0xFFFD_0002, *w, at]);
            at += 36 + w * h * 4;
        }
        for (w, h, p) in images {
            put(&mut out, &[36, 0xFFFD_0002, *w, 1, *w, *h, 0, 0, 0]);
            out.extend(p);
        }
        out
    }

    /// A solid block covering part of a picture, colours multiplied by alpha.
    fn block(size: u32, part: impl Fn(f32, f32) -> bool) -> Vec<u8> {
        (0..size * size)
            .flat_map(|i| {
                let (x, y) = ((i % size) as f32 + 0.5, (i / size) as f32 + 0.5);
                if part(x / size as f32, y / size as f32) { [200, 100, 50, 255] } else { [0; 4] }
            })
            .collect()
    }

    fn straight(bgra: &[u8]) -> Vec<u8> {
        bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
    }

    #[test]
    fn c1_shapes_are_found_by_their_picture() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("Some/cursors");
        std::fs::create_dir_all(&dir).unwrap();
        let bar = |s| block(s, |x, _| (0.4..0.6).contains(&x));
        let wide = |s| block(s, |_, y| (0.3..0.7).contains(&y));
        std::fs::write(dir.join("text"), file(&[(24, 24, bar(24)), (48, 48, bar(48))])).unwrap();
        std::fs::write(dir.join("ew-resize"), file(&[(24, 24, wide(24))])).unwrap();
        std::os::unix::fs::symlink("ew-resize", dir.join("left_side")).unwrap();
        std::fs::write(dir.join("wait"), b"Xcur and then nothing useful").unwrap();
        let find = |s: u32, p: &[u8]| Themes::load_from(&[t.path().into()], &HashSet::from([(s, s)])).shape(s, s, &straight(p));
        assert_eq!(find(24, &bar(24)), Some(Shape::Text));
        assert_eq!(find(48, &bar(48)), Some(Shape::Text));
        assert_eq!(find(24, &wide(24)), Some(Shape::ResizeH));
        // A size that no theme has.
        assert_eq!(find(37, &wide(37)), Some(Shape::ResizeH));
        // An app's own pointer.
        assert_eq!(find(24, &block(24, |x, y| x + y < 0.7)), None);
        assert_eq!(find(24, &[]), None);
    }

    #[test]
    fn c3_the_built_in_arrow_is_known() {
        // As an X server without themes gives it: black with a white edge.
        let rows = ["##        ", "###       ", "####      ", "#####     ", "######    ", "#######   ", "########  ", "######### "];
        let tail = ["##########", "##########", "#######   ", "### ####  ", "##  ####  ", "     #### ", "     #### ", "      ##  "];
        let shape = |rows: Vec<&str>| {
            let rgba: Vec<u8> = rows.iter().flat_map(|r| r.bytes()).flat_map(|b| if b == b'#' { [0, 0, 0, 255] } else { [0; 4] }).collect();
            Themes(vec![]).shape(10, 16, &rgba)
        };
        assert_eq!(shape([rows, tail].concat()), Some(Shape::Arrow));
        assert_eq!(shape([tail, rows].concat()), None);
    }

    #[test]
    fn broken_theme_files_are_ignored() {
        let good = file(&[(8, 8, vec![9; 256])]);
        for cut in 0..good.len() {
            assert!(parse(&good[..cut], &HashSet::new()).is_empty(), "{cut}");
        }
        assert_eq!(parse(&good, &HashSet::new()).len(), 1);
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] = 255;
            parse(&bad, &HashSet::new());
        }
    }
}

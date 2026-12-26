//! C10. Pressed keys, as on a keyboard or as one line of text.

use crate::{Drawn, Painter, paint, shapes::round_box};
use swoomo_project::{Color, KeyStyle, Note, TextStyle};
use tiny_skia::{FillRule, Pixmap, Transform};

/// One key: its height, how thick it is, and the least width. All lengths are in
/// pixels of a video of 1080 lines.
const KEY: f32 = 100.0;
const THICK: f32 = 12.0;
const LEAST: f32 = 104.0;
const CORNER: f32 = 22.0;
/// Between two keys, and from the letters to the edge.
const GAP: f32 = 16.0;
const SIDE: f32 = 32.0;
const LETTERS: f32 = 42.0;
/// The label.
const LABEL: f32 = 88.0;
const LABEL_SIDE: f32 = 40.0;
/// How far the shadow reaches.
const SHADOW: f32 = 26.0;

/// What to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Caps<'a> {
    /// What stands on them.
    pub keys: &'a [String],
    pub style: KeyStyle,
    pub dark: bool,
}

/// Colours of the side of a key, its edge, its top and its letters.
fn colors(dark: bool) -> [Color; 4] {
    if dark { [[13, 14, 19], [44, 46, 57], [58, 61, 74], [255; 3]] } else { [[201, 204, 216], [241, 242, 246], [255; 3], [35, 37, 46]] }
}

fn letters(words: &str, color: Color) -> Note {
    Note { words: words.into(), style: TextStyle::Plain, size: LETTERS, color, ..Note::default() }
}

impl Painter {
    fn wide(&mut self, words: &str) -> f32 {
        self.set(&letters(words, [0; 3]), 0.0).width
    }

    /// How wide and high it is, without its shadow.
    pub fn caps_size(&mut self, c: &Caps) -> (f32, f32) {
        match c.style {
            KeyStyle::Drawn => {
                let all: f32 = c.keys.iter().map(|k| (self.wide(k) + 2.0 * SIDE).max(LEAST)).sum();
                (all + GAP * c.keys.len().saturating_sub(1) as f32, KEY + THICK)
            }
            KeyStyle::Label => (self.wide(&c.keys.join(" + ")) + 2.0 * LABEL_SIDE, LABEL),
        }
    }

    /// Draws them, with this many pixels for each one of a video of 1080 lines.
    /// `left` and `top` count from the corner without the shadow.
    pub fn caps(&mut self, c: &Caps, pixels: f32) -> Option<Drawn> {
        let (width, height) = self.caps_size(c);
        let edge = (SHADOW * pixels).ceil() + 1.0;
        let side = |v: f32| ((v * pixels).ceil() + 2.0 * edge) as u32;
        let mut p = Pixmap::new(side(width), side(height))?;
        let to = Transform::from_row(pixels, 0.0, 0.0, pixels, edge, edge);
        let field = |p: &mut Pixmap, x: f32, y: f32, (w, h): (f32, f32), corner: f32, color: Color, alpha: f32| {
            if let Some(b) = round_box(w, h, corner) {
                p.fill_path(&b, &paint(color, alpha), FillRule::Winding, to.pre_translate(x + w / 2.0, y + h / 2.0), None);
            }
        };
        // Many faint ones look like a soft one.
        let shade = |p: &mut Pixmap, x: f32, w: f32, h: f32, corner: f32| {
            const STEPS: usize = 9;
            for i in 0..STEPS {
                let by = 16.0 - 24.0 * i as f32 / STEPS as f32;
                field(p, x - by, 10.0 - by, (w + 2.0 * by, h + 2.0 * by), corner + by, [14, 8, 36], 0.045);
            }
        };
        match c.style {
            KeyStyle::Label => {
                let (ground, ink) = if c.dark { ([21, 22, 28], [255; 3]) } else { ([255; 3], [28, 29, 37]) };
                shade(&mut p, 0.0, width, height, 24.0);
                field(&mut p, 0.0, 0.0, (width, height), 24.0, ground, 0.94);
                self.line_of_capitals(&mut p, &letters(&c.keys.join(" + "), ink), to.pre_translate(width / 2.0, height / 2.0));
            }
            KeyStyle::Drawn => {
                let [below, rim, top, ink] = colors(c.dark);
                let mut x = 0.0;
                for k in c.keys {
                    let w = (self.wide(k) + 2.0 * SIDE).max(LEAST);
                    shade(&mut p, x, w, KEY + THICK, CORNER);
                    field(&mut p, x, 0.0, (w, KEY + THICK), CORNER, below, 1.0);
                    field(&mut p, x, 0.0, (w, KEY), CORNER, rim, 1.0);
                    field(&mut p, x + 7.0, 4.0, (w - 14.0, KEY - 14.0), CORNER - 5.0, top, 1.0);
                    self.line_of_capitals(&mut p, &letters(k, ink), to.pre_translate(x + w / 2.0, 4.0 + (KEY - 14.0) / 2.0));
                    x += w + GAP;
                }
            }
        }
        Some(Drawn { left: -edge as i32, top: -edge as i32, width: p.width(), height: p.height(), level: 1.0, rgba: p.take() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c10_keys_are_drawn() {
        let mut p = Painter::new(std::path::PathBuf::new());
        let of = |k: &[&str]| k.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>();
        let (long, one) = (of(&["Ctrl", "Shift", "P"]), of(&["P"]));
        for style in [KeyStyle::Drawn, KeyStyle::Label] {
            for dark in [false, true] {
                let c = Caps { keys: &long, style, dark };
                let (w, h) = p.caps_size(&c);
                assert!(w > p.caps_size(&Caps { keys: &one, ..c }).0 * 2.0 && (80.0..120.0).contains(&h), "{w} {h}");
                let (small, large) = (p.caps(&c, 0.5).unwrap(), p.caps(&c, 2.0).unwrap());
                assert!((large.width as f32 - 2.0 * w).abs() < 4.0 * SHADOW + 8.0 && small.width * 3 < large.width);
                // Letters and ground differ, and the corner is empty.
                let middle: Vec<u8> = large.rgba.as_chunks::<4>().0.iter().skip(large.width as usize * (large.height as usize / 2)).take(large.width as usize).map(|p| p[1]).collect();
                let (low, high) = (middle.iter().min().unwrap(), middle.iter().max().unwrap());
                assert!(high - low > 120, "{low} {high}");
                assert_eq!(large.rgba[3], 0);
            }
        }
    }
}

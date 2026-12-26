//! The icons. Each is one short line of text, as in the approved design, and is
//! drawn as lines. So they are sharp at any size and need no font.
//!
//! The field is 20 wide and 20 high. The letters are those of an SVG path: M, L,
//! H, V, C, S, A and Z, small ones count from where the pen is. Three are our
//! own: `O x y radius` is a circle, `R x y width height corners` a round box, and
//! `F` fills what comes next instead of drawing its line.

use eframe::egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::LazyLock;

/// The thickness of a line in the field.
const LINE: f32 = 1.6;

macro_rules! icons {
    ($($name:ident $text:literal)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($name,)*
        }

        const ALL: &[(Icon, &str)] = &[$((Icon::$name, $text),)*];
    };
}

icons! {
    Area "M3 7V5.5a2 2 0 0 1 2-2h2M13 3.5h2a2 2 0 0 1 2 2V7M17 13v1.5a2 2 0 0 1-2 2h-2M7 16.5H5a2 2 0 0 1-2-2V13 F O10 10 1.4"
    Arrow "M4 16L16 4M8.4 4H16v7.6"
    Back "M12 5l-5 5 5 5"
    Background "R2.5 3.5 15 13 3 M3 14l4.2-4.2 3.3 3.2 2.3-2.2 4.4 4 O13 7.4 1.2"
    Bin "M3.5 5.5h13M8 5.5V3.3h4v2.2M5.2 5.5l.8 11h8l.8-11"
    Box "R3 4.5 14 11 2"
    Bubble "M5 3.8h10a2.2 2.2 0 0 1 2.2 2.2v5.6a2.2 2.2 0 0 1-2.2 2.2H9.6L6 17v-3.2H5a2.2 2.2 0 0 1-2.2-2.2V6A2.2 2.2 0 0 1 5 3.8z M6.8 7.4h6.4M6.8 10.3h3.8"
    Camera "O10 8 5.2 O10 8 1.8 M6 16.6h8M10 13.2v3.4"
    Cards "R3 3.5 6 5.5 1.5 R11 3.5 6 5.5 1.5 R3 11 6 5.5 1.5 R11 11 6 5.5 1.5"
    Check "M4.5 10.5l3.7 3.7 7.3-8"
    Circle "O10 10 6.8"
    Click "O10 10 2 M10 2.6v2M10 15.4v2M2.6 10h2M15.4 10h2M4.8 4.8l1.4 1.4M13.8 13.8l1.4 1.4M15.2 4.8l-1.4 1.4M6.2 13.8l-1.4 1.4"
    Clip "O10 10 7.2 FM8.2 6.9l5 3.1-5 3.1zM8.2 6.9l5 3.1-5 3.1z"
    Close "M5.5 5.5l9 9M14.5 5.5l-9 9"
    Cover "FR3 5 14 10 2.4"
    Crop "M5.5 2v12.5H18M2 5.5h12.5V18"
    Cursor "M5 3l10.5 6.6-4.9 1.1-2.6 4.6z"
    Cut "M10 2.5v15M6.5 5.5h-2a2 2 0 0 0-2 2v5a2 2 0 0 0 2 2h2M13.5 5.5h2a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2"
    Dice "R3 3 14 14 3.2 FO6.8 6.8 1.2FO13.2 6.8 1.2FO10 10 1.2FO6.8 13.2 1.2FO13.2 13.2 1.2"
    Disk "M3.5 5.2a6.5 2.6 0 1 0 13 0a6.5 2.6 0 1 0-13 0v9.6c0 1.4 2.9 2.6 6.5 2.6s6.5-1.2 6.5-2.6V5.2M3.5 10c0 1.4 2.9 2.6 6.5 2.6s6.5-1.2 6.5-2.6"
    Dot "FO10 10 5"
    Dots "FO5 5 1.5FO10 5 1.5FO15 5 1.5FO5 10 1.5FO10 10 1.5FO15 10 1.5FO5 15 1.5FO10 15 1.5FO15 15 1.5"
    Down "M6 8l4 4 4-4"
    Eye "M2 10s3-5.2 8-5.2S18 10 18 10s-3 5.2-8 5.2S2 10 2 10z O10 10 2.2"
    EyeOff "M2 10s3-5.2 8-5.2S18 10 18 10s-3 5.2-8 5.2S2 10 2 10z M4.4 16.4L15.6 3.6"
    Find "O8.8 8.8 5.4 M12.9 12.9L17 17"
    Flag "M5 17.5v-15M5 3.5h10l-2.4 3.6L15 10.7H5"
    Folder "M2.5 5.5a1.5 1.5 0 0 1 1.5-1.5h3.5l2 2.2H16a1.5 1.5 0 0 1 1.5 1.5v7A1.5 1.5 0 0 1 16 16.2H4a1.5 1.5 0 0 1-1.5-1.5z"
    Gear "O10 10 2.9 M8.4 3.9l.4-2.4h2.4l.4 2.4 1.6.7 2-1.5 1.7 1.7-1.5 2 .7 1.6 2.4.4v2.4l-2.4.4-.7 1.6 1.5 2-1.7 1.7-2-1.5-1.6.7-.4 2.4h-2.4l-.4-2.4-1.6-.7-2 1.5-1.7-1.7 1.5-2-.7-1.6-2.4-.4v-2.4l2.4-.4.7-1.6-1.5-2 1.7-1.7 2 1.5z"
    Grip "FO7.4 4.6 1.3FO12.6 4.6 1.3FO7.4 10 1.3FO12.6 10 1.3FO7.4 15.4 1.3FO12.6 15.4 1.3"
    Info "O10 10 7.3 M10 9.3v4.2M10 6.5h.01"
    Keys "R1.8 5 16.4 10.5 2.4 M5 8.3h.01M8.3 8.3h.01M11.7 8.3h.01M15 8.3h.01M6.5 12.2h7"
    Music "M7.5 14.8V4.8l8-1.8v10 O5.3 14.8 2.2 O13.3 13 2.2"
    Swap "M4 8a6.2 6.2 0 0 1 11-2l1 1.5M16 3.5v4h-4M16 12a6.2 6.2 0 0 1-11 2l-1-1.5M4 16.5v-4h4"
    Lens "O11.4 8.6 5.8 M7.2 12.8L3 17M8.4 8.2a3 3 0 0 1 2.6-2.6"
    Light "M3 6.5V5a2 2 0 0 1 2-2h1.5M13.5 3H15a2 2 0 0 1 2 2v1.5M17 13.5V15a2 2 0 0 1-2 2h-1.5M6.5 17H5a2 2 0 0 1-2-2v-1.5 O10 10 3.2"
    Line "M4 16L16 4"
    Lock "R4.4 9 11.2 8 2.4 M6.8 9V6.6a3.2 3.2 0 0 1 6.4 0V9"
    Menu "M3.5 5.5h13M3.5 10h13M3.5 14.5h13"
    Microphone "R7.3 2.5 5.4 9.5 2.7 M4.5 9.5a5.5 5.5 0 0 0 11 0M10 15v2.5"
    Minus "M4.5 10h11"
    More "FO4.6 10 1.5FO10 10 1.5FO15.4 10 1.5"
    On "M8 5l5 5-5 5"
    OpenVideo "M17.5 9.6V6.5A2.5 2.5 0 0 0 15 4H5a2.5 2.5 0 0 0-2.5 2.5v7A2.5 2.5 0 0 0 5 16h4.6M6 4v12M2.5 8H6M2.5 12H6 M14.8 12v5.6M12 14.8h5.6"
    Palette "M10 2.8a7.2 7.2 0 1 0 0 14.4c1.3 0 1.9-.9 1.6-2-.4-1.3.4-2.4 1.8-2.4h1.7c1.3 0 2.1-1 2.1-2.4C17.2 6 14 2.8 10 2.8z FO6.2 9.4 1.1FO8.6 6.2 1.1FO12.6 6.6 1.1"
    Pause "FR5.4 4.4 3.2 11.2 1 FR11.4 4.4 3.2 11.2 1"
    Pen "M3.8 16.2l1-3.9 8.3-8.3a1.7 1.7 0 0 1 2.4 0l.5.5a1.7 1.7 0 0 1 0 2.4l-8.3 8.3zM11.6 5.5l2.9 2.9"
    Picture "R2.8 4.2 14.4 11.6 2 O7 8.2 1.3 M3.2 14.2l4-3.6 3 2.6 3.2-3.4 3.6 3.6"
    PictureBack "M5 4.5v11M15.5 5l-7.5 5 7.5 5z"
    PictureOn "M15 4.5v11M4.5 5l7.5 5-7.5 5z"
    Pixels "FR3.4 3.4 4.4 4.4 .8 FR12.2 3.4 4.4 4.4 .8 FR7.8 7.8 4.4 4.4 .8 FR3.4 12.2 4.4 4.4 .8 FR12.2 12.2 4.4 4.4 .8"
    Play "FM6.5 4.2l9 5.8-9 5.8zM6.5 4.2l9 5.8-9 5.8z"
    Plus "M10 4.5v11M4.5 10h11"
    Press "R2.8 3 14.4 14 3.2 R5.6 5 8.8 8 1.8"
    Recent "M3.6 6.8A7 7 0 1 1 3 10.6M3.2 3.2v3.8H7M10 6.4v4l2.8 1.7"
    Record "O10 10 7.3 FO10 10 3.8"
    Redo "M13 4l3.5 3.5L13 11M16 7.5H8.5a4.5 4.5 0 0 0 0 9H12"
    Screen "R2.5 3.5 15 10.5 2.5 M10 14v3M6.8 17h6.4"
    SecondBack "M9.8 4.4a6.6 6.6 0 1 1-6.4 6.6M12.3 1.9L9.7 4.4l2.6 2.5M9 9.6l1.5-1.1v5.2"
    SecondOn "M10.2 4.4a6.6 6.6 0 1 0 6.4 6.6M7.7 1.9l2.6 2.5-2.6 2.5M9 9.6l1.5-1.1v5.2"
    Shapes "R2.6 8.2 9 9 2 M8.6 5.6a4.5 4.5 0 1 1 5.8 5.8"
    Speaker "M3 7.8v4.4h2.8L10 16V4L5.8 7.8zM13 7.2a4 4 0 0 1 0 5.6M15.4 4.8a7.3 7.3 0 0 1 0 10.4"
    SpeakerOff "M3 7.8v4.4h2.8L10 16V4L5.8 7.8zM13.2 7.8l4.4 4.4M17.6 7.8l-4.4 4.4"
    Star "M10.0 3.0L12.0 7.8L17.2 8.3L13.2 11.7L14.5 16.7L10.0 14.0L5.5 16.7L6.8 11.7L2.8 8.3L8.0 7.8z"
    StarOn "FM10.0 3.0L12.0 7.8L17.2 8.3L13.2 11.7L14.5 16.7L10.0 14.0L5.5 16.7L6.8 11.7L2.8 8.3L8.0 7.8zM10.0 3.0L12.0 7.8L17.2 8.3L13.2 11.7L14.5 16.7L10.0 14.0L5.5 16.7L6.8 11.7L2.8 8.3L8.0 7.8z"
    Step "O10 10 7.3 M8.4 7.7l2-1.4v7.4"
    Stop "FR5 5 10 10 2"
    Text "M4 5.6V4h12v1.6M10 4v12M7.6 16h4.8"
    Timer "O10 11.2 6.2 M8 2.6h4M10 7.9v3.5l2.2 1.5"
    Title "R2.5 4 15 12 2.5 M6.6 8.4v-1h6.8v1M10 7.4v5.4"
    Undo "M7 4L3.5 7.5 7 11M4 7.5h7.5a4.5 4.5 0 0 1 0 9H8"
    Unlock "R4.4 9 11.2 8 2.4 M6.8 9V6.2a3.2 3.2 0 0 1 6-1.6"
    Video "R2.5 4 15 12 2.5 M6 4v12M14 4v12M2.5 8H6M2.5 12H6M14 8h3.5M14 12h3.5"
    Whole "M3 7V4.5A1.5 1.5 0 0 1 4.5 3H7M13 3h2.5A1.5 1.5 0 0 1 17 4.5V7M17 13v2.5a1.5 1.5 0 0 1-1.5 1.5H13M7 17H4.5A1.5 1.5 0 0 1 3 15.5V13"
    Window "R2.5 3.5 15 13 3 M2.5 7.6h15M5.2 5.6h.01M7.5 5.6h.01"
    Zoom "O8.6 8.6 5.4 M12.7 12.7L17 17M8.6 6.4v4.4M6.4 8.6h4.4"
}

/// One piece of an icon, seen from the middle of the field.
#[derive(Debug, Clone, PartialEq)]
enum Part {
    /// Lines, and whether the last point joins the first one again.
    Line(Vec<Pos2>, bool),
    Filled(Vec<Pos2>),
    Circle(Pos2, f32, bool),
    Box(Rect, f32, bool),
}

struct Reader<'a> {
    text: &'a str,
}

impl Reader<'_> {
    fn skip(&mut self) {
        self.text = self.text.trim_start_matches([' ', ',']);
    }

    fn letter(&mut self) -> Option<char> {
        self.skip();
        let c = self.text.chars().next().filter(char::is_ascii_alphabetic)?;
        self.text = &self.text[1..];
        Some(c)
    }

    /// "4.2-4.2.5" are three numbers.
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let mut dot = false;
        let end = self.text.char_indices().find(|(i, c)| match c {
            '-' => *i > 0,
            '.' => std::mem::replace(&mut dot, true),
            c => !c.is_ascii_digit(),
        });
        let (now, rest) = self.text.split_at(end.map_or(self.text.len(), |e| e.0));
        let v = now.parse().ok()?;
        self.text = rest;
        Some(v)
    }

    fn point(&mut self) -> Option<Vec2> {
        Some(vec2(self.number()?, self.number()?))
    }
}

fn curve(out: &mut Vec<Pos2>, a: Pos2, b: Pos2, c: Pos2, d: Pos2) {
    let steps = ((a - b).length() + (b - c).length() + (c - d).length()).mul_add(1.2, 4.0).min(24.0) as usize;
    out.extend((1..=steps).map(|i| {
        let t = i as f32 / steps as f32;
        a.lerp(b, t).lerp(b.lerp(c, t), t).lerp(b.lerp(c, t).lerp(c.lerp(d, t), t), t)
    }));
}

/// A part of an ellipse, as an SVG path describes it.
fn arc(out: &mut Vec<Pos2>, from: Pos2, radius: Vec2, large: bool, right: bool, to: Pos2) {
    let d = (from - to) / 2.0;
    // Too small to reach the other point: it grows.
    let r = radius * (d / radius).length().max(1.0);
    let far = (r.x * d.y).powi(2) + (r.y * d.x).powi(2);
    let k = (((r.x * r.y).powi(2) - far) / far).max(0.0).sqrt() * if large == right { -1.0 } else { 1.0 };
    let off = vec2(k * r.x * d.y / r.y, -k * r.y * d.x / r.x);
    let middle = from.lerp(to, 0.5) + off;
    let (a, b) = (((d - off) / r).angle(), ((-d - off) / r).angle());
    let by = if right { (b - a).rem_euclid(TAU) } else { -(a - b).rem_euclid(TAU) };
    let steps = (by.abs() * 5.0).ceil().max(2.0) as usize;
    out.extend((1..=steps).map(|i| middle + Vec2::angled(a + by * i as f32 / steps as f32) * r));
}

/// Reads the text of an icon. None if there is a mistake in it.
fn read(text: &str) -> Option<Vec<Part>> {
    const MIDDLE: Vec2 = Vec2::splat(10.0);
    let mut r = Reader { text };
    let (mut out, mut line, mut fill) = (vec![], vec![], false);
    let mut put = |line: &mut Vec<Pos2>, fill: &mut bool, closed: bool| {
        if line.len() > 1 {
            let line = line.iter().map(|p| *p - MIDDLE).collect();
            out.push(if std::mem::take(fill) { Part::Filled(line) } else { Part::Line(line, closed) });
        }
        line.clear();
    };
    let (mut at, mut start, mut pull, mut last) = (Pos2::ZERO, Pos2::ZERO, Pos2::ZERO, 'M');
    let mut shapes = vec![];
    while !r.text.trim().is_empty() {
        // Without a new letter, the last one goes on. After M come lines.
        let c = r.letter().unwrap_or(match last {
            'M' => 'L',
            'm' => 'l',
            c => c,
        });
        let base = if c.is_ascii_lowercase() { at.to_vec2() } else { Vec2::ZERO };
        match c.to_ascii_uppercase() {
            'M' => {
                put(&mut line, &mut fill, false);
                at = (base + r.point()?).to_pos2();
                start = at;
                line.push(at);
            }
            'L' | 'H' | 'V' => {
                at = match c.to_ascii_uppercase() {
                    'H' => pos2(base.x + r.number()?, at.y),
                    'V' => pos2(at.x, base.y + r.number()?),
                    _ => (base + r.point()?).to_pos2(),
                };
                line.push(at);
            }
            'C' | 'S' => {
                let first = if c.eq_ignore_ascii_case(&'C') { base + r.point()? } else { at.to_vec2() * 2.0 - pull.to_vec2() };
                let (second, end) = (base + r.point()?, (base + r.point()?).to_pos2());
                // Only right after another curve does it go on as that one did.
                let first = if c.eq_ignore_ascii_case(&'S') && !"CcSs".contains(last) { at.to_vec2() } else { first };
                curve(&mut line, at, first.to_pos2(), second.to_pos2(), end);
                (at, pull) = (end, second.to_pos2());
            }
            'A' => {
                let radius = r.point()?;
                r.number()?;
                let (large, right) = (r.number()? != 0.0, r.number()? != 0.0);
                let end = (base + r.point()?).to_pos2();
                arc(&mut line, at, radius, large, right, end);
                at = end;
            }
            'Z' => {
                put(&mut line, &mut fill, true);
                at = start;
                line.push(at);
            }
            'O' => {
                put(&mut line, &mut fill, false);
                let (middle, radius) = (r.point()?, r.number()?);
                shapes.push(Part::Circle((middle - MIDDLE).to_pos2(), radius, std::mem::take(&mut fill)));
            }
            'R' => {
                put(&mut line, &mut fill, false);
                let (corner, size, round) = (r.point()?, r.point()?, r.number()?);
                shapes.push(Part::Box(Rect::from_min_size((corner - MIDDLE).to_pos2(), size), round, std::mem::take(&mut fill)));
            }
            'F' => {
                put(&mut line, &mut fill, false);
                fill = true;
            }
            _ => return None,
        }
        last = c;
    }
    put(&mut line, &mut fill, false);
    out.extend(shapes);
    Some(out)
}

static DRAWINGS: LazyLock<HashMap<Icon, Vec<Part>>> = LazyLock::new(|| ALL.iter().map(|(i, text)| (*i, read(text).unwrap_or_default())).collect());

/// Draws into a square around `c`, `s` wide.
pub fn icon(p: &Painter, i: Icon, c: Pos2, s: f32, color: Color32) {
    let k = s / 20.0;
    let line = Stroke::new(LINE * k, color);
    let place = |all: &[Pos2]| all.iter().map(|q| c + q.to_vec2() * k).collect::<Vec<_>>();
    for part in DRAWINGS.get(&i).into_iter().flatten() {
        match part {
            Part::Line(points, closed) => {
                let points = place(points);
                if *closed {
                    p.add(Shape::closed_line(points, line));
                    continue;
                }
                // Round ends. A line without any length is a dot.
                let ends = [points[0], points[points.len() - 1]];
                if ends[0].distance(ends[1]) < 0.2 * k && points.len() == 2 {
                    p.circle_filled(ends[0], LINE * 0.62 * k, color);
                    continue;
                }
                p.add(Shape::line(points, line));
                for e in ends {
                    p.circle_filled(e, LINE * 0.5 * k, color);
                }
            }
            Part::Filled(points) => drop(p.add(Shape::convex_polygon(place(points), color, Stroke::NONE))),
            Part::Circle(middle, r, false) => drop(p.circle_stroke(c + middle.to_vec2() * k, r * k, line)),
            Part::Circle(middle, r, true) => drop(p.circle_filled(c + middle.to_vec2() * k, r * k, color)),
            Part::Box(b, round, fill) => {
                let b = Rect::from_min_max(c + b.min.to_vec2() * k, c + b.max.to_vec2() * k);
                let round = CornerRadius::same((round * k).round() as u8);
                if *fill {
                    p.rect_filled(b, round, color);
                } else {
                    p.rect_stroke(b, round, line, StrokeKind::Middle);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u1_every_icon_can_be_read_and_stays_in_its_field() {
        for (i, text) in ALL {
            let parts = read(text).unwrap_or_else(|| panic!("{i:?} has a mistake"));
            assert!(!parts.is_empty(), "{i:?} is empty");
            let inside = |p: &Pos2| p.x.abs() <= 9.4 && p.y.abs() <= 9.4;
            for p in &parts {
                let ok = match p {
                    Part::Line(all, _) | Part::Filled(all) => all.iter().all(inside),
                    Part::Circle(m, r, _) => m.x.abs() + r <= 9.4 && m.y.abs() + r <= 9.4,
                    Part::Box(b, ..) => inside(&b.min) && inside(&b.max),
                };
                assert!(ok, "{i:?} leaves its field: {p:?}");
            }
        }
    }

    /// The first one was crooked.
    #[test]
    fn u1_the_gear_has_eight_teeth_and_looks_the_same_from_every_side() {
        let parts = ALL.iter().find(|i| i.0 == Icon::Gear).and_then(|i| read(i.1)).unwrap();
        let Part::Line(teeth, true) = &parts[0] else { panic!("{parts:?}") };
        assert_eq!(teeth.len(), 8 * 4);
        assert!(teeth.iter().all(|p| teeth.iter().any(|q| q.distance(pos2(-p.y, p.x)) < 0.02)), "{teeth:?}");
    }

    #[test]
    fn u1_the_letters_mean_what_they_mean_in_svg() {
        let near = |a: Pos2, b: Pos2| (a - b).length() < 0.01;
        // Numbers without a space between them, and lines after M.
        let Part::Line(line, false) = &read("M10 10l4.2-4.2.5.5").unwrap()[0] else { panic!() };
        assert!(line.len() == 3 && near(line[1], pos2(4.2, -4.2)) && near(line[2], pos2(4.7, -3.7)));
        assert_eq!(read("M10 10h2V15z").unwrap(), [Part::Line(vec![pos2(0.0, 0.0), pos2(2.0, 0.0), pos2(2.0, 5.0)], true)]);
        // Half a circle to the right goes over the top.
        let Part::Line(arc, false) = &read("M5 10a5 5 0 0 1 10 0").unwrap()[0] else { panic!() };
        assert!(near(arc[arc.len() - 1], pos2(5.0, 0.0)) && arc.iter().all(|p| (p.to_vec2().length() - 5.0).abs() < 0.01 && p.y < 0.01));
        let Part::Line(arc, false) = &read("M5 10A5 5 0 0 0 15 10").unwrap()[0] else { panic!() };
        assert!(arc.iter().all(|p| p.y > -0.01));
        // The large way round.
        let Part::Line(arc, false) = &read("M10 5a5 5 0 1 1-5 5").unwrap()[0] else { panic!() };
        assert!(near(arc[arc.len() - 1], pos2(-5.0, 0.0)) && arc.iter().any(|p| p.x > 4.9) && arc.iter().any(|p| p.y > 4.9));
        // S goes on in the direction of the curve before.
        let (a, b) = (read("M2 10c2-4 4-4 6 0s4 4 6 0").unwrap(), read("M2 10c2-4 4-4 6 0c2 4 4 4 6 0").unwrap());
        assert_eq!(a, b);
        assert_eq!(read("M1 1 X2"), None);
        assert_eq!(read("FO10 10 3").unwrap(), [Part::Circle(Pos2::ZERO, 3.0, true)]);
    }
}

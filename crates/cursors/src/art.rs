//! The illustrations. Every shape is a few simple parts on a field of 32 by 32
//! units. A style decides on colours and edges, so all shapes match.

use crate::{Shape, Style};
use tiny_skia::*;

/// Pictures of one turn, for shapes that move.
pub const FRAMES: usize = 12;

const FIELD: f32 = 32.0;
/// Room for edges and shadows around the field.
const ROOM: f32 = 7.0;

/// A picture of the pointer. Colours are not multiplied by alpha.
pub struct Drawing {
    pub width: u32,
    pub height: u32,
    /// The point that clicks.
    pub hot: (f32, f32),
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ink {
    /// The main colours.
    Body,
    Accent,
    /// Always red.
    Stop,
    Glass,
}

#[derive(Clone)]
struct Part {
    path: Path,
    /// A line of this width, or a filled area.
    line: Option<f32>,
    ink: Ink,
}

/// A shape: its parts from back to front, then fine lines on top.
#[derive(Clone, Default)]
struct Figure {
    parts: Vec<Part>,
    details: Vec<(Path, f32, Detail)>,
    hot: (f32, f32),
}

#[derive(Clone, Copy, PartialEq)]
enum Detail {
    /// In the colour of the outline.
    Dark,
    White,
}

struct Paints {
    top: Color,
    bottom: Color,
    accent: Color,
    outline: Color,
    /// Width of the outline.
    edge: f32,
    /// A second edge outside of it, like a sticker.
    halo: Option<(Color, f32)>,
    shadow: Shade,
    shine: bool,
}

struct Shade {
    down: (f32, f32),
    blur: f32,
    strength: f32,
}

const SOFT: Shade = Shade { down: (0.0, 1.3), blur: 1.5, strength: 0.38 };

fn rgb(v: u32) -> Color {
    Color::from_rgba8((v >> 16) as u8, (v >> 8) as u8, v as u8, 255)
}

fn paints(style: Style, shape: Shape) -> Paints {
    let plain = |top, bottom, accent, outline, edge| Paints {
        top: rgb(top),
        bottom: rgb(bottom),
        accent: rgb(accent),
        outline: rgb(outline),
        edge,
        halo: None,
        shadow: SOFT,
        shine: false,
    };
    match style {
        Style::Pop => Paints { halo: Some((Color::WHITE, 1.2)), shine: true, ..plain(0xFF7AB8, 0x7A4DFF, 0xFFC53D, 0x2A1650, 1.25) },
        Style::Comic => {
            Paints { shadow: Shade { down: (1.7, 1.9), blur: 0.0, strength: 0.85 }, ..plain(0xFFFDF4, 0xFFE9BF, 0xFF6B4A, 0x17151F, 1.7) }
        }
        Style::Classic if matches!(shape, Shape::Hand | Shape::Grab | Shape::Grabbing | Shape::ZoomIn | Shape::ZoomOut) => {
            plain(0xFFFFFF, 0xFFFFFF, 0x111114, 0x111114, 0.95)
        }
        Style::Classic => plain(0x111114, 0x000000, if shape == Shape::Copy { 0x2DB84D } else { 0x6B7280 }, 0xFFFFFF, 0.95),
        Style::Dark => plain(0x34343C, 0x0C0C10, 0x4F8DFF, 0xFFFFFF, 1.35),
        Style::Light | Style::Recorded => plain(0xFFFFFF, 0xEDEFF4, 0x3B82F6, 0x23252E, 1.1),
    }
}

/// Reads a path as SVG writes it, with the absolute commands M, L, C, Q and Z.
fn path(text: &str) -> Path {
    let mut b = PathBuilder::new();
    let mut words = text.split_whitespace().peekable();
    while let Some(command) = words.next() {
        let mut n = || words.next().and_then(|w| w.parse::<f32>().ok()).unwrap_or(0.0);
        match command {
            "M" => b.move_to(n(), n()),
            "L" => b.line_to(n(), n()),
            "Q" => b.quad_to(n(), n(), n(), n()),
            "C" => b.cubic_to(n(), n(), n(), n(), n(), n()),
            _ => b.close(),
        }
    }
    b.finish().unwrap_or_else(|| circle(FIELD / 2.0, FIELD / 2.0, 1.0))
}

fn circle(x: f32, y: f32, r: f32) -> Path {
    // Only fails for numbers that are not finite.
    PathBuilder::from_circle(x, y, r).unwrap_or_else(|| PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, 1.0, 1.0).expect("a plain square")))
}

fn arc(x: f32, y: f32, r: f32, from: f32, to: f32) -> Path {
    let mut b = PathBuilder::new();
    for i in 0..=40 {
        let a = (from + (to - from) * i as f32 / 40.0) * std::f32::consts::TAU;
        let (px, py) = (x + r * a.sin(), y - r * a.cos());
        if i == 0 { b.move_to(px, py) } else { b.line_to(px, py) }
    }
    b.finish().unwrap_or_else(|| circle(x, y, r))
}

impl Figure {
    fn at(x: f32, y: f32) -> Self {
        Self { hot: (x, y), ..Self::default() }
    }

    fn area(mut self, ink: Ink, p: Path) -> Self {
        self.parts.push(Part { path: p, line: None, ink });
        self
    }

    fn line(mut self, ink: Ink, width: f32, p: Path) -> Self {
        self.parts.push(Part { path: p, line: Some(width), ink });
        self
    }

    fn detail(mut self, color: Detail, width: f32, p: Path) -> Self {
        self.details.push((p, width, color));
        self
    }

    /// Turned around the middle of the field.
    fn turned(mut self, degrees: f32) -> Self {
        let t = Transform::from_rotate_at(degrees, FIELD / 2.0, FIELD / 2.0);
        let turn = |p: &Path| p.clone().transform(t).unwrap_or_else(|| p.clone());
        self.parts.iter_mut().for_each(|p| p.path = turn(&p.path));
        self.details.iter_mut().for_each(|d| d.0 = turn(&d.0));
        let mut hot = Point::from_xy(self.hot.0, self.hot.1);
        t.map_point(&mut hot);
        self.hot = (hot.x, hot.y);
        self
    }

    /// A small round sign beside an arrow.
    fn badge(self) -> Self {
        self.area(Ink::Accent, circle(23.6, 23.6, 5.6))
    }
}

fn arrow(style: Style) -> Figure {
    match style {
        // Without a tail, and a little curved.
        Style::Pop => Figure::at(4.6, 4.0).area(Ink::Body, path("M 5.6 5 L 11.6 24.2 Q 12.6 26.4 13.8 24.4 L 16.9 17.6 Q 17.3 16.8 18.1 16.5 L 24.8 13.8 Q 26.9 12.7 24.8 11.8 Z")),
        // Slim, with a long straight tail.
        Style::Classic => Figure::at(6.4, 3.6).area(Ink::Body, path("M 7.1 5 L 7.1 22.4 L 11.2 18.6 L 13.9 24.9 L 16.1 24 L 13.5 17.8 L 19 17.4 Z")),
        _ => Figure::at(5.6, 3.6).area(Ink::Body, path("M 6.4 4.8 L 6.4 23 L 10.9 19 L 14 26 L 17.2 24.6 L 14.2 17.8 L 20 17.4 Z")),
    }
}

/// Fingers from left to right as (x, top, bottom), then palm, thumb and cuff.
fn hand(style: Style, fingers: [(f32, f32, f32); 4], thumb: &str, hot: (f32, f32)) -> Figure {
    let mut f = Figure::at(hot.0, hot.1);
    if style != Style::Classic {
        f = f.line(Ink::Accent, 4.2, path("M 13 27.8 L 21.6 27.8"));
    }
    f = f.line(Ink::Body, 4.4, path(thumb));
    for (x, top, bottom) in fingers {
        f = f.line(Ink::Body, 4.2, path(&format!("M {x} {top} L {x} {bottom}")));
    }
    f = f.area(Ink::Body, path("M 10.4 16.5 L 24.6 16.5 L 24.6 20 Q 24.4 24 21.8 25.6 L 13.2 25.6 Q 10.6 22.4 10.4 20 Z"));
    for w in fingers.windows(2) {
        let top = w[0].1.max(w[1].1) + 0.6;
        f = f.detail(Detail::Dark, 0.8, path(&format!("M {0} {top} L {0} {1}", (w[0].0 + w[1].0) / 2.0, top.max(14.6) + 3.0)));
    }
    f
}

fn double_arrow() -> Figure {
    Figure::at(16.0, 16.0).area(Ink::Body, path("M 3.8 16 L 10.4 9.8 L 10.4 13.9 L 21.6 13.9 L 21.6 9.8 L 28.2 16 L 21.6 22.2 L 21.6 18.1 L 10.4 18.1 L 10.4 22.2 Z"))
}

fn beam() -> Figure {
    Figure::at(16.0, 16.0)
        .line(Ink::Body, 1.9, path("M 16 7.4 L 16 24.6"))
        .line(Ink::Body, 1.9, path("M 12 5.6 L 13.6 5.6 Q 15.6 5.6 16 7.4 Q 16.4 5.6 18.4 5.6 L 20 5.6"))
        .line(Ink::Body, 1.9, path("M 12 26.4 L 13.6 26.4 Q 15.6 26.4 16 24.6 Q 16.4 26.4 18.4 26.4 L 20 26.4"))
        .line(Ink::Body, 1.9, path("M 14.2 16.8 L 17.8 16.8"))
}

fn splitter() -> Figure {
    Figure::at(16.0, 16.0)
        .line(Ink::Accent, 2.0, path("M 16 6.4 L 16 25.6"))
        .area(Ink::Body, path("M 3.6 16 L 10.6 10 L 10.6 22 Z"))
        .area(Ink::Body, path("M 28.4 16 L 21.4 10 L 21.4 22 Z"))
}

fn glass() -> Figure {
    Figure::at(13.6, 13.6)
        .line(Ink::Accent, 4.6, path("M 21 21 L 26.6 26.6"))
        .area(Ink::Glass, circle(13.6, 13.6, 8.0))
        .line(Ink::Body, 2.8, circle(13.6, 13.6, 8.0))
}

fn figure(shape: Shape, style: Style, turn: f32) -> Figure {
    const PLUS: &str = "M 23.6 20.8 L 23.6 26.4 M 20.8 23.6 L 26.4 23.6";
    match shape {
        Shape::Arrow => arrow(style),
        Shape::Hand => hand(style, [(12.5, 5.8, 18.0), (16.7, 12.0, 18.0), (20.6, 12.8, 18.0), (23.9, 14.4, 19.0)], "M 7.6 16.6 Q 9 19.6 12 21.6", (12.5, 3.8)),
        Shape::Grab => hand(style, [(11.6, 8.4, 18.0), (15.6, 6.0, 18.0), (19.7, 6.8, 18.0), (23.6, 9.8, 19.0)], "M 6.6 15.4 Q 8.4 19.4 12 21.8", (16.0, 16.0)),
        Shape::Grabbing => hand(style, [(12.2, 13.4, 18.0), (16.0, 12.4, 18.0), (19.9, 12.8, 18.0), (23.4, 14.2, 19.0)], "M 9 18.6 Q 9.8 20.6 13 21.6", (16.0, 16.0)),
        Shape::Text => beam(),
        Shape::VerticalText => beam().turned(90.0),
        Shape::ResizeH => double_arrow(),
        Shape::ResizeV => double_arrow().turned(90.0),
        Shape::ResizeFall => double_arrow().turned(45.0),
        Shape::ResizeRise => double_arrow().turned(-45.0),
        Shape::Column => splitter(),
        Shape::Row => splitter().turned(90.0),
        Shape::Move => {
            let mut f = Figure::at(16.0, 16.0);
            f = f.line(Ink::Body, 2.6, path("M 16 7 L 16 25 M 7 16 L 25 16"));
            for a in [0.0, 90.0, 180.0, 270.0] {
                f.parts.extend(Figure::at(0.0, 0.0).area(Ink::Body, path("M 16 3.4 L 19.4 7.6 L 12.6 7.6 Z")).turned(a).parts);
            }
            f
        }
        Shape::Cross => Figure::at(16.0, 16.0)
            .line(Ink::Body, 2.0, path("M 16 5 L 16 12 M 16 20 L 16 27 M 5 16 L 12 16 M 20 16 L 27 16"))
            .area(Ink::Accent, circle(16.0, 16.0, 1.5)),
        Shape::Forbidden => Figure::at(16.0, 16.0)
            .area(Ink::Stop, circle(16.0, 16.0, 11.0))
            .detail(Detail::White, 3.6, path("M 10.6 16 L 21.4 16")),
        Shape::Wait => Figure::at(16.0, 16.0)
            .area(Ink::Body, circle(16.0, 16.0, 10.6))
            .detail(Detail::White, 2.8, arc(16.0, 16.0, 6.2, turn, turn + 0.7)),
        Shape::Progress => arrow(style).badge().detail(Detail::White, 1.6, arc(23.6, 23.6, 2.9, turn, turn + 0.7)),
        Shape::Help => arrow(style)
            .badge()
            .detail(Detail::White, 1.5, path("M 21.7 22.2 C 21.7 19.6 25.6 19.6 25.6 22 C 25.6 23.4 23.6 23.4 23.6 24.9"))
            .detail(Detail::White, 1.7, path("M 23.6 27 L 23.6 27.05")),
        Shape::Menu => arrow(style).badge().detail(Detail::White, 1.3, path("M 21.2 21.6 L 26 21.6 M 21.2 23.6 L 26 23.6 M 21.2 25.6 L 26 25.6")),
        Shape::Copy => arrow(style).badge().detail(Detail::White, 1.8, path(PLUS)),
        Shape::Link => arrow(style).badge().detail(Detail::White, 1.6, path("M 21 26 Q 21.2 22.4 25.6 22.2 M 23.8 20.2 L 25.9 22.2 L 23.8 24.3")),
        Shape::ZoomIn => glass().detail(Detail::Dark, 2.0, path("M 13.6 10 L 13.6 17.2 M 10 13.6 L 17.2 13.6")),
        Shape::ZoomOut => glass().detail(Detail::Dark, 2.0, path("M 10 13.6 L 17.2 13.6")),
    }
}

fn fill(color: Color) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    p.set_color(color);
    p
}

/// How round the corners of areas are.
const ROUND: f32 = 1.4;

impl Part {
    /// Draws the part, grown by `more` on every side.
    fn draw(&self, to: &mut Pixmap, paint: &Paint, more: f32, t: Transform) {
        let width = self.line.unwrap_or(ROUND) + 2.0 * more;
        let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        to.stroke_path(&self.path, paint, &stroke, t, None);
        if self.line.is_none() {
            to.fill_path(&self.path, paint, FillRule::Winding, t, None);
        }
    }
}

/// Draws a shape with `scale` pixels for each unit. A usual pointer is about
/// 24 units high. `frame` matters only for shapes that move. None for sizes
/// that are not possible.
pub fn draw(shape: Shape, style: Style, scale: f32, frame: usize) -> Option<Drawing> {
    if !(0.1..=64.0).contains(&scale) {
        return None;
    }
    let (f, p) = (figure(shape, style, (frame % FRAMES) as f32 / FRAMES as f32), paints(style, shape));
    let size = ((FIELD + 2.0 * ROOM) * scale).ceil() as u32;
    let t = Transform::from_translate(ROOM, ROOM).post_scale(scale, scale);
    let mut art = Pixmap::new(size, size)?;

    if let Some((color, width)) = p.halo {
        f.parts.iter().for_each(|part| part.draw(&mut art, &fill(color), p.edge + width, t));
    }
    // All outlines first: where parts touch, they become one.
    f.parts.iter().for_each(|part| part.draw(&mut art, &fill(p.outline), p.edge, t));
    let body = Paint {
        shader: LinearGradient::new(
            Point::from_xy(8.0, 4.0),
            Point::from_xy(22.0, 27.0),
            vec![GradientStop::new(0.0, p.top), GradientStop::new(1.0, p.bottom)],
            SpreadMode::Pad,
            Transform::identity(),
        )?,
        anti_alias: true,
        ..Paint::default()
    };
    let glass = Color::from_rgba(0.80, 0.93, 1.0, 1.0)?;
    let mut last = None;
    for part in &f.parts {
        // Another colour gets a line of its own where it covers the last one.
        if last.is_some_and(|l| l != part.ink) && part.ink != Ink::Glass {
            part.draw(&mut art, &fill(p.outline), p.edge * 0.7, t);
        }
        last = Some(part.ink);
        let paint = match part.ink {
            Ink::Body => body.clone(),
            Ink::Accent => fill(p.accent),
            Ink::Stop => fill(rgb(0xF0384A)),
            Ink::Glass => fill(glass),
        };
        part.draw(&mut art, &paint, 0.0, t);
    }
    if p.shine {
        // A soft light on the upper left side, inside the body only.
        let mut mask = Pixmap::new(size, size)?;
        let bodies = || f.parts.iter().filter(|p| p.ink == Ink::Body);
        bodies().for_each(|part| part.draw(&mut mask, &fill(Color::WHITE), -0.1, t));
        let cut = Paint { blend_mode: BlendMode::DestinationOut, ..fill(Color::BLACK) };
        bodies().for_each(|part| part.draw(&mut mask, &cut, -0.1, t.pre_translate(0.9, 1.0)));
        let light = PixmapPaint { opacity: 0.55, ..PixmapPaint::default() };
        art.draw_pixmap(0, 0, mask.as_ref(), &light, Transform::identity(), None);
    }
    for (path, width, color) in &f.details {
        let color = match color {
            // On the light glass or between white fingers.
            Detail::Dark if matches!(shape, Shape::ZoomIn | Shape::ZoomOut) => rgb(0x2A2540),
            Detail::Dark => p.outline,
            // A white sign on a white or cream pointer would be lost.
            Detail::White if f.parts.iter().any(|p| p.ink != Ink::Body) => Color::WHITE,
            Detail::White if matches!(style, Style::Pop | Style::Dark | Style::Classic) => Color::WHITE,
            Detail::White => p.accent,
        };
        let stroke = Stroke { width: *width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        art.stroke_path(path, &fill(color), &stroke, t, None);
    }

    let mut whole = shadow(&art, &p.shadow, scale)?;
    whole.draw_pixmap(0, 0, art.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    let rgba = whole.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    let hot = ((f.hot.0 + ROOM) * scale, (f.hot.1 + ROOM) * scale);
    Some(Drawing { width: size, height: size, hot, rgba: rgba.collect() })
}

fn shadow(art: &Pixmap, s: &Shade, scale: f32) -> Option<Pixmap> {
    let (w, h) = (art.width() as usize, art.height() as usize);
    let moved = |v: f32| (v * scale).round() as usize;
    let (dx, dy) = (moved(s.down.0), moved(s.down.1));
    let mut alpha: Vec<f32> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            if x < dx || y < dy { 0.0 } else { f32::from(art.pixels()[(y - dy) * w + x - dx].alpha()) }
        })
        .collect();
    let reach = moved(s.blur * 0.6);
    for _ in 0..if reach > 0 { 3 } else { 0 } {
        alpha = blur(&alpha, w, h, 1, w, reach);
        alpha = blur(&alpha, h, w, w, 1, reach);
    }
    let mut out = Pixmap::new(art.width(), art.height())?;
    for (p, a) in out.pixels_mut().iter_mut().zip(alpha) {
        *p = PremultipliedColorU8::from_rgba(0, 0, 0, (a * s.strength).round().clamp(0.0, 255.0) as u8)?;
    }
    Some(out)
}

/// The mean along one direction. `step` leads to the next value of a line, and
/// `line` to the next line.
fn blur(v: &[f32], length: usize, lines: usize, step: usize, line: usize, reach: usize) -> Vec<f32> {
    let mut out = vec![0.0; v.len()];
    let count = (2 * reach + 1) as f32;
    for l in 0..lines {
        let get = |i: usize| if i < length { v[l * line + i * step] } else { 0.0 };
        let mut sum: f32 = (0..reach).map(get).sum();
        for i in 0..length {
            sum += get(i + reach);
            out[l * line + i * step] = sum / count;
            if i >= reach {
                sum -= get(i - reach);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c3_every_shape_can_be_drawn_in_every_style() {
        for style in Style::ALL {
            for shape in Shape::ALL {
                for scale in [0.7, 1.0, 5.3] {
                    let d = draw(shape, style, scale, 3).unwrap();
                    let (w, h) = (d.width as usize, d.height as usize);
                    assert_eq!(d.rgba.len(), w * h * 4);
                    let alpha = |x: usize, y: usize| d.rgba[(y * w + x) * 4 + 3];
                    let solid = (0..w * h).filter(|i| alpha(i % w, i / w) == 255).count();
                    assert!(solid as f32 > 30.0 * scale * scale, "{shape:?} {style:?} is nearly empty: {solid}");
                    // Nothing is cut off at the edge.
                    let edge = (0..w).flat_map(|i| [alpha(i, 0), alpha(i, h - 1), alpha(0, i), alpha(w - 1, i)]).max();
                    assert!(edge < Some(12), "{shape:?} {style:?} {scale}: {edge:?}");
                    // The point that clicks lies on the drawing, or in its middle.
                    assert!(d.hot.0 > 0.0 && d.hot.1 > 0.0 && d.hot.0 < w as f32 && d.hot.1 < h as f32);
                }
            }
        }
        assert!(draw(Shape::Arrow, Style::Pop, 1000.0, 0).is_none() && draw(Shape::Arrow, Style::Pop, f32::NAN, 0).is_none());
    }

    #[test]
    fn c3_arrows_and_hands_point_with_their_tip() {
        for style in Style::ALL {
            for shape in [Shape::Arrow, Shape::Hand, Shape::Copy] {
                let d = draw(shape, style, 8.0, 0).unwrap();
                let solid = |x: f32, y: f32| d.rgba[(y as usize * d.width as usize + x as usize) * 4 + 3] > 200;
                let (x, y) = d.hot;
                assert!(solid(x + 6.0, y + 12.0), "{shape:?} {style:?}: nothing below the tip");
                assert!(!solid(x, y - 30.0) && !solid(x - 40.0, y - 10.0), "{shape:?} {style:?}: the tip is too low");
            }
        }
    }
}

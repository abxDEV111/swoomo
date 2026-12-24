//! E19. Arrows, lines, boxes, circles, numbers and free drawings.

use crate::{Extent, Painter, WHITE, DARK, is_dark, paint};
use swoomo_project::{Note, NoteKind};
use tiny_skia::{FillRule, LineCap, LineJoin, Path, PathBuilder, Pixmap, Point, Rect, Stroke, Transform};

/// A pen with a round tip.
fn pen(width: f32) -> Stroke {
    Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }
}

/// A line from one corner of `w` and `h` to the other: its start, the point it
/// bends to, and its end.
fn way(n: &Note, w: f32, h: f32) -> [Point; 3] {
    let (a, b) = (Point::from_xy(-w / 2.0, -h / 2.0), Point::from_xy(w / 2.0, h / 2.0));
    // The curve only goes half of the way to this point.
    [a, Point::from_xy(h * n.bend * 2.0, -w * n.bend * 2.0), b]
}

/// The two ends of an arrow's tip.
fn tip(n: &Note, [a, c, b]: [Point; 3]) -> [Point; 2] {
    let from = if c == b { a } else { c };
    let (dx, dy) = (from.x - b.x, from.y - b.y);
    let long = dx.hypot(dy).max(0.001);
    let whole = (a.x - b.x).hypot(a.y - b.y);
    let size = (n.line * 4.2).min(whole * 0.6) / long;
    let (sin, cos) = 36f32.to_radians().sin_cos();
    [sin, -sin].map(|sin| Point::from_xy(b.x + (dx * cos - dy * sin) * size, b.y + (dx * sin + dy * cos) * size))
}

pub fn line_extent(n: &Note, w: f32, h: f32) -> Extent {
    let way = way(n, w, h);
    let [a, c, b] = way;
    // Where the curve is furthest out.
    let mut all = vec![a, b];
    let most = |a: f32, c: f32, b: f32| { let k = a - 2.0 * c + b; if k.abs() < 1e-6 { 0.0 } else { ((a - c) / k).clamp(0.0, 1.0) } };
    for t in [most(a.x, c.x, b.x), most(a.y, c.y, b.y)] {
        let at = |a: f32, c: f32, b: f32| a * (1.0 - t) * (1.0 - t) + 2.0 * c * t * (1.0 - t) + b * t * t;
        all.push(Point::from_xy(at(a.x, c.x, b.x), at(a.y, c.y, b.y)));
    }
    if n.kind == NoteKind::Arrow {
        all.extend(tip(n, way));
    }
    let first = Extent { left: a.x, top: a.y, right: a.x, bottom: a.y };
    all.iter().fold(first, |e, p| Extent { left: e.left.min(p.x), top: e.top.min(p.y), right: e.right.max(p.x), bottom: e.bottom.max(p.y) }).grow(n.line / 2.0)
}

pub fn line(to: &mut Pixmap, n: &Note, w: f32, h: f32, at: Transform) {
    let way = way(n, w, h);
    let mut b = PathBuilder::new();
    b.move_to(way[0].x, way[0].y);
    b.quad_to(way[1].x, way[1].y, way[2].x, way[2].y);
    if n.kind == NoteKind::Arrow {
        let [l, r] = tip(n, way);
        b.move_to(l.x, l.y);
        b.line_to(way[2].x, way[2].y);
        b.line_to(r.x, r.y);
    }
    if let Some(p) = b.finish() {
        to.stroke_path(&p, &paint(n.color, 1.0), &pen(n.line), at, None);
    }
}

/// A box with round corners, with its middle at zero.
pub fn round_box(w: f32, h: f32, corner: f32) -> Option<Path> {
    let (x, y) = (w / 2.0, h / 2.0);
    let r = corner.min(x).min(y);
    if r <= 0.01 {
        return Rect::from_ltrb(-x, -y, x, y).map(PathBuilder::from_rect);
    }
    // This much of a corner makes four curves look like a circle.
    let k = r * (1.0 - 0.552_285);
    let mut b = PathBuilder::new();
    b.move_to(r - x, -y);
    b.line_to(x - r, -y);
    b.cubic_to(x - k, -y, x, k - y, x, r - y);
    b.line_to(x, y - r);
    b.cubic_to(x, y - k, x - k, y, x - r, y);
    b.line_to(r - x, y);
    b.cubic_to(k - x, y, -x, y - k, -x, y - r);
    b.line_to(-x, r - y);
    b.cubic_to(-x, k - y, k - x, -y, r - x, -y);
    b.close();
    b.finish()
}

pub fn closed(to: &mut Pixmap, n: &Note, w: f32, h: f32, at: Transform) {
    let path = if n.kind == NoteKind::Circle { Rect::from_ltrb(-w / 2.0, -h / 2.0, w / 2.0, h / 2.0).and_then(PathBuilder::from_oval) } else { round_box(w, h, n.corners) };
    let Some(path) = path else { return };
    if n.fill > 0.0 {
        to.fill_path(&path, &paint(n.color, n.fill), FillRule::Winding, at, None);
    }
    to.stroke_path(&path, &paint(n.color, 1.0), &pen(n.line), at, None);
}

pub fn free(to: &mut Pixmap, n: &Note, w: f32, h: f32, at: Transform) {
    let mut b = PathBuilder::new();
    for s in &n.strokes {
        let p: Vec<(f32, f32)> = s.iter().map(|p| ((p.0 - 0.5) * w, (p.1 - 0.5) * h)).collect();
        let [first, .., last] = p[..] else {
            // Only a dot. A line without any length would not show.
            if let Some(p) = p.first() {
                b.move_to(p.0, p.1);
                b.line_to(p.0 + 0.01, p.1);
            }
            continue;
        };
        b.move_to(first.0, first.1);
        // From middle to middle, with the points between them as corners, so
        // that no corner is left.
        for two in p[1..].windows(2) {
            b.quad_to(two[0].0, two[0].1, (two[0].0 + two[1].0) / 2.0, (two[0].1 + two[1].1) / 2.0);
        }
        b.line_to(last.0, last.1);
    }
    if let Some(p) = b.finish() {
        to.stroke_path(&p, &paint(n.color, 1.0), &pen(n.line), at, None);
    }
}

/// How wide the circle of a number is.
pub fn number_size(n: &Note) -> f32 {
    n.size * 1.7
}

impl Painter {
    pub(crate) fn number(&mut self, to: &mut Pixmap, n: &Note, at: Transform) {
        let r = number_size(n) / 2.0;
        let ink = if is_dark(n.color) { WHITE } else { DARK };
        // A ring in the other colour, so that it shows on every ground.
        if let Some(c) = PathBuilder::from_circle(0.0, 0.0, r) {
            to.fill_path(&c, &paint(ink, 1.0), FillRule::Winding, at, None);
        }
        if let Some(c) = PathBuilder::from_circle(0.0, 0.0, r * 0.92) {
            to.fill_path(&c, &paint(n.color, 1.0), FillRule::Winding, at, None);
        }
        let words = n.number.to_string();
        // Three digits still fit.
        let size = n.size * [1.0, 1.0, 0.85, 0.66][words.len().min(3)];
        let text = Note { words, size, style: swoomo_project::TextStyle::Plain, kind: NoteKind::Text, width: 0.0, color: ink, ..n.clone() };
        self.letters_in_the_middle(to, &text, at);
    }
}

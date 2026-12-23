//! U6. The logo: four wings of a wasp without its body. The right half is the
//! left one mirrored. Its lines are described in `docs/design/README.md`.

use crate::theme::colors;
use eframe::egui::{self, Color32, ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2};
use tiny_skia::{Color, FillRule, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

/// The field is this wide and high.
const FIELD: f32 = 128.0;
const TILE: [u8; 3] = [0x17, 0x18, 0x1c];
const CORNERS: f32 = 30.0;

/// What the wings are drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ground {
    /// Straight on something dark or light.
    Dark,
    Light,
    /// With their own dark tile behind them, for the app's icon.
    Tile,
}

impl Ground {
    /// The upper and the lower wings.
    fn colors(self) -> [[u8; 3]; 2] {
        match self {
            Self::Dark | Self::Tile => [[0xf7, 0xf3, 0xee], [0xaa, 0xa7, 0xa3]],
            Self::Light => [[0x24, 0x27, 0x2f], [0x7c, 0x82, 0x90]],
        }
    }
}

/// How thick the lines are and how wide the empty line in the middle is, for a
/// logo of this many pixels. Small ones need more of both.
fn weight(pixels: f32) -> (f32, f32) {
    match pixels {
        p if p < 20.0 => (13.0, 10.0),
        p if p < 30.0 => (11.0, 7.0),
        _ => (9.0, 7.0),
    }
}

/// One step of an outline: a move, a line or a curve.
enum Step {
    Move([f32; 2]),
    Line([f32; 2]),
    Curve([f32; 6]),
}

/// The upper and the lower wing at the left. They stand in the middle.
fn wings((s, gap): (f32, f32)) -> [Vec<Step>; 2] {
    use Step::{Curve, Line, Move};
    let (x, o) = (64.0 - gap / 2.0 - s / 2.0, s + 6.0);
    let down = 64.0 - (13.5 + 92.0 + o) / 2.0;
    let mut upper = vec![
        Move([x, 58.0]),
        Line([x - 26.0, 58.0]),
        Curve([x - 37.0, 58.0, x - 43.0, 51.5, x - 43.0, 41.0]),
        Line([x - 43.0, 29.0]),
        Curve([x - 43.0, 19.0, x - 37.5, 13.5, x - 28.0, 13.5]),
        Curve([x - 12.0, 13.5, x, 29.5, x, 50.0]),
    ];
    let mut lower = vec![
        Move([x, 58.0 + o]),
        Line([x - 20.0, 58.0 + o]),
        Curve([x - 29.0, 58.0 + o, x - 33.5, 62.5 + o, x - 33.5, 70.5 + o]),
        Line([x - 33.5, 80.0 + o]),
        Curve([x - 33.5, 87.5 + o, x - 29.0, 92.0 + o, x - 21.5, 92.0 + o]),
        Curve([x - 9.0, 92.0 + o, x, 80.0 + o, x, 66.0 + o]),
    ];
    for step in upper.iter_mut().chain(&mut lower) {
        let all = match step {
            Move(p) | Line(p) => &mut p[..],
            Curve(p) => &mut p[..],
        };
        all.iter_mut().skip(1).step_by(2).for_each(|y| *y += down);
    }
    [upper, lower]
}

fn path(steps: &[Step]) -> Option<Path> {
    let mut b = PathBuilder::new();
    for s in steps {
        match *s {
            Step::Move([x, y]) => b.move_to(x, y),
            Step::Line([x, y]) => b.line_to(x, y),
            Step::Curve([a, b1, c, d, x, y]) => b.cubic_to(a, b1, c, d, x, y),
        }
    }
    b.close();
    b.finish()
}

/// How large the wings are in their field. Without a tile, they fill it.
fn size(ground: Ground, (s, gap): (f32, f32)) -> f32 {
    if ground == Ground::Tile { 0.74 } else { FIELD / 2.0 / (gap / 2.0 + s + 43.5) }
}

fn paint([r, g, b]: [u8; 3]) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    p.set_color(Color::from_rgba8(r, g, b, 255));
    p
}

/// The box with round corners behind the app's icon.
fn tile() -> Option<Path> {
    // This much of the corner makes a curve round.
    let (f, r, k) = (FIELD, CORNERS, CORNERS * 0.447_7);
    let mut b = PathBuilder::new();
    b.move_to(r, 0.0);
    b.line_to(f - r, 0.0);
    b.cubic_to(f - k, 0.0, f, k, f, r);
    b.line_to(f, f - r);
    b.cubic_to(f, f - k, f - k, f, f - r, f);
    b.line_to(r, f);
    b.cubic_to(k, f, 0.0, f - k, 0.0, f - r);
    b.line_to(0.0, r);
    b.cubic_to(0.0, k, k, 0.0, r, 0.0);
    b.close();
    b.finish()
}

/// Red, green, blue and alpha of each pixel. The colours are not multiplied
/// with the alpha.
pub fn draw(pixels: u32, ground: Ground) -> Vec<u8> {
    let Some(mut map) = Pixmap::new(pixels, pixels) else { return vec![] };
    let k = pixels as f32 / FIELD;
    let whole = Transform::from_scale(k, k);
    if let Some(p) = tile().filter(|_| ground == Ground::Tile) {
        map.fill_path(&p, &paint(TILE), FillRule::Winding, whole, None);
    }
    // The tile shows them smaller, so they need the lines of a smaller logo.
    let line = weight(pixels as f32 * if ground == Ground::Tile { 0.74 } else { 1.0 });
    let by = size(ground, line);
    let place = whole.pre_translate(FIELD / 2.0, FIELD / 2.0).pre_scale(by, by).pre_translate(-FIELD / 2.0, -FIELD / 2.0);
    let stroke = Stroke { width: line.0, line_join: LineJoin::Round, ..Stroke::default() };
    for (steps, color) in wings(line).iter().zip(ground.colors()) {
        let Some(p) = path(steps) else { continue };
        map.stroke_path(&p, &paint(color), &stroke, place, None);
    }
    // The right half is the left one, down to the last pixel. A small logo
    // would look crooked if its edges were smoothed in different ways.
    let row = pixels as usize;
    let all = map.pixels_mut();
    for i in (0..all.len()).filter(|i| i % row * 2 >= row) {
        all[i] = all[i - i % row + row - 1 - i % row];
    }
    all.iter().flat_map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect()
}

/// For the desktop's own list of windows.
pub fn window_icon() -> egui::IconData {
    const N: u32 = 128;
    egui::IconData { rgba: draw(N, Ground::Tile), width: N, height: N }
}

/// The logo in the window, `side` wide.
pub fn show(ui: &mut Ui, side: f32, ground: Option<Ground>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    paint_at(ui, rect, ground);
}

/// The same at a place. Without a ground, it is the one of the theme.
pub fn paint_at(ui: &Ui, rect: Rect, ground: Option<Ground>) {
    let ground = ground.unwrap_or(if colors().ink == Color32::WHITE { Ground::Dark } else { Ground::Light });
    let pixels = (rect.width() * ui.ctx().pixels_per_point()).round().clamp(8.0, 512.0) as u32;
    let id = egui::Id::unique("logo").with((pixels, ground));
    let kept: Option<TextureHandle> = ui.data(|d| d.get_temp(id));
    let texture = kept.unwrap_or_else(|| {
        let image = ColorImage::from_rgba_unmultiplied([pixels as usize; 2], &draw(pixels, ground));
        let t = ui.ctx().load_texture("logo", image, TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    egui::Image::new((texture.id(), rect.size())).paint_at(ui, rect);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write;

    /// The app's icon as a file for the packages.
    fn svg() -> String {
        let place = |v: &[f32]| v.iter().map(|v| ((v * 100.0).round() / 100.0).to_string()).collect::<Vec<_>>().join(" ");
        let color = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
        let line = weight(FIELD);
        let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"128\" height=\"128\" viewBox=\"0 0 128 128\">\n<rect width=\"128\" height=\"128\" rx=\"{CORNERS}\" fill=\"{}\"/>\n", color(TILE));
        let _ = writeln!(out, "<g transform=\"translate(64 64) scale({}) translate(-64 -64)\" fill=\"none\" stroke-width=\"{}\" stroke-linejoin=\"round\">", size(Ground::Tile, line), line.0);
        for (steps, c) in wings(line).iter().zip(Ground::Tile.colors()) {
            let d: String = steps.iter().map(|s| match s {
                Step::Move(p) => format!("M{}", place(p)),
                Step::Line(p) => format!("L{}", place(p)),
                Step::Curve(p) => format!("C{}", place(p)),
            }).collect();
            for side in ["", " transform=\"matrix(-1 0 0 1 128 0)\""] {
                let _ = writeln!(out, "<path d=\"{d}Z\" stroke=\"{}\"{side}/>", color(c));
            }
        }
        out + "</g>\n</svg>\n"
    }

    /// `UPDATE_LOGO=1 cargo test -p swoomo-desktop logo` writes the file again.
    #[test]
    fn u6_the_packages_have_the_same_logo() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/swoomo.svg");
        if std::env::var_os("UPDATE_LOGO").is_some() {
            std::fs::write(&file, svg()).unwrap();
        }
        assert_eq!(std::fs::read_to_string(file).unwrap(), svg());
    }

    #[test]
    fn u6_both_halves_are_the_same_and_the_middle_is_empty() {
        for (n, ground) in [(16, Ground::Dark), (22, Ground::Light), (44, Ground::Dark), (128, Ground::Tile), (256, Ground::Tile)] {
            let all = draw(n, ground);
            let at = |x: u32, y: u32| &all[((y * n + x) * 4) as usize..][..4];
            assert!((0..n * n).all(|i| at(i % n, i / n) == at(n - 1 - i % n, i / n)), "{n} {ground:?}");
            // Between the wings one sees the ground, and never another colour.
            let middle = at(n / 2, n / 3);
            assert!(if ground == Ground::Tile { middle == [TILE[0], TILE[1], TILE[2], 255] } else { middle[3] < 90 }, "{n}: {middle:?}");
        }
        // Nothing is cut off at the edge.
        for (ground, pixels) in [(Ground::Dark, 16.0), (Ground::Dark, 24.0), (Ground::Dark, 64.0), (Ground::Tile, 64.0)] {
            let line = weight(pixels);
            let free = line.0 / 2.0 - FIELD / 2.0 + FIELD / 2.0 / size(ground, line);
            for b in wings(line).iter().filter_map(|w| path(w)).map(|p| p.bounds()) {
                assert!(b.left() >= line.0 / 2.0 - free + line.0 / 2.0 - 0.01 && b.top() >= line.0 / 2.0 && b.bottom() <= FIELD - line.0 / 2.0, "{ground:?} {pixels}: {b:?}");
            }
        }
    }
}

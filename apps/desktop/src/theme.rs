//! "Dark studio": near-black panels, one accent colour, compact controls.
//! Icons are drawn, so they are sharp at any size and need no font.

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

pub const BG: Color32 = Color32::from_rgb(13, 14, 16);
pub const PANEL: Color32 = Color32::from_rgb(20, 21, 24);
pub const RAISED: Color32 = Color32::from_rgb(32, 34, 39);
pub const HOVER: Color32 = Color32::from_rgb(42, 45, 51);
pub const LINE: Color32 = Color32::from_rgb(48, 50, 57);
pub const TEXT: Color32 = Color32::from_rgb(226, 228, 233);
pub const DIM: Color32 = Color32::from_rgb(152, 156, 166);
pub const ACCENT: Color32 = Color32::from_rgb(255, 122, 69);
pub const RED: Color32 = Color32::from_rgb(255, 82, 82);
pub const GREEN: Color32 = Color32::from_rgb(88, 200, 130);
pub const YELLOW: Color32 = Color32::from_rgb(240, 190, 80);

pub fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = BG;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.corner_radius = CornerRadius::same(7);
            w.bg_fill = RAISED;
            w.weak_bg_fill = RAISED;
        }
        v.widgets.hovered.weak_bg_fill = HOVER;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, LINE);
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Screen,
    Window,
    Area,
    Microphone,
    Speaker,
    Gear,
    Close,
    Pause,
    Play,
    Stop,
    Check,
    Down,
}

/// Draws into a square around `c`, `s` pixels wide.
pub fn icon(p: &Painter, i: Icon, c: Pos2, s: f32, color: Color32) {
    let k = s / 20.0;
    let at = |x: f32, y: f32| c + vec2(x, y) * k;
    let line = Stroke::new(1.6 * k, color);
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(at(x0, y0), at(x1, y1));
    let round = |r: f32| CornerRadius::same((r * k) as u8);
    match i {
        Icon::Screen => {
            p.rect_stroke(rect(-8.5, -7.0, 8.5, 4.5), round(2.0), line, StrokeKind::Middle);
            p.line_segment([at(0.0, 4.5), at(0.0, 7.5)], line);
            p.line_segment([at(-4.0, 7.8), at(4.0, 7.8)], line);
        }
        Icon::Window => {
            p.rect_stroke(rect(-8.0, -7.0, 8.0, 7.0), round(2.5), line, StrokeKind::Middle);
            p.line_segment([at(-8.0, -3.0), at(8.0, -3.0)], line);
            p.circle_filled(at(-5.4, -5.0), 0.9 * k, color);
            p.circle_filled(at(-2.8, -5.0), 0.9 * k, color);
        }
        Icon::Area => {
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0f32)] {
                p.line_segment([at(x * 8.0, y * 6.8), at(x * 3.5, y * 6.8)], line);
                p.line_segment([at(x * 8.0, y * 6.8), at(x * 8.0, y * 2.5)], line);
            }
            p.circle_filled(c, 1.2 * k, color);
        }
        Icon::Microphone => {
            p.rect_stroke(rect(-2.8, -8.0, 2.8, 2.0), round(2.8), line, StrokeKind::Middle);
            let arc = (0..=12).map(|n| {
                let a = std::f32::consts::PI * n as f32 / 12.0;
                at(a.cos() * 5.8, -0.5 + a.sin() * 5.8)
            });
            p.add(egui::Shape::line(arc.collect(), line));
            p.line_segment([at(0.0, 5.3), at(0.0, 8.2)], line);
        }
        Icon::Speaker => {
            let body = [(-8.0, -2.5), (-5.0, -2.5), (-1.0, -6.5), (-1.0, 6.5), (-5.0, 2.5), (-8.0, 2.5)];
            p.add(egui::Shape::closed_line(body.iter().map(|b| at(b.0, b.1)).collect(), line));
            for r in [3.6, 7.0] {
                let arc = (-6..=6).map(|n| {
                    let a = n as f32 / 6.0 * 0.85;
                    at(1.0 + a.cos() * r, a.sin() * r)
                });
                p.add(egui::Shape::line(arc.collect(), line));
            }
        }
        Icon::Gear => {
            p.circle_stroke(c, 2.6 * k, line);
            p.circle_stroke(c, 5.6 * k, line);
            for n in 0..8 {
                let v = Vec2::angled(std::f32::consts::TAU * n as f32 / 8.0);
                p.line_segment([c + v * 5.8 * k, c + v * 8.2 * k], Stroke::new(2.6 * k, color));
            }
        }
        Icon::Close => {
            p.line_segment([at(-5.0, -5.0), at(5.0, 5.0)], line);
            p.line_segment([at(5.0, -5.0), at(-5.0, 5.0)], line);
        }
        Icon::Pause => {
            p.rect_filled(rect(-5.0, -6.0, -1.6, 6.0), round(1.0), color);
            p.rect_filled(rect(1.6, -6.0, 5.0, 6.0), round(1.0), color);
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(vec![at(-4.0, -6.5), at(6.5, 0.0), at(-4.0, 6.5)], color, Stroke::NONE));
        }
        Icon::Stop => {
            p.rect_filled(rect(-5.5, -5.5, 5.5, 5.5), round(1.8), color);
        }
        Icon::Check => {
            p.line_segment([at(-6.0, 0.5), at(-1.8, 5.0)], Stroke::new(2.0 * k, color));
            p.line_segment([at(-1.8, 5.0), at(6.5, -5.0)], Stroke::new(2.0 * k, color));
        }
        Icon::Down => {
            p.line_segment([at(-4.5, -2.0), at(0.0, 2.5)], line);
            p.line_segment([at(0.0, 2.5), at(4.5, -2.0)], line);
        }
    }
}

/// Lets screen readers and the keyboard find a drawn control.
fn named(r: &Response, text: &str, on: Option<bool>) {
    r.widget_info(|| match on {
        Some(v) => egui::WidgetInfo::selected(egui::Role::Button, true, v, text),
        None => egui::WidgetInfo::labeled(egui::Role::Button, true, text),
    });
}

fn focus_ring(ui: &Ui, r: &Response, radius: u8) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect, radius, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
    }
}

/// An icon above its name.
pub fn tile(ui: &mut Ui, i: Icon, text: &str, on: bool, width: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 48.0), Sense::click());
    let fill = if on { RAISED } else if r.hovered() { HOVER.gamma_multiply(0.6) } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, 9.0, fill);
    let color = if on { TEXT } else { DIM };
    icon(ui.painter(), i, rect.center_top() + vec2(0.0, 18.0), 19.0, if on { ACCENT } else { DIM });
    ui.painter().text(rect.center_bottom() - vec2(0.0, 9.0), Align2::CENTER_CENTER, text, FontId::proportional(11.5), color);
    named(&r, text, Some(on));
    focus_ring(ui, &r, 9);
    r
}

/// A crossed-out icon when off, with a level bar when there is one.
pub fn sound_tile(ui: &mut Ui, i: Icon, text: &str, on: bool, level: Option<f32>) -> Response {
    let r = tile(ui, i, text, on, 62.0);
    let c = r.rect.center_top() + vec2(0.0, 18.0);
    if !on {
        ui.painter().line_segment([c + vec2(-9.0, 9.0), c + vec2(9.0, -9.0)], Stroke::new(1.8, RED));
    } else if let Some(l) = level {
        let bar = Rect::from_center_size(r.rect.center_bottom() - vec2(0.0, 0.5), vec2(46.0, 3.0));
        meter(ui.painter(), bar, l);
    }
    r
}

/// Quiet speech fills about half: the scale is in decibels, from -54 to 0.
pub fn meter(p: &Painter, bar: Rect, level: f32) {
    let part = ((20.0 * level.max(1e-6).log10() + 54.0) / 54.0).clamp(0.0, 1.0);
    p.rect_filled(bar, 2.0, LINE);
    let color = if level > 0.98 { RED } else if part > 0.88 { YELLOW } else { GREEN };
    p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * part, bar.height())), 2.0, color);
}

pub fn icon_button(ui: &mut Ui, i: Icon, text: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(rect, 8.0, HOVER);
    }
    icon(ui.painter(), i, rect.center(), 17.0, if r.hovered() { TEXT } else { DIM });
    named(&r, text, None);
    focus_ring(ui, &r, 8);
    r.on_hover_text(text)
}

/// The one main action.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    let r = ui.add(egui::Button::new(RichText::new(text).color(BG).strong()).fill(ACCENT).min_size(vec2(0.0, 34.0)).corner_radius(9.0));
    focus_ring(ui, &r, 9);
    r
}

pub fn dim(text: impl Into<String>) -> RichText {
    RichText::new(text).color(DIM).size(12.5)
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).color(DIM).strong());
}

/// A full-width line in a list.
pub fn choice(ui: &mut Ui, text: &str, on: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    if on || r.hovered() {
        ui.painter().rect_filled(rect, 7.0, if on { RAISED } else { HOVER.gamma_multiply(0.6) });
    }
    let room = rect.width() - 44.0;
    let g = egui::WidgetText::from(RichText::new(text).size(13.5)).into_galley(ui, Some(egui::TextWrapMode::Truncate), room, egui::TextStyle::Body);
    ui.painter().galley(pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0), g, TEXT);
    if on {
        icon(ui.painter(), Icon::Check, pos2(rect.right() - 16.0, rect.center().y), 14.0, ACCENT);
    }
    named(&r, text, Some(on));
    focus_ring(ui, &r, 7);
    r
}

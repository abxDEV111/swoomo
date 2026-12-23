//! "Dark studio": near-black panels, one accent colour, compact controls.
//! Icons are drawn, so they are sharp at any size and need no font.

use eframe::egui::{self, Align2, Color32, CornerRadius, FontData, FontFamily, FontId, FontTweak, Painter, Pos2, Rect, Response, RichText, Sense, Shadow, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::sync::Arc;

/// Inter, by The Inter Project Authors. SIL Open Font License 1.1.
const INTER: &[u8] = include_bytes!("../assets/Inter.ttf");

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

/// One font file holds every weight.
fn inter(weight: f32) -> Arc<FontData> {
    let coords = egui::epaint::text::VariationCoords::new([(b"wght", weight)]);
    Arc::new(FontData::from_static(INTER).tweak(FontTweak { coords, ..FontTweak::default() }))
}

fn fonts(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    f.font_data.insert("inter".into(), inter(450.0));
    f.font_data.insert("inter-strong".into(), inter(620.0));
    // The built-in fonts stay behind it, for letters that Inter lacks.
    let rest = f.families.entry(FontFamily::Proportional).or_default();
    let mut strong = rest.clone();
    rest.insert(0, "inter".into());
    strong.insert(0, "inter-strong".into());
    f.families.insert(FontFamily::Name("strong".into()), strong);
    ctx.set_fonts(f);
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

pub fn style(ctx: &egui::Context) {
    fonts(ctx);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.interaction.selectable_labels = false;
        s.animation_time = 0.12;
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = BG;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.slider_trailing_fill = true;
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

/// Around the bar and around what opens above it.
pub fn shadows(ctx: &egui::Context, on: bool) {
    let shadow = |down: i8, blur: u8| Shadow { offset: [0, down], blur, spread: 0, color: Color32::from_black_alpha(if on { 140 } else { 0 }) };
    ctx.all_styles_mut(|s| (s.visuals.window_shadow, s.visuals.popup_shadow) = (shadow(6, 22), shadow(3, 12)));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Screen,
    Window,
    Area,
    Microphone,
    Speaker,
    Camera,
    Gear,
    Close,
    Pause,
    Play,
    Stop,
    Check,
    Down,
    Folder,
    Bin,
    Grip,
    Timer,
    Recent,
    Undo,
    Redo,
    Scissors,
    Split,
    Flag,
    Crop,
    Zoom,
    Minus,
    Plus,
    Keys,
    SecondBack,
    SecondOn,
    PictureBack,
    PictureOn,
    Auto,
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
        Icon::Camera => {
            p.rect_stroke(rect(-8.8, -5.5, 3.2, 5.5), round(2.6), line, StrokeKind::Middle);
            p.add(egui::Shape::closed_line(vec![at(3.4, -1.4), at(8.6, -4.6), at(8.6, 4.6), at(3.4, 1.4)], line));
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
        Icon::Folder => {
            let edge = [(-8.0, -5.5), (-2.5, -5.5), (-0.5, -3.2), (8.0, -3.2), (8.0, 6.5), (-8.0, 6.5)];
            p.add(egui::Shape::closed_line(edge.iter().map(|b| at(b.0, b.1)).collect(), line));
        }
        Icon::Bin => {
            p.line_segment([at(-7.0, -4.5), at(7.0, -4.5)], line);
            p.add(egui::Shape::line([(-2.8, -4.5), (-2.8, -7.2), (2.8, -7.2), (2.8, -4.5)].iter().map(|b| at(b.0, b.1)).collect(), line));
            p.add(egui::Shape::line([(-5.3, -4.5), (-4.5, 7.5), (4.5, 7.5), (5.3, -4.5)].iter().map(|b| at(b.0, b.1)).collect(), line));
        }
        Icon::Grip => {
            for (x, y) in [(-2.6, -5.6), (2.6, -5.6), (-2.6, 0.0), (2.6, 0.0), (-2.6, 5.6), (2.6, 5.6)] {
                p.circle_filled(at(x, y), 1.5 * k, color);
            }
        }
        Icon::Timer => {
            p.circle_stroke(at(0.0, 1.2), 6.8 * k, line);
            p.line_segment([at(-2.2, -8.4), at(2.2, -8.4)], line);
            p.line_segment([at(0.0, 1.4), at(2.6, -1.8)], line);
        }
        Icon::Recent => {
            let arc = (0..=20).map(|n| {
                let a = -2.75 + 5.25 * n as f32 / 20.0;
                at(a.cos() * 7.2 + 0.4, a.sin() * 7.2)
            });
            p.add(egui::Shape::line(arc.collect(), line));
            p.add(egui::Shape::line(vec![at(-7.4, -7.2), at(-6.6, -2.6), at(-2.2, -3.4)], line));
            p.add(egui::Shape::line(vec![at(0.4, -3.8), at(0.4, 0.4), at(3.4, 2.0)], line));
        }
        Icon::Undo | Icon::Redo => {
            let m = if i == Icon::Undo { 1.0 } else { -1.0 };
            p.add(egui::Shape::line([(-6.5, -2.5), (2.5, -2.5)].iter().map(|b| at(b.0 * m, b.1)).collect(), line));
            let arc = (0..=12).map(|n| {
                let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * n as f32 / 12.0;
                at((2.5 + a.cos() * 4.4) * m, 1.9 + a.sin() * 4.4)
            });
            p.add(egui::Shape::line(arc.collect(), line));
            p.line_segment([at(2.5 * m, 6.3), at(-2.0 * m, 6.3)], line);
            p.add(egui::Shape::line([(-3.0, -6.2), (-6.8, -2.5), (-3.0, 1.2)].iter().map(|b| at(b.0 * m, b.1)).collect(), line));
        }
        Icon::Scissors => {
            for y in [-1.0, 1.0f32] {
                p.circle_stroke(at(-5.2, y * 4.4), 2.6 * k, line);
                p.line_segment([at(-3.0, y * 3.0), at(7.5, y * -4.6)], line);
            }
        }
        Icon::Split => {
            p.line_segment([at(0.0, -8.0), at(0.0, 8.0)], line);
            p.add(egui::Shape::line([(-3.2, -5.0), (-7.8, -5.0), (-7.8, 5.0), (-3.2, 5.0)].iter().map(|b| at(b.0, b.1)).collect(), line));
            p.add(egui::Shape::line([(3.2, -5.0), (7.8, -5.0), (7.8, 5.0), (3.2, 5.0)].iter().map(|b| at(b.0, b.1)).collect(), line));
        }
        Icon::Flag => {
            p.line_segment([at(-5.0, -7.5), at(-5.0, 8.0)], line);
            p.add(egui::Shape::closed_line([(-5.0, -7.0), (6.5, -7.0), (3.5, -2.8), (6.5, 1.4), (-5.0, 1.4)].iter().map(|b| at(b.0, b.1)).collect(), line));
        }
        Icon::Crop => {
            p.add(egui::Shape::line([(-4.5, -8.5), (-4.5, 4.5), (8.5, 4.5)].iter().map(|b| at(b.0, b.1)).collect(), line));
            p.add(egui::Shape::line([(-8.5, -4.5), (4.5, -4.5), (4.5, 8.5)].iter().map(|b| at(b.0, b.1)).collect(), line));
        }
        Icon::Zoom => {
            p.circle_stroke(at(-1.5, -1.5), 6.3 * k, line);
            p.line_segment([at(3.2, 3.2), at(8.0, 8.0)], line);
            p.line_segment([at(-4.3, -1.5), at(1.3, -1.5)], line);
            p.line_segment([at(-1.5, -4.3), at(-1.5, 1.3)], line);
        }
        Icon::Minus => {
            p.line_segment([at(-5.5, 0.0), at(5.5, 0.0)], line);
        }
        Icon::Plus => {
            p.line_segment([at(-5.5, 0.0), at(5.5, 0.0)], line);
            p.line_segment([at(0.0, -5.5), at(0.0, 5.5)], line);
        }
        Icon::Keys => {
            p.rect_stroke(rect(-9.0, -5.5, 9.0, 5.5), round(2.0), line, StrokeKind::Middle);
            for x in [-5.4, -1.8, 1.8, 5.4] {
                p.circle_filled(at(x, -1.8), 0.95 * k, color);
            }
            p.line_segment([at(-4.0, 2.4), at(4.0, 2.4)], line);
        }
        Icon::Down => {
            p.line_segment([at(-4.5, -2.0), at(0.0, 2.5)], line);
            p.line_segment([at(0.0, 2.5), at(4.5, -2.0)], line);
        }
        Icon::SecondBack | Icon::SecondOn => {
            // An arrow that turns around a 1.
            let m = if i == Icon::SecondBack { -1.0 } else { 1.0 };
            let arc = (0..=28).map(|n| {
                let a = -0.62 + 5.0 * n as f32 / 28.0;
                at(a.cos() * 8.4 * m, 1.0 + a.sin() * 8.4)
            });
            p.add(egui::Shape::line(arc.collect(), line));
            p.add(egui::Shape::line([(-2.4, -10.2), (0.4, -7.6), (-2.2, -4.8)].iter().map(|b| at(b.0 * m, b.1)).collect(), line));
            p.add(egui::Shape::line(vec![at(-1.6, 0.0), at(0.6, -1.6), at(0.6, 5.0)], line));
        }
        Icon::PictureBack | Icon::PictureOn => {
            let m = if i == Icon::PictureBack { -1.0 } else { 1.0 };
            p.line_segment([at(-6.0 * m, -5.6), at(-6.0 * m, 5.6)], line);
            p.add(egui::Shape::convex_polygon(vec![at(-2.4 * m, -5.4), at(6.4 * m, 0.0), at(-2.4 * m, 5.4)], color, Stroke::NONE));
        }
        Icon::Auto => {
            // Two sparks, each made of two thin crossed shapes.
            for (x, y, r) in [(-1.6, 1.4, 7.6), (6.2, -6.0, 3.6)] {
                let w = r * 0.24;
                p.add(egui::Shape::convex_polygon(vec![at(x, y - r), at(x + w, y), at(x, y + r), at(x - w, y)], color, Stroke::NONE));
                p.add(egui::Shape::convex_polygon(vec![at(x - r, y), at(x, y - w), at(x + r, y), at(x, y + w)], color, Stroke::NONE));
                p.circle_filled(at(x, y), w * 1.5 * k, color);
            }
        }
    }
}

/// Lets screen readers and the keyboard find a drawn control.
pub fn named(r: &Response, text: &str, on: Option<bool>) {
    r.widget_info(|| match on {
        Some(v) => egui::WidgetInfo::selected(egui::Role::Button, true, v, text),
        None => egui::WidgetInfo::labeled(egui::Role::Button, true, text),
    });
}

/// A small menu right above something whose middle is at `x`. Also returns
/// whether it is under the mouse.
pub fn above<R>(ui: &Ui, name: &str, x: f32, bottom: f32, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    const WIDTH: f32 = 304.0;
    let room = ui.ctx().content_rect().shrink(8.0);
    let left = (x - WIDTH / 2.0).clamp(room.left(), (room.right() - WIDTH).max(room.left()));
    let area = egui::Area::new(ui.scope_id().with(name)).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(pos2(left, bottom - 9.0));
    let shown = area.show(ui.ctx(), |ui| {
        let tip = pos2(x.clamp(left + 16.0, left + WIDTH - 16.0), bottom - 3.0);
        let points = vec![tip, tip + vec2(-7.0, -7.0), tip + vec2(7.0, -7.0)];
        ui.painter().add(egui::Shape::convex_polygon(points, LINE, Stroke::NONE));
        let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(12.0).inner_margin(7.0).shadow(ui.visuals().popup_shadow);
        frame.show(ui, |ui| {
            ui.set_width(WIDTH - 16.0);
            add(ui)
        })
        .inner
    });
    (shown.inner, shown.response.contains_pointer())
}

/// Where something that is pulled belongs now, if it was at `at` when it was
/// taken. The mouse keeps hold of the same spot on it. None until the mouse
/// has really moved, because a press alone must not change anything.
pub fn pulled(r: &Response, at: Pos2) -> Option<Pos2> {
    let (now, from) = r.ctx.input(|i| (i.pointer.interact_pos(), i.pointer.press_origin()));
    let (now, from) = (now?, from?);
    let id = r.id.with("hold");
    if r.drag_started() {
        r.ctx.data_mut(|d| d.insert_temp(id, (from - at, false)));
    }
    let (hold, moved): (Vec2, bool) = r.ctx.data(|d| d.get_temp(id)).filter(|_| r.dragged())?;
    if !moved && now.distance(from) < 3.0 {
        return None;
    }
    r.ctx.data_mut(|d| d.insert_temp(id, (hold, true)));
    Some(now - hold)
}

/// For a button that can be held: true when it is pressed, and then again and
/// again until it is let go.
pub fn repeats(r: &Response) -> bool {
    const FIRST: f64 = 0.4;
    const NEXT: f64 = 0.1;
    let (id, now) = (r.id.with("held"), r.ctx.input(|i| i.time));
    let due: Option<f64> = r.ctx.data(|d| d.get_temp(id));
    if !r.is_pointer_button_down_on() {
        r.ctx.data_mut(|d| d.remove::<f64>(id));
        // The keyboard, or a click too short to be seen as held.
        return r.clicked() && due.is_none();
    }
    let on = due.is_none_or(|t| now >= t && r.contains_pointer());
    let next = if on { now + if due.is_none() { FIRST } else { NEXT } } else { due.unwrap_or(now) };
    r.ctx.data_mut(|d| d.insert_temp(id, next));
    r.ctx.request_repaint_after(std::time::Duration::from_secs_f64((next - now).max(0.0)));
    on
}

pub fn focus_ring(ui: &Ui, r: &Response, radius: u8) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect, radius, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
    }
}

pub fn icon_button(ui: &mut Ui, i: Icon, text: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(rect, 8.0, HOVER);
    }
    let color = if !ui.is_enabled() { DIM.gamma_multiply(0.4) } else if r.hovered() { TEXT } else { DIM };
    icon(ui.painter(), i, rect.center(), 17.0, color);
    named(&r, text, None);
    focus_ring(ui, &r, 8);
    r.on_hover_text(text)
}

/// A small button with an icon and, if there is room, its name. `on` keeps it lit.
pub fn tool(ui: &mut Ui, i: Icon, name: &str, hint: &str, on: bool, wide: bool) -> Response {
    let color = if !ui.is_enabled() { DIM.gamma_multiply(0.4) } else if on { ACCENT } else { TEXT };
    let text = ui.painter().layout_no_wrap(name.into(), FontId::proportional(12.5), color);
    let width = if wide { text.size().x + 40.0 } else { 32.0 };
    let (rect, r) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    if on || r.hovered() {
        ui.painter().rect_filled(rect, 8.0, if on { ACCENT.gamma_multiply(0.18) } else { HOVER });
    }
    icon(ui.painter(), i, rect.left_center() + vec2(16.0, 0.0), 15.0, color);
    if wide {
        ui.painter().galley(rect.left_center() + vec2(30.0, -text.size().y / 2.0), text, color);
    }
    named(&r, name, on.then_some(true));
    focus_ring(ui, &r, 8);
    r.on_hover_text(hint)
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

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(strong(15.0)));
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

/// Choices side by side, of which one is on.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, now: &mut T, all: &[(T, &str)]) {
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    ui.painter().rect_filled(rect, 8.0, BG);
    let width = rect.width() / all.len() as f32;
    for (i, (value, text)) in all.iter().enumerate() {
        let part = Rect::from_min_size(rect.min + vec2(width * i as f32, 0.0), vec2(width, rect.height())).shrink(3.0);
        let r = ui.interact(part, row.id.with(i), Sense::click());
        let on = now == value;
        if on || r.hovered() {
            ui.painter().rect_filled(part, 6.0, if on { HOVER } else { RAISED.gamma_multiply(0.7) });
        }
        let color = if !ui.is_enabled() { DIM.gamma_multiply(0.5) } else if on { TEXT } else { DIM };
        ui.painter().text(part.center(), Align2::CENTER_CENTER, *text, FontId::proportional(12.5), color);
        named(&r, text, Some(on));
        focus_ring(ui, &r, 6);
        if r.clicked() {
            *now = *value;
        }
    }
}

/// A name with an on-off switch at the right. Returns true when it changed.
pub fn switch(ui: &mut Ui, on: &mut bool, text: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    if r.clicked() {
        *on = !*on;
    }
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, text, FontId::proportional(13.0), TEXT);
    let body = Rect::from_center_size(rect.right_center() - vec2(18.0, 0.0), vec2(34.0, 19.0));
    let k = ui.ctx().animate_bool(r.id, *on);
    ui.painter().rect_filled(body, 9.5, HOVER.lerp_to_gamma(ACCENT, k));
    ui.painter().circle_filled(pos2(body.left() + 9.5 + 15.0 * k, body.center().y), 7.0, Color32::WHITE);
    named(&r, text, Some(*on));
    focus_ring(ui, &r, 7);
    r.clicked()
}

/// A name, a slider and its value in one row.
pub fn slider(ui: &mut Ui, text: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>, say: &dyn Fn(f32) -> String) {
    ui.horizontal(|ui| {
        let (name, _) = ui.allocate_exact_size(vec2(62.0, 22.0), Sense::hover());
        ui.painter().text(name.left_center(), Align2::LEFT_CENTER, text, FontId::proportional(13.0), TEXT);
        let shown = say(*value);
        ui.spacing_mut().slider_width = ui.available_width() - 48.0;
        ui.spacing_mut().slider_rail_height = 4.0;
        ui.visuals_mut().selection.bg_fill = ACCENT.gamma_multiply(0.8);
        let r = ui.add(egui::Slider::new(value, range).show_value(false));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, text));
        let (number, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        ui.painter().text(number.right_center(), Align2::RIGHT_CENTER, shown, FontId::proportional(12.5), DIM);
    });
}

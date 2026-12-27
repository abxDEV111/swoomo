//! How everything looks: two palettes, one font, and the controls that are used
//! all over the window.

use crate::icons::{Icon, icon};
use crate::settings::Theme;
use crate::words::numbers;
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, FontData, FontFamily, FontId, FontTweak, Painter, Popup, Pos2, Rect, Response, RichText, Sense, Shadow, Stroke, StrokeKind, TextStyle, Ui, Vec2, pos2, vec2};
use std::ops::RangeInclusive;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use swoomo_export::INTER;


/// All colours, once for dark and once for light.
pub struct Colors {
    /// Behind the video.
    pub ground: Color32,
    pub panel: Color32,
    /// Buttons, and the same under the mouse.
    pub raised: Color32,
    pub hover: Color32,
    pub line: Color32,
    /// Where something can be typed or chosen.
    pub field: Color32,
    /// The chosen one of several in a field.
    pub pick: Color32,
    /// The empty part of a slider, and a switch that is off.
    pub track: Color32,
    /// An empty row of the timeline.
    pub row: Color32,
    /// A segment of the video.
    pub clip: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    /// A tinted ground for what is switched on, and text on it.
    pub lit: Color32,
    pub on_lit: Color32,
    pub red: Color32,
    pub green: Color32,
    pub yellow: Color32,
    /// The rows of the timeline.
    pub zoom: Color32,
    pub notes: Color32,
    pub items: Color32,
    pub keys: Color32,
    pub camera: Color32,
    pub microphone: Color32,
    pub sound: Color32,
    pub music: Color32,
    /// The line that shows where the video is.
    pub ink: Color32,
    /// How strong the colour of a row is in its bars.
    bar: f32,
    shadow: Color32,
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// `k` of the second colour over the first one.
pub const fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    const fn one(a: u8, b: u8, k: f32) -> u8 {
        (a as f32 + (b as f32 - a as f32) * k + 0.5) as u8
    }
    Color32::from_rgb(one(a.r(), b.r(), k), one(a.g(), b.g(), k), one(a.b(), b.b(), k))
}

const DARK: Colors = Colors {
    ground: rgb(0x0c0d0f),
    panel: rgb(0x141518),
    raised: rgb(0x212328),
    hover: rgb(0x2b2e34),
    line: rgb(0x26282e),
    field: rgb(0x0e0f11),
    pick: rgb(0x2b2e34),
    track: rgb(0x33363d),
    row: rgb(0x17181c),
    clip: rgb(0x2c2f36),
    text: rgb(0xe4e6eb),
    dim: rgb(0x979ca8),
    accent: rgb(0xff7a45),
    on_accent: rgb(0x17120f),
    lit: mix(rgb(0x141518), rgb(0xff7a45), 0.14),
    on_lit: rgb(0xff7a45),
    red: rgb(0xff6b6b),
    green: rgb(0x58c882),
    yellow: rgb(0xf0be50),
    zoom: rgb(0xff7a45),
    notes: rgb(0xa78bfa),
    items: rgb(0xf2c04c),
    keys: rgb(0xf08abf),
    camera: rgb(0x5fa8f5),
    microphone: rgb(0x5ccf92),
    sound: rgb(0x4fc4c9),
    music: rgb(0xb9d15a),
    ink: Color32::WHITE,
    bar: 0.32,
    shadow: Color32::from_black_alpha(140),
};

const LIGHT: Colors = Colors {
    ground: rgb(0xe9ebf0),
    panel: rgb(0xffffff),
    raised: rgb(0xf0f1f5),
    hover: rgb(0xe5e7ed),
    line: rgb(0xe0e2e8),
    field: rgb(0xf4f5f8),
    pick: rgb(0xffffff),
    track: rgb(0xd6d9e1),
    row: rgb(0xf5f6f9),
    clip: rgb(0xdfe2ea),
    text: rgb(0x1b1e25),
    dim: rgb(0x5f6571),
    accent: rgb(0xc9470f),
    on_accent: rgb(0xffffff),
    lit: mix(rgb(0xffffff), rgb(0xc9470f), 0.11),
    on_lit: rgb(0xa63908),
    red: rgb(0xc62828),
    green: rgb(0x157347),
    yellow: rgb(0x8a5a00),
    zoom: rgb(0xed5f27),
    notes: rgb(0x7c5cf0),
    items: rgb(0xc08508),
    keys: rgb(0xcf4a90),
    camera: rgb(0x2f7fe0),
    microphone: rgb(0x1fa262),
    sound: rgb(0x1595a0),
    music: rgb(0x738f14),
    ink: rgb(0x1b1e25),
    bar: 0.256,
    shadow: Color32::from_black_alpha(50),
};

static IS_LIGHT: AtomicBool = AtomicBool::new(false);

/// U2. The colours of now.
pub fn colors() -> &'static Colors {
    if IS_LIGHT.load(Relaxed) { &LIGHT } else { &DARK }
}

impl Colors {
    /// Ground and edge of a bar in a row of this colour.
    pub fn bar(&self, row: Color32) -> (Color32, Color32) {
        (mix(self.panel, row, self.bar), mix(self.panel, row, 0.7))
    }

    /// The ground of a button.
    pub fn under(&self, r: &Response) -> Color32 {
        if r.hovered() || r.has_focus() { self.hover } else { self.raised }
    }
}

/// U2. Makes the whole window light or dark. Call it before each picture.
pub fn follow(ctx: &egui::Context, wish: Theme) {
    let light = match wish {
        Theme::System => crate::desktop::wants_light(),
        Theme::Light => true,
        Theme::Dark => false,
    };
    if IS_LIGHT.swap(light, Relaxed) != light {
        ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
        ctx.request_repaint();
    }
}

static WINDOW: OnceLock<egui::Context> = OnceLock::new();

/// Draws the window again, if there is one. For threads that began before it.
pub fn repaint() {
    if let Some(ctx) = WINDOW.get() {
        ctx.request_repaint();
    }
}

/// U5. Noto Sans SC, but only the letters of our own texts. What someone writes
/// themselves comes from the fonts of the system. Made by `scripts/chinese-font.py`.
const CHINESE: &[u8] = include_bytes!("../assets/NotoSansSC.ttf");

/// One font file holds every weight.
fn face(font: &'static [u8], weight: f32) -> Arc<FontData> {
    let coords = egui::epaint::text::VariationCoords::new([(b"wght", weight)]);
    Arc::new(FontData::from_static(font).tweak(FontTweak { coords, ..FontTweak::default() }))
}

fn fonts(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    // The built-in fonts stay behind them, for signs that these lack.
    let rest = f.families.entry(FontFamily::Proportional).or_default().clone();
    for (name, weight) in [("inter", 450.0), ("medium", 540.0), ("strong", 620.0)] {
        let chinese = format!("{name} chinese");
        f.font_data.insert(name.into(), face(INTER, weight));
        f.font_data.insert(chinese.clone(), face(CHINESE, weight));
        let all = [name.into(), chinese].into_iter().chain(rest.clone()).collect();
        f.families.insert(if name == "inter" { FontFamily::Proportional } else { FontFamily::Name(name.into()) }, all);
    }
    ctx.set_fonts(f);
}

/// For measuring words before there is a window, in the same fonts.
pub fn measured<T>(work: impl Fn(&Painter) -> T) -> T {
    let ctx = egui::Context::default();
    fonts(&ctx);
    let mut found = None;
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| found = Some(work(ui.painter())));
    // Nobody will draw these letters.
    out.textures_delta.clear();
    found.expect("egui has asked for the content")
}

/// For what can be pressed.
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

fn dress(s: &mut egui::Style, c: &Colors) {
    s.spacing.item_spacing = vec2(8.0, 8.0);
    s.spacing.button_padding = vec2(12.0, 6.0);
    s.spacing.menu_margin = egui::Margin::same(6);
    s.interaction.selectable_labels = false;
    s.animation_time = 0.12;
    let bar = &mut s.spacing.scroll;
    // One should see that there is more, also without the mouse on it.
    (bar.bar_width, bar.floating_width, bar.dormant_handle_opacity, bar.active_handle_opacity) = (6.0, 4.0, 0.55, 0.8);
    s.text_styles = [(TextStyle::Small, FontId::proportional(11.0)), (TextStyle::Body, FontId::proportional(12.5)), (TextStyle::Button, medium(12.5)), (TextStyle::Heading, strong(14.0)), (TextStyle::Monospace, FontId::monospace(12.5))].into();
    let v = &mut s.visuals;
    (v.panel_fill, v.window_fill, v.extreme_bg_color, v.faint_bg_color) = (c.panel, c.panel, c.field, c.row);
    (v.text_edit_bg_color, v.override_text_color, v.weak_text_color) = (Some(c.field), Some(c.text), Some(c.dim));
    (v.warn_fg_color, v.error_fg_color, v.hyperlink_color) = (c.yellow, c.red, c.accent);
    (v.window_stroke, v.window_corner_radius, v.menu_corner_radius) = (Stroke::new(1.0, c.line), CornerRadius::same(14), CornerRadius::same(11));
    v.window_shadow = Shadow { offset: [0, 10], blur: 34, spread: 0, color: c.shadow };
    v.popup_shadow = Shadow { offset: [0, 4], blur: 16, spread: 0, color: c.shadow };
    v.selection.bg_fill = c.accent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, c.accent);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, c.line);
    for (w, ground, line) in [(&mut v.widgets.inactive, c.raised, Stroke::NONE), (&mut v.widgets.hovered, c.hover, Stroke::new(1.0, c.line)), (&mut v.widgets.active, c.hover, Stroke::new(1.0, c.accent)), (&mut v.widgets.open, c.hover, Stroke::new(1.0, c.line))] {
        (w.corner_radius, w.bg_fill, w.weak_bg_fill, w.bg_stroke, w.expansion) = (CornerRadius::same(9), ground, ground, line, 0.0);
        w.fg_stroke = Stroke::new(1.0, c.text);
    }
}

/// Fonts and colours for a new window.
pub fn style(ctx: &egui::Context, wish: Theme) {
    let _ = WINDOW.set(ctx.clone());
    fonts(ctx);
    ctx.style_mut_of(egui::Theme::Dark, |s| dress(s, &DARK));
    ctx.style_mut_of(egui::Theme::Light, |s| dress(s, &LIGHT));
    ctx.set_theme(egui::Theme::Dark);
    follow(ctx, wish);
}

/// Around the bar and around what opens above it.
pub fn shadows(ctx: &egui::Context, on: bool) {
    let shadow = |down: i8, blur: u8| Shadow { offset: [0, down], blur, spread: 0, color: Color32::from_black_alpha(if on { 140 } else { 0 }) };
    ctx.all_styles_mut(|s| (s.visuals.window_shadow, s.visuals.popup_shadow) = (shadow(6, 22), shadow(3, 12)));
}

/// Lets screen readers and the keyboard find a drawn control.
pub fn named(r: &Response, text: &str, on: Option<bool>) {
    // Nothing can be done with a segment in a locked row.
    let ready = r.enabled() && r.sense.interactive();
    r.widget_info(|| match on {
        Some(v) => egui::WidgetInfo::selected(egui::Role::Button, ready, v, text),
        None => egui::WidgetInfo::labeled(egui::Role::Button, ready, text),
    });
}

/// Where something that is pulled belongs now, if it was at `at` when it was
/// taken. The mouse keeps hold of the same spot on it. None until the mouse
/// has really moved, because a press alone must not change anything.
pub fn pulled(r: &Response, at: Pos2) -> Option<Pos2> {
    by_keys(r, false).map(|by| at + by).or_else(|| by_mouse(r, at))
}

/// The same for something that only goes to the left and right.
pub fn pulled_along(r: &Response, x: f32) -> Option<f32> {
    by_keys(r, true).map(|by| x + by.x).or_else(|| by_mouse(r, pos2(x, 0.0)).map(|p| p.x))
}

fn by_mouse(r: &Response, at: Pos2) -> Option<Pos2> {
    let (now, from) = r.ctx.input(|i| (i.pointer.interact_pos(), i.pointer.press_origin()));
    let now = now?;
    let id = r.id.with("hold");
    if r.drag_started() {
        let from = from?;
        r.ctx.data_mut(|d| d.insert_temp(id, (from, from - at, false)));
    }
    // On a busy computer, the last movement and letting go come together.
    let held = r.dragged() || r.drag_stopped();
    let (from, hold, moved): (Pos2, Vec2, bool) = r.ctx.data(|d| d.get_temp(id)).filter(|_| held)?;
    if !moved && now.distance(from) < 3.0 {
        return None;
    }
    r.ctx.data_mut(|d| d.insert_temp(id, (from, hold, true)));
    Some(now - hold)
}

/// How far an arrow key moves something, and how far with Alt.
const STEP: f32 = 8.0;
const FINE: f32 = 1.0;

/// Where an arrow key goes. With Ctrl or Shift, it means something else.
fn arrow(e: &egui::Event) -> Option<Vec2> {
    let egui::Event::Key { key, pressed: true, modifiers, .. } = e else { return None };
    let way = match key {
        egui::Key::ArrowLeft => vec2(-1.0, 0.0),
        egui::Key::ArrowRight => vec2(1.0, 0.0),
        egui::Key::ArrowUp => vec2(0.0, -1.0),
        egui::Key::ArrowDown => vec2(0.0, 1.0),
        _ => return None,
    };
    (!modifiers.ctrl && !modifiers.command && !modifiers.shift).then(|| way * if modifiers.alt { FINE } else { STEP })
}

/// U1. Whatever can be pulled also goes with the arrow keys, once Tab has reached
/// it. Says how far now. `flat` is for what only goes to the left and right.
pub fn by_keys(r: &Response, flat: bool) -> Option<Vec2> {
    if !r.has_focus() || !r.sense.senses_drag() {
        return None;
    }
    // Without this, egui would go on to another control.
    let all = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
    r.ctx.memory_mut(|m| m.set_focus_lock_filter(r.id, all));
    r.ctx.data_mut(|d| d.insert_temp(egui::Id::unique("steered"), (r.id, flat)));
    // Above what it is a part of, and below all dialogs.
    let p = r.ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("steered")));
    p.rect_stroke(r.interact_rect.expand(1.0), 4.0, Stroke::new(2.0, colors().ink), StrokeKind::Outside);
    let mut by = Vec2::ZERO;
    // Each press counts once, also if egui draws this picture twice.
    r.ctx.input_mut(|i| i.events.retain(|e| match arrow(e) {
        Some(way) if !flat || way.y == 0.0 => {
            by += way;
            false
        }
        _ => true,
    }));
    (by != Vec2::ZERO).then_some(by)
}

/// Whether someone has just taken it, with the mouse or with a key.
pub fn taken(r: &Response) -> bool {
    r.drag_started() || r.has_focus() && r.ctx.input(|i| i.events.iter().any(|e| arrow(e).is_some()))
}

/// Whether what is pulled may jump to something near. Alt switches it off. With
/// keys, nothing would get away from there again.
pub fn snaps(ctx: &egui::Context) -> bool {
    ctx.input(|i| !i.modifiers.alt && !i.events.iter().any(|e| arrow(e).is_some()))
}

/// What the arrow keys move, and whether only to the left and right.
pub fn steered(ctx: &egui::Context) -> Option<(egui::Id, bool)> {
    let last: Option<(egui::Id, bool)> = ctx.data(|d| d.get_temp(egui::Id::unique("steered")));
    last.filter(|l| ctx.memory(|m| m.focused()) == Some(l.0))
}

/// The same while such a key is down. All that it moves until then is one step
/// for undo.
pub fn steers(ctx: &egui::Context) -> Option<egui::Id> {
    use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
    let down = ctx.input(|i| [ArrowLeft, ArrowRight, ArrowUp, ArrowDown].into_iter().any(|k| i.key_down(k)));
    steered(ctx).filter(|_| down).map(|s| s.0)
}

/// Whether Ctrl or Shift belong to a click. On a busy computer, the click and
/// letting go of the key come together, so what counts is the moment of the click.
pub fn keys_held(ctx: &egui::Context) -> egui::Modifiers {
    ctx.input(|i| {
        let click = |e: &egui::Event| if let egui::Event::PointerButton { modifiers, .. } = e { Some(*modifiers) } else { None };
        i.events.iter().rev().find_map(click).unwrap_or(i.modifiers)
    })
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

/// What something is, beside it at the left, while the mouse is on it.
pub fn hint_left(r: &Response, text: &str) {
    let mut t = egui::Tooltip::for_enabled(r).gap(8.0);
    t.popup = t.popup.align(egui::RectAlign::LEFT);
    t.show(|ui| ui.label(text));
}

pub fn focus_ring(ui: &Ui, r: &Response, radius: u8) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect, radius, Stroke::new(1.5, colors().accent), StrokeKind::Inside);
    }
}

/// A window in front of everything, for `egui::Modal`.
pub fn sheet(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::new().fill(colors().panel).stroke(Stroke::new(1.0, colors().line)).corner_radius(16.0).inner_margin(20.0).shadow(ctx.global_style().visuals.window_shadow)
}

pub fn icon_button(ui: &mut Ui, i: Icon, text: &str) -> Response {
    small_button(ui, i, text, 32.0, 18.0)
}

/// A square button with only an icon.
pub fn small_button(ui: &mut Ui, i: Icon, text: &str, size: f32, inner: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let round = (size * 0.28) as u8;
    if r.hovered() {
        ui.painter().rect_filled(rect, round, colors().hover);
    }
    icon(ui.painter(), i, rect.center(), inner, if r.hovered() { colors().text } else { colors().dim });
    named(&r, text, None);
    focus_ring(ui, &r, round);
    r.on_hover_text(text)
}

/// What a tool with its name needs beside the name.
pub const TOOL_SPARE: f32 = 42.0;

/// A button with an icon and, if there is room, its name. `on` keeps it lit.
pub fn tool(ui: &mut Ui, i: Icon, name: &str, hint: &str, on: bool, wide: Option<f32>) -> Response {
    let color = if on { colors().on_lit } else { colors().text };
    let text = ui.painter().layout_no_wrap(name.into(), medium(12.5), color);
    let width = wide.map_or(34.0, |spare| text.size().x + spare);
    let (rect, r) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    if on || r.hovered() {
        ui.painter().rect_filled(rect, 9.0, if on { colors().lit } else { colors().hover });
    }
    let closer = wide.map_or(0.0, |spare| (TOOL_SPARE - spare) / 2.0);
    icon(ui.painter(), i, rect.left_center() + vec2(17.0 - closer * 0.75, 0.0), 18.0, color);
    if wide.is_some() {
        ui.painter().galley(rect.left_center() + vec2(33.0 - closer * 1.25, -text.size().y / 2.0), text, color);
    }
    named(&r, name, on.then_some(true));
    focus_ring(ui, &r, 9);
    r.on_hover_text(hint)
}

/// The one main action.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    let r = ui.add(egui::Button::new(RichText::new(text).color(colors().on_accent).font(strong(12.5))).fill(colors().accent).min_size(vec2(0.0, 32.0)).corner_radius(9.0));
    focus_ring(ui, &r, 9);
    r
}

/// The same with an icon, and without a name if there is no room.
pub fn primary_with(ui: &mut Ui, i: Icon, text: &str, names: bool) -> Response {
    let c = colors();
    let g = ui.painter().layout_no_wrap(if names { text.into() } else { String::new() }, strong(12.5), c.on_accent);
    let (rect, r) = ui.allocate_exact_size(vec2(if names { g.size().x + 45.0 } else { 34.0 }, 32.0), Sense::click());
    ui.painter().rect_filled(rect, 9.0, if r.hovered() { mix(c.accent, c.text, 0.12) } else { c.accent });
    icon(ui.painter(), i, rect.left_center() + vec2(if names { 19.0 } else { 17.0 }, 0.0), 17.0, c.on_accent);
    ui.painter().galley(rect.left_center() + vec2(33.0, -g.size().y / 2.0), g, c.on_accent);
    named(&r, text, None);
    focus_ring(ui, &r, 9);
    if names { r } else { r.on_hover_text(text) }
}

/// Any other action.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Button::new(text).min_size(vec2(0.0, 32.0)))
}

/// U10. An action that nobody should press by mistake: only its name, in quiet letters.
pub fn quiet(ui: &mut Ui, text: &str) -> Response {
    let g = ui.painter().layout_no_wrap(text.into(), medium(12.0), Color32::PLACEHOLDER);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x, 28.0), Sense::click());
    ui.painter().galley(rect.left_center() - vec2(0.0, g.size().y / 2.0), g, if r.hovered() || r.has_focus() { colors().text } else { colors().dim });
    named(&r, text, None);
    focus_ring(ui, &r, 5);
    r
}

/// An action with an icon before its name.
pub fn labelled(ui: &mut Ui, i: Icon, text: &str) -> Response {
    let g = ui.painter().layout_no_wrap(text.into(), medium(12.5), colors().text);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 46.0, 32.0), Sense::click());
    ui.painter().rect_filled(rect, 9.0, colors().under(&r));
    icon(ui.painter(), i, rect.left_center() + vec2(20.0, 0.0), 17.0, colors().text);
    ui.painter().galley(rect.left_center() + vec2(34.0, -g.size().y / 2.0), g, colors().text);
    named(&r, text, None);
    focus_ring(ui, &r, 9);
    r
}

/// The same as wide as there is room, for buttons below each other. A long name
/// gets a second line.
pub fn labelled_wide(ui: &mut Ui, i: Icon, text: &str) -> Response {
    let wide = ui.available_width();
    let g = ui.painter().layout(text.into(), medium(12.5), colors().text, wide - 46.0);
    let (rect, r) = ui.allocate_exact_size(vec2(wide, 32f32.max(g.size().y + 14.0)), Sense::click());
    ui.painter().rect_filled(rect, 9.0, colors().under(&r));
    let left = rect.center().x - (g.size().x + 23.0) / 2.0;
    icon(ui.painter(), i, pos2(left + 8.5, rect.center().y), 17.0, colors().text);
    ui.painter().galley(pos2(left + 23.0, rect.center().y - g.size().y / 2.0), g, colors().text);
    named(&r, text, None);
    focus_ring(ui, &r, 9);
    r
}

/// One of few large actions, as wide as there is room.
pub fn wide(ui: &mut Ui, i: Option<Icon>, text: &str, ink: Color32, ground: Color32) -> Response {
    let (wide, sign) = (ui.available_width(), if i.is_some() { 22.0 } else { 0.0 });
    let g = ui.painter().layout(text.into(), strong(12.5), ink, wide - 24.0 - sign);
    let (rect, r) = ui.allocate_exact_size(vec2(wide, (if i.is_some() { 38f32 } else { 32.0 }).max(g.size().y + 14.0)), Sense::click());
    ui.painter().rect_filled(rect, 9.0, if r.hovered() { mix(ground, colors().text, 0.12) } else { ground });
    let left = rect.center().x - (g.size().x + sign) / 2.0;
    if let Some(i) = i {
        icon(ui.painter(), i, pos2(left + 7.0, rect.center().y), 16.0, ink);
    }
    ui.painter().galley(pos2(left + sign, rect.center().y - g.size().y / 2.0), g, ink);
    named(&r, text, None);
    focus_ring(ui, &r, 9);
    r
}

/// A button that opens a list, with what is chosen in it now. Names that people
/// have typed can be too long for it.
pub fn opener(ui: &mut Ui, text: &str, name: &str) -> Response {
    let g = cut_off(ui, text, medium(12.5), colors().text, (ui.available_width() - 44.0).clamp(60.0, 220.0));
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 44.0, 32.0), Sense::click());
    ui.painter().rect_filled(rect, 9.0, colors().under(&r));
    ui.painter().galley(rect.left_center() + vec2(13.0, -g.size().y / 2.0), g, colors().text);
    icon(ui.painter(), Icon::Down, rect.right_center() - vec2(18.0, 0.0), 14.0, colors().text);
    named(&r, name, None);
    focus_ring(ui, &r, 9);
    r
}

/// One line of a menu.
pub fn entry(ui: &mut Ui, i: Icon, text: &str, color: Color32) -> Response {
    entry_with(ui, i, text, "", color)
}

/// The same with the key that does it.
pub fn entry_with(ui: &mut Ui, i: Icon, text: &str, key: &str, color: Color32) -> Response {
    let g = ui.painter().layout_no_wrap(text.into(), medium(12.5), color);
    let key = ui.painter().layout_no_wrap(key.into(), FontId::proportional(11.5), colors().dim);
    let own = g.size().x + 52.0 + if key.size().x > 0.0 { key.size().x + 20.0 } else { 0.0 };
    // The first time, egui asks how wide the menu wants to be.
    let width = if ui.is_sizing_pass() { own } else { ui.available_width().max(own) };
    let (rect, r) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, 8.0, colors().hover);
    }
    icon(ui.painter(), i, rect.left_center() + vec2(18.0, 0.0), 17.0, color);
    ui.painter().galley(rect.left_center() + vec2(36.0, -g.size().y / 2.0), g, color);
    ui.painter().galley(rect.right_center() - vec2(12.0 + key.size().x, key.size().y / 2.0), key, colors().dim);
    named(&r, text, None);
    done_with(ui, &r);
    r
}

/// U1. A list closes once something is chosen, also if that was done with Enter.
/// By itself, egui only does it for the mouse.
fn done_with(ui: &Ui, r: &Response) {
    let list = |s: &egui::UiStack| matches!(s.kind(), Some(egui::UiKind::Menu | egui::UiKind::Popup));
    if r.clicked() && ui.stack().iter().any(list) {
        ui.close();
    }
}

pub fn dim(text: impl Into<String>) -> RichText {
    RichText::new(text).color(colors().dim).size(12.0)
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(strong(15.0)));
}

/// The name of the controls that follow.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(strong(12.0)).color(colors().dim));
}

/// A thin line between two groups of buttons.
pub fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, colors().line));
}

/// A name, and beside it, `wide` points wide, what is chosen now. A click opens
/// the list. Each choice has a name, and maybe something about it.
pub fn dropdown<T: PartialEq + Copy>(ui: &mut Ui, name: &str, wide: f32, now: &mut T, all: &[(T, &str, String)]) {
    let c = colors();
    let (row, line) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let field = row.with_min_x(row.right() - wide);
    let g = cut_off(ui, name, FontId::proportional(12.5), c.text, field.left() - row.left() - 8.0);
    ui.painter().galley(row.left_center() - vec2(0.0, g.size().y / 2.0), g, c.text);

    // Not by its name: that is another one in every language.
    let r = ui.interact(field, line.id.with("list"), Sense::click());
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&r));
    let edge = if open { c.accent } else if r.hovered() { c.dim } else { c.line };
    ui.painter().rect(field, 9.0, if r.hovered() || open { c.hover } else { c.field }, Stroke::new(1.0, edge), StrokeKind::Inside);
    let text = all.iter().find(|a| a.0 == *now).map_or("", |a| a.1);
    let g = cut_off(ui, text, medium(12.5), c.text, field.width() - 44.0);
    ui.painter().galley(field.left_center() + vec2(12.0, -g.size().y / 2.0), g, c.text);
    icon(ui.painter(), Icon::Down, field.right_center() - vec2(17.0, 0.0), 14.0, c.dim);
    named(&r, &(crate::words::bar().chosen)(name, text), None);
    focus_ring(ui, &r, 9);

    let around = ui.spacing().menu_margin.sum().x;
    let hit = list_of(ui, &r, 5.0, |ui| {
        ui.set_width(wide - around);
        ui.spacing_mut().item_spacing.y = 1.0;
        all.iter().filter(|(v, text, about)| choice_about(ui, text, about, v == now).clicked()).last().map(|a| a.0)
    });
    if let Some(v) = hit.flatten() {
        *now = v;
    }
}

/// The list below a button, as long as it is open. For buttons that can stand in a
/// dialog: egui brings to the front whatever was pressed, and that is the dialog. A
/// click that begins and ends in one picture would leave the list behind it.
pub fn list_of<R>(ui: &Ui, button: &Response, gap: f32, inside: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let shown = Popup::menu(button).gap(gap).show(inside)?;
    let (dialog, list) = (ui.layer_id(), shown.response.layer_id);
    if dialog.order == list.order {
        ui.ctx().set_sublayer(dialog, list);
    }
    Some(shown.inner)
}

/// A full-width line in a list.
pub fn choice(ui: &mut Ui, text: &str, on: bool) -> Response {
    choice_about(ui, text, "", on)
}

/// The same with something about it at the right.
pub fn choice_about(ui: &mut Ui, text: &str, said: &str, on: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    if on || r.hovered() {
        ui.painter().rect_filled(rect, 7.0, if on { colors().raised } else { colors().hover });
    }
    let about = ui.painter().layout_no_wrap(said.into(), FontId::proportional(11.5), colors().dim);
    let room = rect.width() - 44.0 - about.size().x;
    ui.painter().galley(pos2(rect.right() - 32.0 - about.size().x, rect.center().y - about.size().y / 2.0), about, colors().dim);
    let g = egui::WidgetText::from(RichText::new(text).size(13.0)).into_galley(ui, Some(egui::TextWrapMode::Truncate), room, TextStyle::Body);
    ui.painter().galley(pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0), g, colors().text);
    if on {
        icon(ui.painter(), Icon::Check, pos2(rect.right() - 16.0, rect.center().y), 15.0, colors().accent);
    }
    named(&r, &if said.is_empty() { text.into() } else { format!("{text}, {said}") }, Some(on));
    focus_ring(ui, &r, 7);
    done_with(ui, &r);
    r
}

/// Choices side by side, of which one is on.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, now: &mut T, all: &[(T, &str)]) {
    segments_called(ui, now, all, |name| name.into());
}

/// The same, if two rows have the same names: `full` makes the ones for screen
/// readers.
pub fn segments_called<T: PartialEq + Copy>(ui: &mut Ui, now: &mut T, all: &[(T, &str)], full: impl Fn(&str) -> String) {
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    ui.painter().rect(rect, 9.0, colors().field, Stroke::new(1.0, colors().line), StrokeKind::Inside);
    let layout = |size: f32| all.iter().map(|(_, text)| ui.painter().layout_no_wrap((*text).into(), medium(size), colors().text)).collect::<Vec<_>>();
    let (texts, widths) = shares(rect.width() - 6.0, layout);
    let mut left = rect.left() + 3.0;
    for (i, (((value, name), text), width)) in all.iter().zip(texts).zip(widths).enumerate() {
        let part = Rect::from_min_size(pos2(left, rect.top() + 3.0), vec2(width, rect.height() - 6.0));
        left += width;
        let r = ui.interact(part, row.id.with(i), Sense::click());
        let on = now == value;
        let p = ui.painter().with_clip_rect(part.expand(3.0).intersect(ui.clip_rect()));
        if on {
            if colors().pick == colors().panel {
                p.add(Shadow { offset: [0, 1], blur: 3, spread: 0, color: Color32::from_black_alpha(45) }.as_shape(part, 7.0));
            }
            p.rect_filled(part, 7.0, colors().pick);
        }
        p.galley_with_override_text_color(part.center() - text.size() / 2.0, text, if on || r.hovered() { colors().text } else { colors().dim });
        named(&r, &full(name), Some(on));
        focus_ring(ui, &r, 7);
        if r.clicked() {
            *now = *value;
        }
    }
}

/// How wide each one of several texts gets, and in which size they fit. Equal
/// parts look calm. Where a language has one long word, that one gets more room,
/// and only then all letters get really small.
fn shares(room: f32, layout: impl Fn(f32) -> Vec<Arc<egui::Galley>>) -> (Vec<Arc<egui::Galley>>, Vec<f32>) {
    const AROUND: f32 = 8.0;
    let mut best = Default::default();
    for (size, equal) in [(12.5, true), (11.5, true), (12.5, false), (11.5, false), (10.5, false)] {
        let texts = layout(size);
        let count = texts.len() as f32;
        let spare = (room - texts.iter().map(|g| g.size().x).sum::<f32>()) / count;
        let widths: Vec<f32> = texts.iter().map(|g| if equal { room / count } else { g.size().x + spare }).collect();
        let fits = texts.iter().zip(&widths).all(|(g, w)| g.size().x + AROUND <= *w);
        best = (texts, widths);
        if fits {
            break;
        }
    }
    best
}

/// Only the switch, for places that show its name themselves.
pub fn toggle(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(34.0, 24.0), Sense::click());
    if r.clicked() {
        *on = !*on;
    }
    knob(ui, Rect::from_center_size(rect.center(), vec2(32.0, 19.0)), &r, *on);
    named(&r, name, Some(*on));
    focus_ring(ui, &r, 8);
    r
}

/// The same at a place. `area` takes the clicks, and `body` is the switch.
pub fn toggle_at(ui: &Ui, area: Rect, body: Rect, id: egui::Id, on: bool, ready: bool, name: &str) -> Response {
    let r = ui.interact(area, id, if ready { Sense::click() } else { Sense::hover() });
    knob(ui, body, &r, on);
    if !ready {
        ui.painter().rect_filled(body, body.height() / 2.0, colors().panel.gamma_multiply(0.5));
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ready, on, name));
    focus_ring(ui, &r, 7);
    r
}

fn knob(ui: &Ui, body: Rect, r: &Response, on: bool) {
    let k = ui.ctx().animate_bool(r.id, on);
    let (p, round) = (ui.painter(), body.height() / 2.0);
    p.rect_filled(body, round, mix(colors().track, colors().accent, k));
    p.circle(pos2(body.left() + round + (body.width() - body.height()) * k, body.center().y), round - 2.0, Color32::WHITE, Stroke::new(1.0, Color32::from_black_alpha(30)));
}

/// A name with an on-off switch at the right. Returns true when it changed.
pub fn switch(ui: &mut Ui, on: &mut bool, text: &str) -> bool {
    let g = ui.painter().layout(text.into(), FontId::proportional(12.5), colors().text, ui.available_width() - 44.0);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), (g.size().y + 6.0).max(24.0)), Sense::click());
    if r.clicked() {
        *on = !*on;
    }
    ui.painter().galley(rect.left_center() - vec2(0.0, g.size().y / 2.0), g, colors().text);
    knob(ui, Rect::from_center_size(rect.right_center() - vec2(17.0, 0.0), vec2(32.0, 19.0)), &r, *on);
    named(&r, text, Some(*on));
    focus_ring(ui, &r, 7);
    r.clicked()
}

/// What stands behind a number.
#[derive(Clone, Copy)]
pub enum Sign {
    None,
    Percent,
    Times,
    Seconds,
    Milliseconds,
}

/// How a number shows and is typed.
#[derive(Clone, Copy)]
pub struct Unit {
    /// Shown for each one of the value.
    pub by: f32,
    pub digits: usize,
    pub sign: Sign,
    /// What stands there for zero.
    pub zero: Option<&'static str>,
}

pub const PIXELS: Unit = Unit { by: 1.0, digits: 0, sign: Sign::None, zero: None };
pub const PERCENT: Unit = Unit { by: 100.0, digits: 0, sign: Sign::Percent, zero: None };
pub const TIMES: Unit = Unit { by: 1.0, digits: 1, sign: Sign::Times, zero: None };
pub const SECONDS: Unit = Unit { by: 1.0, digits: 1, sign: Sign::Seconds, zero: None };
pub const MILLISECONDS: Unit = Unit { by: 1.0, digits: 0, sign: Sign::Milliseconds, zero: None };

impl Unit {
    /// As exact as it shows.
    fn round(&self, v: f32) -> f32 {
        let fine = self.by * 10f32.powi(self.digits as i32);
        (v * fine).round() / fine
    }

    pub fn say(&self, v: f32) -> String {
        match self.zero {
            Some(zero) if self.round(v) == 0.0 => zero.into(),
            _ => {
                let n = numbers();
                let sign = match self.sign {
                    Sign::None => "",
                    Sign::Percent => n.percent,
                    Sign::Times => "×",
                    Sign::Seconds => n.seconds,
                    Sign::Milliseconds => n.milliseconds,
                };
                // Adding zero turns -0 into 0.
                n.number(f64::from(self.round(v) * self.by + 0.0), self.digits) + sign
            }
        }
    }

    /// What someone typed. A comma is as good as a point.
    fn read(&self, text: &str) -> Option<f64> {
        let text = text.replace(',', ".").replace('−', "-");
        let number: String = text.chars().filter(|c| c.is_ascii_digit() || "-.".contains(*c)).collect();
        number.parse::<f64>().ok().map(|v| v / f64::from(self.by))
    }
}

/// The line and the knob of a slider in `rect`. Returns whether someone moved it.
pub fn rail(ui: &Ui, rect: Rect, id: egui::Id, name: &str, value: &mut f32, range: &RangeInclusive<f32>) -> bool {
    const KNOB: f32 = 7.0;
    let r = ui.interact(rect, id, Sense::click_and_drag());
    let way = rect.x_range().shrink(KNOB);
    let part = |v: f32| ((v - range.start()) / (range.end() - range.start())).clamp(0.0, 1.0);
    let before = *value;
    if let Some(at) = r.interact_pointer_pos() {
        *value = egui::remap_clamp(at.x, way, range.clone());
    }
    let x = way.min + way.span() * part(*value);
    let line = Rect::from_x_y_ranges(rect.x_range().shrink(2.0), rect.center().y - 2.0..=rect.center().y + 2.0);
    let p = ui.painter();
    p.rect_filled(line, 2.0, colors().track);
    p.rect_filled(line.with_max_x(x), 2.0, colors().accent);
    let knob = pos2(x, rect.center().y);
    if r.hovered() || r.dragged() || r.has_focus() {
        p.circle_filled(knob, KNOB + 4.0, colors().accent.gamma_multiply(0.22));
    }
    p.circle(knob, KNOB, Color32::WHITE, Stroke::new(1.0, Color32::from_black_alpha(36)));
    let ready = r.enabled();
    r.widget_info(|| egui::WidgetInfo::slider(ready, f64::from(*value), name));
    *value != before
}

/// A name, a slider, and its value, which can also be typed. `mixed` stands
/// there instead if several things have different values.
pub fn slider(ui: &mut Ui, text: &str, value: &mut f32, range: RangeInclusive<f32>, unit: Unit, mixed: Option<&str>) {
    slider_called(ui, text, text, value, range, unit, mixed);
}

/// The same if there are several with this text. `full` is what a screen reader
/// says.
pub fn slider_called(ui: &mut Ui, text: &str, full: &str, value: &mut f32, range: RangeInclusive<f32>, unit: Unit, mixed: Option<&str>) {
    const NUMBER: f32 = 48.0;
    const GAP: f32 = 9.0;
    let name = ui.painter().layout_no_wrap(text.into(), FontId::proportional(12.5), colors().text);
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let left = name.size().x.max(74.0).min(rect.width() - NUMBER - 60.0) + GAP;
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(rect.left_center() - vec2(0.0, name.size().y / 2.0), name, colors().text);
    let middle = Rect::from_min_max(pos2(rect.left() + left, rect.top()), pos2(rect.right() - NUMBER - GAP, rect.bottom()));
    if rail(ui, middle, row.id.with("rail"), full, value, &range) {
        *value = unit.round(*value).clamp(*range.start(), *range.end());
    }
    let field = Rect::from_min_max(pos2(rect.right() - NUMBER, rect.top() + 1.0), pos2(rect.right(), rect.bottom() - 1.0));
    let mut v = *value;
    ui.scope_builder(egui::UiBuilder::new().max_rect(field).layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)), |ui| {
        number(ui, field.size(), &mut v, range.clone(), unit, mixed).labelled_by(row.id.with("rail"));
    });
    if v != *value {
        *value = unit.round(v).clamp(*range.start(), *range.end());
    }
}

/// A number that can be typed, or pulled to the left and right.
pub fn number(ui: &mut Ui, size: Vec2, value: &mut f32, range: RangeInclusive<f32>, unit: Unit, mixed: Option<&str>) -> Response {
    let s = ui.style_mut();
    s.spacing.button_padding = vec2(2.0, 0.0);
    s.spacing.interact_size = size;
    s.drag_value_text_style = TextStyle::Name("number".into());
    s.text_styles.insert(TextStyle::Name("number".into()), medium(11.5));
    for w in [&mut s.visuals.widgets.inactive, &mut s.visuals.widgets.hovered, &mut s.visuals.widgets.active] {
        (w.corner_radius, w.weak_bg_fill, w.bg_stroke) = (CornerRadius::same(6), colors().field, Stroke::new(1.0, colors().line));
    }
    s.visuals.widgets.hovered.bg_stroke.color = colors().dim;
    let speed = (range.end() - range.start()) / 200.0;
    let shown = |v: f64, _: RangeInclusive<usize>| mixed.map_or_else(|| unit.say(v as f32), Into::into);
    // Only what someone enters is held inside the range. Showing it changes nothing.
    ui.add(egui::DragValue::new(value).range(range).clamp_existing_to_range(false).speed(speed).min_size(size).update_while_editing(false).custom_formatter(shown).custom_parser(move |t| unit.read(t)))
}

/// Text whose digits are all equally wide, so that a running time stands still.
/// Starts at the left and stands in the middle of the height. Returns its width.
pub fn digits(p: &Painter, at: Pos2, text: &str, font: &FontId, color: Color32) -> f32 {
    let cell = p.fonts_mut(|f| ('0'..='9').map(|d| f.glyph_width(font, d)).fold(0.0, f32::max));
    let mut x = at.x;
    for d in text.chars() {
        let g = p.layout_no_wrap(d.into(), font.clone(), color);
        let width = if d.is_ascii_digit() { cell } else { g.size().x };
        p.galley(pos2(x + (width - g.size().x) / 2.0, at.y - g.size().y / 2.0), g, color);
        x += width;
    }
    x - at.x
}

/// Text in the first of these fonts that fits. If none does, it is cut off.
pub fn fitted(ui: &Ui, text: &str, fonts: &[FontId], color: Color32, room: f32) -> Arc<egui::Galley> {
    let mut all = fonts.iter().map(|f| cut_off(ui, text, f.clone(), color, room)).peekable();
    loop {
        match all.next() {
            Some(g) if !g.elided || all.peek().is_none() => return g,
            Some(_) => {}
            None => return cut_off(ui, text, FontId::proportional(12.0), color, room),
        }
    }
}

/// Text at a place, cut off with dots where the room ends.
pub fn cut_off(ui: &Ui, text: &str, font: FontId, color: Color32, room: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    job.halign = Align::LEFT;
    ui.painter().layout_job(job)
}

/// A round box that goes from one colour in the top left corner to another one in
/// the bottom right corner, like the background of a video.
pub fn gradient(p: &Painter, r: Rect, corner: f32, (first, last): (swoomo_project::Color, swoomo_project::Color)) {
    const STEPS: u32 = 7;
    let [first, last] = [first, last].map(|c| Color32::from_rgb(c[0], c[1], c[2]));
    let color = |at: Pos2| { let k = (at - r.min) / r.size(); mix(first, last, ((k.x + k.y) / 2.0).clamp(0.0, 1.0)) };
    // Half a pixel to each side is soft, or its corners would look like stairs.
    let soft = 0.5 / p.pixels_per_point();
    let corner = corner.min(r.width() / 2.0).min(r.height() / 2.0).max(soft);
    let inner = r.shrink(corner);
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.center(), color(r.center()));
    for (quarter, middle) in [inner.right_bottom(), inner.left_bottom(), inner.left_top(), inner.right_top()].into_iter().enumerate() {
        for i in 0..=STEPS {
            let way = Vec2::angled((quarter as f32 + i as f32 / STEPS as f32) * std::f32::consts::FRAC_PI_2);
            let at = middle + way * (corner - soft);
            m.colored_vertex(at, color(at));
            m.colored_vertex(middle + way * (corner + soft), Color32::TRANSPARENT);
        }
    }
    let around = 4 * (STEPS + 1);
    for i in 0..around {
        let (a, b) = (1 + 2 * i, 1 + 2 * ((i + 1) % around));
        m.add_triangle(0, a, b);
        m.add_triangle(a, a + 1, b);
        m.add_triangle(b, a + 1, b + 1);
    }
    p.add(m);
}

/// Letters that can be read on this background: light ones, or dark ones.
pub fn on_background((first, last): (swoomo_project::Color, swoomo_project::Color)) -> swoomo_project::Color {
    let light: f32 = [first, last].iter().map(|c| f32::from(c[0]) * 0.3 + f32::from(c[1]) * 0.59 + f32::from(c[2]) * 0.11).sum();
    if light / 2.0 > 170.0 { [28, 29, 37] } else { [255; 3] }
}

/// What someone can do now, at the lower end of the picture. In a small window it
/// can take several lines.
pub fn advice(p: &Painter, picture: Rect, text: &str) {
    let mut job = egui::text::LayoutJob::simple(text.into(), medium(12.0), Color32::WHITE, picture.width() - 34.0);
    job.halign = Align::Center;
    let g = p.layout_job(job);
    let r = Align2::CENTER_BOTTOM.anchor_size(picture.center_bottom() - vec2(0.0, 10.0), g.size() + vec2(14.0, 6.0));
    p.rect_filled(r, 6.0, ON_PICTURE);
    p.galley(r.center() - g.rect.center().to_vec2(), g, Color32::WHITE);
}

/// Beside a picture that does not fill its place.
pub const BESIDE_PICTURE: Color32 = Color32::from_rgb(8, 9, 10);

/// What records, and the button that ends it.
pub const STOP: Color32 = rgb(0xe5484d);

/// Behind white letters on any picture.
pub const ON_PICTURE: Color32 = Color32::from_rgba_unmultiplied_const(14, 14, 20, 200);

/// A dark sign with white text, on a picture or a segment.
pub fn sign(p: &Painter, at: Pos2, anchor: Align2, text: &str, size: f32) -> Rect {
    let g = p.layout_no_wrap(text.into(), medium(size), Color32::WHITE);
    let r = anchor.anchor_size(at, g.size() + vec2(14.0, 6.0));
    p.rect_filled(r, 6.0, ON_PICTURE);
    p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is pulled ends up where the mouse let go, also if a busy computer
    /// hears of the last movement and of letting go at the same time.
    #[test]
    fn u1_the_last_movement_counts() {
        let ctx = egui::Context::default();
        let mut at = pos2(50.0, 50.0);
        let mut show = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0))), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let r = ui.interact(Rect::from_center_size(at, Vec2::splat(20.0)), egui::Id::unique("thing"), Sense::drag());
                if let Some(p) = pulled(&r, at) {
                    at = p;
                }
            });
            out.textures_delta.clear();
            at
        };
        let to = |x: f32, y: f32| egui::Event::PointerMoved(pos2(x, y));
        let button = |x: f32, y: f32, pressed| egui::Event::PointerButton { pos: pos2(x, y), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        show(vec![to(53.0, 52.0)]);
        assert_eq!(show(vec![button(53.0, 52.0, true)]), pos2(50.0, 50.0), "a press alone changes nothing");
        assert_eq!(show(vec![to(103.0, 82.0)]), pos2(100.0, 80.0));
        assert_eq!(show(vec![to(203.0, 152.0), button(203.0, 152.0, false)]), pos2(200.0, 150.0));
        assert_eq!(show(vec![to(303.0, 252.0)]), pos2(200.0, 150.0), "it was let go");
        // A click.
        show(vec![to(200.0, 150.0)]);
        show(vec![button(200.0, 150.0, true)]);
        assert_eq!(show(vec![button(200.0, 150.0, false)]), pos2(200.0, 150.0));
    }

    /// U1. Tab goes to it, and then the arrow keys move it.
    #[test]
    fn u1_arrow_keys_move_what_has_the_focus() {
        let ctx = egui::Context::default();
        let mut at = [pos2(50.0, 50.0), pos2(150.0, 50.0)];
        let mut show = |key: egui::Key, modifiers: egui::Modifiers| {
            // Pressed and let go, and one more picture, as egui moves the focus then.
            for events in [vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }], vec![egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }], vec![]] {
                let events = [vec![egui::Event::ModifiersChanged(modifiers)], events].concat();
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0))), events, ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    let thing = |ui: &Ui, n: usize, at: Pos2| ui.interact(Rect::from_center_size(at, Vec2::splat(20.0)), egui::Id::unique(("thing", n)), Sense::drag());
                    let (free, flat) = (thing(ui, 0, at[0]), thing(ui, 1, at[1]));
                    if let Some(p) = pulled(&free, at[0]) {
                        at[0] = p;
                    }
                    if let Some(x) = pulled_along(&flat, at[1].x) {
                        at[1].x = x;
                    }
                });
                out.textures_delta.clear();
            }
            (at, steered(&ctx).map(|s| s.1))
        };
        use egui::{Key, Modifiers};
        let no = Modifiers::NONE;
        assert_eq!(show(Key::ArrowRight, no), ([pos2(50.0, 50.0), pos2(150.0, 50.0)], None), "nothing has the focus");
        assert_eq!(show(Key::Tab, no).1, Some(false));
        assert_eq!(show(Key::ArrowRight, no).0[0], pos2(58.0, 50.0));
        assert_eq!(show(Key::ArrowUp, no).0[0], pos2(58.0, 42.0));
        assert_eq!(show(Key::ArrowLeft, Modifiers::ALT).0[0], pos2(57.0, 42.0));
        assert_eq!(show(Key::ArrowDown, Modifiers::SHIFT).0, [pos2(57.0, 42.0), pos2(150.0, 50.0)], "that key is for something else");
        assert_eq!(show(Key::Tab, no).1, Some(true));
        show(Key::ArrowDown, no);
        assert_eq!(show(Key::ArrowLeft, no), ([pos2(57.0, 42.0), pos2(142.0, 50.0)], Some(true)));
    }

    #[test]
    fn e17_a_key_belongs_to_its_click() {
        let ctx = egui::Context::default();
        let held = |mut events: Vec<egui::Event>, after: egui::Modifiers| {
            let mut held = egui::Modifiers::NONE;
            events.push(egui::Event::ModifiersChanged(after));
            let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| held = keys_held(ui.ctx()));
            out.textures_delta.clear();
            held
        };
        let click = |pressed, modifiers| egui::Event::PointerButton { pos: pos2(9.0, 9.0), button: egui::PointerButton::Primary, pressed, modifiers };
        let (no, ctrl) = (egui::Modifiers::NONE, egui::Modifiers::COMMAND);
        assert_eq!(held(vec![click(true, ctrl), click(false, ctrl)], no), ctrl, "Ctrl is up again already");
        assert_eq!(held(vec![click(true, no), click(false, no)], ctrl), no, "Ctrl came after the click");
        assert_eq!(held(vec![], ctrl), ctrl);
    }

    /// Otherwise there would be boxes in place of letters, but only on computers
    /// that have no font of their own for them.
    #[test]
    fn u5_our_fonts_have_every_letter_of_our_texts() {
        let files = [include_str!("words/mod.rs"), include_str!("words/bar.rs"), include_str!("words/editor.rs"), include_str!("words/projects.rs"), include_str!("words/settings.rs"), include_str!("words/german.rs"), include_str!("words/french.rs"), include_str!("words/italian.rs"), include_str!("words/russian.rs"), include_str!("words/chinese.rs")];
        let lines = files.iter().flat_map(|f| f.lines()).filter(|l| !l.trim_start().starts_with("//"));
        let mut all: Vec<char> = lines.flat_map(str::chars).filter(|c| !c.is_ascii()).chain(['\u{a0}', '\u{202f}']).collect();
        all.sort_unstable();
        all.dedup();
        assert!(all.len() > 600, "{}", all.len());
        for font in [FontId::proportional(13.0), medium(13.0), strong(13.0)] {
            let missing: String = measured(|p| p.fonts_mut(|f| all.iter().filter(|c| !f.has_glyph(&font, **c)).collect()));
            assert_eq!(missing, "", "run scripts/chinese-font.py");
        }
    }

    /// How well a colour can be read on another one, from 1 to 21.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let one = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * one(c.r()) + 0.7152 * one(c.g()) + 0.0722 * one(c.b())
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn u2_all_text_can_be_read_in_both_themes() {
        for (name, c) in [("dark", &DARK), ("light", &LIGHT)] {
            let grounds = [("ground", c.ground), ("panel", c.panel), ("raised", c.raised), ("hover", c.hover), ("field", c.field), ("pick", c.pick), ("row", c.row)];
            let mut texts = vec![];
            for (g, ground) in grounds {
                texts.push((format!("text on {g}"), c.text, ground));
                texts.push((format!("dim on {g}"), c.dim, ground));
            }
            for (g, ground) in &grounds[1..3] {
                texts.extend([("red", c.red), ("green", c.green), ("yellow", c.yellow)].map(|t| (format!("{} on {g}", t.0), t.1, *ground)));
            }
            texts.push(("accent on panel".into(), c.accent, c.panel));
            texts.push(("on accent".into(), c.on_accent, c.accent));
            texts.extend([(c.lit, "lit"), (mix(c.ground, c.accent, 0.11), "lit ground")].map(|g| (format!("on {}", g.1), c.on_lit, g.0)));
            texts.push(("text on a clip".into(), c.text, c.clip));
            for (n, row) in [("zoom", c.zoom), ("notes", c.notes), ("items", c.items), ("keys", c.keys), ("camera", c.camera), ("microphone", c.microphone), ("sound", c.sound), ("music", c.music)] {
                texts.push((format!("text on {n}"), c.text, c.bar(row).0));
                // An icon is no text: 3 is enough for it.
                assert!(contrast(row, c.panel) >= 3.0, "{name}: the icon of {n} has {:.2}", contrast(row, c.panel));
            }
            for (what, a, b) in texts {
                assert!(contrast(a, b) >= 4.5, "{name}: {what} has {:.2}", contrast(a, b));
            }
        }
    }

    #[test]
    fn u1_numbers_show_and_can_be_typed() {
        let off = Unit { zero: Some("Off"), ..PERCENT };
        assert_eq!([PERCENT.say(0.5), PIXELS.say(59.6), TIMES.say(1.84), SECONDS.say(3.0), off.say(0.001), off.say(0.25)], ["50%", "60", "1.8×", "3.0 s", "Off", "25%"]);
        assert_eq!(MILLISECONDS.say(-0.2), "0 ms");
        assert_eq!((PERCENT.read("50 %"), PERCENT.read("7"), TIMES.read("1,5×"), SECONDS.read("abc")), (Some(0.5), Some(0.07), Some(1.5), None));
        assert_eq!((PERCENT.round(0.504), TIMES.round(1.849)), (0.5, 1.8));
    }
}

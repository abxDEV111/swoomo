//! The recording bar, and the small bar that takes its place while recording.
//! They draw and say what was pressed. `App` decides what that does.

use crate::settings::Source;
use crate::theme::{ACCENT, BG, DIM, GREEN, HOVER, Icon, LINE, PANEL, RAISED, RED, TEXT, YELLOW, focus_ring, icon, named, strong};
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

pub const HEIGHT: f32 = 52.0;
pub const SIZE: Vec2 = vec2(1004.0, HEIGHT);
pub const SMALL: Vec2 = vec2(430.0, HEIGHT);
/// See-through room around the bar, for its shadow.
pub const MARGIN: f32 = 26.0;
/// The same above it, where hints show.
pub const TOP: f32 = 44.0;
/// Every button is this high.
const BUTTON: f32 = 36.0;

pub fn size(small: bool) -> Vec2 {
    if small { SMALL } else { SIZE }
}

/// The window around a bar, and the bar's place in it.
pub fn window(size: Vec2) -> (Vec2, Rect) {
    (size + vec2(2.0 * MARGIN, TOP + MARGIN), Rect::from_min_size(pos2(MARGIN, TOP), size))
}

/// What can open above the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    /// Which window or screen, from a list.
    Source,
    Microphones,
    Cameras,
    Countdown,
    Recent,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Source(Source),
    Microphone,
    Camera,
    System,
    Open(Panel),
    Record,
    Quit,
    /// The handle is being pulled.
    Move,
    /// Back to the usual place.
    Home,
    Pause,
    Stop,
    Cancel,
    /// Asks first.
    Delete,
    DeleteForGood,
    Keep,
}

/// What happened, and where on the bar.
#[derive(Default)]
pub struct Out {
    pub press: Option<(Press, Rect)>,
    /// The name of a button without words, once the pointer rests on it.
    pub hint: Option<(&'static str, Rect)>,
}

pub struct Bar<'a> {
    pub source: Source,
    /// What was picked: a window's app, the size of an area, or a screen.
    pub picked: Option<&'a str>,
    /// The levels, or `None` when switched off.
    pub microphone: Option<f32>,
    pub system: Option<f32>,
    pub camera: bool,
    /// In seconds.
    pub countdown: u32,
    pub open: Option<Panel>,
    /// The shortcut that starts and stops, if it works here.
    pub keys: Option<&'a str>,
}

/// The dark body with its edge and shadow.
fn body(ui: &Ui, r: Rect) {
    let p = ui.painter();
    p.add(ui.visuals().window_shadow.as_shape(r, 16));
    p.rect(r, 16.0, PANEL, Stroke::new(1.0, LINE), StrokeKind::Inside);
}

/// A hint above the bar, near `x`. Returns its place.
pub fn pill(ui: &Ui, bar: Rect, x: f32, text: &str, color: Color32) -> Rect {
    let room = bar.expand2(vec2(MARGIN - 6.0, 0.0));
    let text = egui::WidgetText::from(egui::RichText::new(text).font(FontId::proportional(12.0)).color(color));
    let g = text.into_galley(ui, Some(egui::TextWrapMode::Truncate), room.width() - 20.0, egui::TextStyle::Body);
    let size = g.size() + vec2(20.0, 11.0);
    let x = x.clamp(room.left() + size.x / 2.0, room.right() - size.x / 2.0);
    let r = Rect::from_center_size(pos2(x, bar.top() - 8.0 - size.y / 2.0), size);
    let p = ui.painter();
    p.rect(r, 8.0, RAISED, Stroke::new(1.0, LINE), StrokeKind::Inside);
    p.galley(r.center() - g.size() / 2.0, g, color);
    r
}

/// Places buttons from left to right.
struct Row<'a> {
    ui: &'a mut Ui,
    x: f32,
    middle: f32,
    out: Out,
}

impl<'a> Row<'a> {
    fn new(ui: &'a mut Ui, r: Rect) -> Self {
        Self { x: r.left() + 8.0, middle: r.center().y, ui, out: Out::default() }
    }

    fn next(&mut self, width: f32) -> Rect {
        let r = Rect::from_min_size(pos2(self.x, self.middle - BUTTON / 2.0), vec2(width, BUTTON));
        self.x += width;
        r
    }

    fn line(&mut self) {
        let x = self.x + 6.0;
        self.ui.painter().vline(x, self.middle - 11.0..=self.middle + 11.0, Stroke::new(1.0, LINE));
        self.x += 12.0;
    }

    /// A flat button. Returns its place and the colour for what is on it.
    fn button(&mut self, r: Rect, name: &str, on: Option<bool>, press: Press) -> (Response, Color32) {
        let b = self.ui.interact(r, self.ui.scope_id().with(name), Sense::click());
        named(&b, name, on);
        let over = self.ui.ctx().animate_bool(b.id, b.hovered() || on == Some(true));
        let fill = if b.is_pointer_button_down_on() { LINE } else { HOVER };
        self.ui.painter().rect_filled(r, 9.0, fill.gamma_multiply(over));
        focus_ring(self.ui, &b, 9);
        if b.clicked() {
            self.out.press = Some((press, r));
        }
        (b, DIM.lerp_to_gamma(TEXT, over))
    }

    /// A button with only a picture on it, so its name shows as a hint.
    fn small(&mut self, i: Icon, hint: &'static str, open: Option<bool>, press: Press) {
        let r = self.next(BUTTON - 2.0);
        let (b, color) = self.button(r, hint, open, press);
        icon(self.ui.painter(), i, r.center(), 17.0, color);
        self.hint(&b, hint);
    }

    fn hint(&mut self, b: &Response, text: &'static str) {
        if b.hovered() || b.has_focus() {
            self.out.hint = Some((text, b.rect));
        }
    }

    fn grip(&mut self) {
        let r = self.next(18.0);
        let g = self.ui.interact(r, self.ui.scope_id().with("grip"), Sense::CLICK | Sense::DRAG);
        named(&g, "Move the bar", None);
        icon(self.ui.painter(), Icon::Grip, r.center(), 17.0, if g.hovered() || g.dragged() { TEXT } else { DIM.gamma_multiply(0.75) });
        // With slow pictures, a quick hand is off the handle again before egui
        // looks where the button went down.
        let gone = self.ui.input(|i| i.pointer.primary_pressed() && i.pointer.press_origin().is_some_and(|p| r.contains(p)) && !i.pointer.latest_pos().is_some_and(|p| r.contains(p)));
        if g.double_clicked() {
            self.out.press = Some((Press::Home, r));
        } else if g.drag_started() || gone {
            self.out.press = Some((Press::Move, r));
        }
        self.hint(&g, "Drag to move");
        g.on_hover_cursor(CursorIcon::Grab);
    }

    /// The one coloured button. Dark letters are easier to read on it.
    fn main(&mut self, r: Rect, name: &str, color: Color32, press: Press, keys: Option<&str>, mark: impl Fn(&Painter, Pos2)) {
        let b = self.ui.interact(r, self.ui.scope_id().with(name), Sense::click());
        named(&b, name, None);
        let over = self.ui.ctx().animate_bool(b.id, b.hovered());
        let fill = if b.is_pointer_button_down_on() { color.lerp_to_gamma(BG, 0.18) } else { color.lerp_to_gamma(Color32::WHITE, 0.16 * over) };
        let p = self.ui.painter();
        p.rect_filled(r, 10.0, fill);
        if b.has_focus() {
            p.rect_stroke(r.shrink(2.0), 8.0, Stroke::new(2.0, BG), StrokeKind::Inside);
        }
        let text = p.layout_no_wrap(name.into(), strong(13.5), BG);
        let cap = keys.map(|k| p.layout_no_wrap(k.into(), strong(10.5), BG));
        let width = 17.0 + text.size().x + cap.as_ref().map_or(0.0, |c| c.size().x + 20.0);
        let mut x = r.center().x - width / 2.0;
        mark(p, pos2(x + 5.0, r.center().y));
        x += 17.0;
        p.galley(pos2(x, r.center().y - text.size().y / 2.0), text.clone(), BG);
        if let Some(c) = cap {
            let back = Rect::from_min_size(pos2(x + text.size().x + 9.0, r.center().y - 10.0), vec2(c.size().x + 11.0, 20.0));
            p.rect_filled(back, 5.0, Color32::from_white_alpha(62));
            p.galley(back.center() - c.size() / 2.0, c, BG);
        }
        if b.clicked() {
            self.out.press = Some((press, r));
        }
    }

    /// Microphone or computer sound: picture, name and live level.
    fn sound(&mut self, r: Rect, i: Icon, name: &str, off: &str, level: Option<f32>, press: Press) {
        self.switch(r, i, name, if level.is_some() { name } else { off }, level.is_some(), press);
        if let Some(l) = level {
            bars(self.ui.painter(), pos2(r.right() - 20.0, r.center().y), l);
        }
    }

    /// Something that is recorded or not. The picture is crossed out when not.
    fn switch(&mut self, r: Rect, i: Icon, name: &str, text: &str, on: bool, press: Press) {
        let b = self.ui.interact(r, self.ui.scope_id().with(name), Sense::click());
        named(&b, name, Some(on));
        let over = self.ui.ctx().animate_bool(b.id, b.hovered());
        let fill = if b.is_pointer_button_down_on() { LINE } else { HOVER }.gamma_multiply(over);
        let p = self.ui.painter();
        p.rect_filled(r, 9.0, fill);
        let color = if on { TEXT } else { DIM };
        let c = pos2(r.left() + 18.0, r.center().y);
        icon(p, i, c, 17.0, color);
        if !on {
            let d = vec2(7.5, -7.5);
            let behind = PANEL.lerp_to_gamma(HOVER, over);
            p.line_segment([c - d + vec2(1.4, 1.4), c + d + vec2(1.4, 1.4)], Stroke::new(2.6, behind));
            p.line_segment([c - d, c + d], Stroke::new(1.5, color));
        }
        p.text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.0), color);
        focus_ring(self.ui, &b, 9);
        if b.clicked() {
            self.out.press = Some((press, r));
        }
    }
}

/// How far the bars rise, up to 1. Quiet speech fills about half.
fn part(level: f32) -> f32 {
    ((20.0 * level.max(1e-6).log10() + 54.0) / 54.0).clamp(0.0, 1.0)
}

/// Levels with the same step look the same.
pub fn step(level: f32) -> u32 {
    (part(level) * 24.0).round() as u32
}

/// Five bars that rise with the sound.
fn bars(p: &Painter, c: Pos2, level: f32) {
    let part = part(level);
    let color = if level > 0.98 { RED } else if part > 0.88 { YELLOW } else { GREEN };
    for (i, share) in [0.45, 0.8, 1.0, 0.7, 0.4].into_iter().enumerate() {
        let h = 3.0 + 13.0 * part * share;
        let r = Rect::from_center_size(c + vec2((i as f32 - 2.0) * 4.5, 0.0), vec2(2.5, h));
        p.rect_filled(r, 1.25, if part > 0.04 { color } else { DIM.gamma_multiply(0.6) });
    }
}

/// Digits of the same width, so the time does not wobble.
fn time(p: &Painter, left: Pos2, seconds: f64, color: Color32) -> f32 {
    let mut x = left.x;
    for c in crate::tray::clock(seconds).chars() {
        let w = if c == ':' { 5.5 } else { 11.5 };
        p.text(pos2(x + w / 2.0, left.y), Align2::CENTER_CENTER, c, strong(18.0), color);
        x += w;
    }
    x
}

pub fn bar(ui: &mut Ui, r: Rect, b: &Bar) -> Out {
    body(ui, r);
    let mut row = Row::new(ui, r);
    // Made last, so that the keyboard reaches it last.
    let quit = row.next(26.0);
    row.grip();
    row.line();
    sources(&mut row, b);
    row.line();

    let open = |p: Panel| Some(b.open == Some(p));
    let r = row.next(94.0);
    row.sound(r, Icon::Microphone, "Mic", "Mic off", b.microphone, Press::Microphone);
    let r = row.next(24.0);
    let (more, color) = row.button(r, "Choose a microphone", open(Panel::Microphones), Press::Open(Panel::Microphones));
    icon(row.ui.painter(), Icon::Down, r.center(), 12.0, color);
    row.hint(&more, "Choose a microphone");
    row.x += 2.0;
    let r = row.next(80.0);
    row.switch(r, Icon::Camera, "Camera", if b.camera { "Cam" } else { "Cam off" }, b.camera, Press::Camera);
    let r = row.next(24.0);
    let (more, color) = row.button(r, "Choose a camera", open(Panel::Cameras), Press::Open(Panel::Cameras));
    icon(row.ui.painter(), Icon::Down, r.center(), 12.0, color);
    row.hint(&more, "Choose a camera");
    row.x += 2.0;
    let r = row.next(112.0);
    row.sound(r, Icon::Speaker, "Sound", "Sound off", b.system, Press::System);
    row.line();

    let r = row.next(56.0);
    let (timer, color) = row.button(r, "Countdown", open(Panel::Countdown), Press::Open(Panel::Countdown));
    icon(row.ui.painter(), Icon::Timer, pos2(r.left() + 17.0, r.center().y), 16.0, color);
    let text = if b.countdown == 0 { "Off".into() } else { format!("{}s", b.countdown) };
    row.ui.painter().text(pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.0), color);
    row.hint(&timer, "Countdown");
    row.small(Icon::Recent, "Recent recordings", open(Panel::Recent), Press::Open(Panel::Recent));
    row.small(Icon::Gear, "Settings", open(Panel::Settings), Press::Open(Panel::Settings));
    row.x += 6.0;

    let r = row.next(SIZE.x - 8.0 - (row.x - row_start(quit)));
    row.main(r, "Record", ACCENT, Press::Record, b.keys, |p, c| {
        p.circle_filled(c, 5.0, BG);
    });

    let (close, color) = row.button(quit, "Quit Swoomo", None, Press::Quit);
    icon(row.ui.painter(), Icon::Close, quit.center(), 14.0, color);
    row.hint(&close, "Quit Swoomo");
    row.out
}

/// The left edge of the bar, from its first button.
fn row_start(first: Rect) -> f32 {
    first.left() - 8.0
}

/// Three choices, of which one is on. That one is wider and names what was picked.
fn sources(row: &mut Row, b: &Bar) {
    const WIDER: f32 = 34.0;
    const AROUND: f32 = 36.0;
    let all = [(Source::Screen, Icon::Screen, "Screen", 84.0), (Source::Window, Icon::Window, "Window", 88.0), (Source::Area, Icon::Area, "Area", 72.0)];
    let track = row.next(all.iter().map(|a| a.3).sum::<f32>() + WIDER + 6.0);
    row.ui.painter().rect_filled(track, 11.0, BG);
    let mut x = track.left() + 3.0;
    let spots = all.map(|(s, _, _, w)| {
        let w = if s == b.source { w + WIDER } else { w };
        x += w;
        Rect::from_min_size(pos2(x - w, track.top() + 3.0), vec2(w, BUTTON - 6.0))
    });
    // The light part slides to the new choice.
    if let Some(n) = all.iter().position(|a| a.0 == b.source) {
        let id = row.ui.scope_id().with("source");
        let quick = row.ui.style().animation_time;
        let slide = |key: &str, v: f32| row.ui.ctx().animate_value_with_time(id.with(key), v - track.left(), quick) + track.left();
        let (left, right) = (slide("left", spots[n].left()), slide("right", spots[n].right()));
        row.ui.painter().rect(Rect::from_x_y_ranges(left..=right, spots[n].y_range()), 8.0, HOVER, Stroke::new(1.0, Color32::from_white_alpha(18)), StrokeKind::Inside);
    }
    for ((source, i, name, _), r) in all.into_iter().zip(spots) {
        let on = source == b.source;
        let b2 = row.ui.interact(r, row.ui.scope_id().with(name), Sense::click());
        named(&b2, name, Some(on));
        let over = row.ui.ctx().animate_bool(b2.id, b2.hovered() && !on);
        row.ui.painter().rect_filled(r, 8.0, RAISED.gamma_multiply(over));
        let color = if on { TEXT } else { DIM.lerp_to_gamma(TEXT, over) };
        let text = if on { b.picked.unwrap_or(name) } else { name };
        let text = egui::WidgetText::from(egui::RichText::new(text).font(FontId::proportional(13.0)).color(color));
        let g = text.into_galley(row.ui, Some(egui::TextWrapMode::Truncate), r.width() - AROUND, egui::TextStyle::Body);
        let left = r.center().x - (g.size().x + 23.0) / 2.0;
        icon(row.ui.painter(), i, pos2(left + 8.0, r.center().y), 16.0, color);
        row.ui.painter().galley(pos2(left + 23.0, r.center().y - g.size().y / 2.0), g, color);
        focus_ring(row.ui, &b2, 8);
        if b2.clicked() {
            row.out.press = Some((Press::Source(source), r));
        }
    }
}

/// What the small bar shows.
pub enum Now<'a> {
    Opening(&'a str),
    /// Seconds left, seconds in all, and how to stop later.
    Countdown(f32, f32, &'a str),
    Recording {
        seconds: f64,
        paused: bool,
        microphone: Option<f32>,
        system: Option<f32>,
        camera: Option<bool>,
        /// Asks whether to delete it.
        sure: bool,
    },
    Saving,
}

pub fn small(ui: &mut Ui, r: Rect, now: &Now) -> Out {
    body(ui, r);
    let mut row = Row::new(ui, r);
    row.grip();
    let y = r.center().y;
    let button = |right: f32, w: f32| Rect::from_min_size(pos2(r.right() - 8.0 - right - w, y - BUTTON / 2.0), vec2(w, BUTTON));
    match *now {
        Now::Opening(text) => {
            waiting(&mut row, text);
            cancel(&mut row, button(0.0, 70.0));
        }
        Now::Saving => waiting(&mut row, "Saving…"),
        Now::Countdown(left, all, how) => {
            let c = pos2(row.x + 24.0, y);
            let p = row.ui.painter();
            p.circle_stroke(c, 16.0, Stroke::new(3.0, RAISED));
            let part = (left / all.max(0.1)).clamp(0.0, 1.0);
            let arc = (0..=40).map(|n| c + Vec2::angled(-std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * part * n as f32 / 40.0) * 16.0);
            p.add(egui::Shape::line(arc.collect(), Stroke::new(3.0, ACCENT)));
            p.text(c, Align2::CENTER_CENTER, (left.ceil() as u32).max(1), strong(15.0), TEXT);
            p.text(pos2(c.x + 28.0, y - 8.5), Align2::LEFT_CENTER, "Get ready", strong(13.5), TEXT);
            p.text(pos2(c.x + 28.0, y + 8.5), Align2::LEFT_CENTER, how, FontId::proportional(11.5), DIM);
            cancel(&mut row, button(0.0, 70.0));
        }
        Now::Recording { sure: true, .. } => {
            row.ui.painter().text(pos2(row.x + 10.0, y), Align2::LEFT_CENTER, "Delete this recording?", strong(13.5), TEXT);
            row.main(button(0.0, 86.0), "Delete", RED, Press::DeleteForGood, None, |p, c| icon(p, Icon::Bin, c, 15.0, BG));
            let r = button(92.0, 60.0);
            let (_, color) = row.button(r, "Keep", None, Press::Keep);
            row.ui.painter().text(r.center(), Align2::CENTER_CENTER, "Keep", FontId::proportional(13.0), color.lerp_to_gamma(TEXT, 0.7));
        }
        Now::Recording { seconds, paused, microphone, system, camera, .. } => {
            let c = pos2(row.x + 14.0, y);
            let p = row.ui.painter();
            if paused {
                icon(p, Icon::Pause, c, 14.0, YELLOW);
            } else {
                // Breathes once every two seconds.
                let still = row.ui.style().animation_time == 0.0;
                let t = if still { 0.0 } else { (row.ui.input(|i| i.time) * std::f64::consts::PI).sin() as f32 };
                p.circle_filled(c, 8.5, RED.gamma_multiply(0.16 + 0.12 * t));
                p.circle_filled(c, 5.0, RED);
            }
            let end = time(p, pos2(c.x + 15.0, y), seconds, if paused { YELLOW } else { TEXT });
            row.x = end.max(c.x + 78.0) + 6.0;
            row.line();
            for (i, level) in [(Icon::Microphone, microphone), (Icon::Speaker, system)] {
                if let Some(l) = level {
                    icon(row.ui.painter(), i, pos2(row.x + 12.0, y), 14.0, DIM);
                    bars(row.ui.painter(), pos2(row.x + 34.0, y), l);
                    row.x += 50.0;
                }
            }
            if let Some(works) = camera {
                icon(row.ui.painter(), Icon::Camera, pos2(row.x + 11.0, y), 14.0, if works { DIM } else { RED });
            }
            row.x = r.right() - 8.0 - 80.0 - 6.0 - 2.0 * (BUTTON - 2.0);
            let (i, hint) = if paused { (Icon::Play, "Resume") } else { (Icon::Pause, "Pause") };
            row.small(i, hint, None, Press::Pause);
            row.small(Icon::Bin, "Delete this recording", None, Press::Delete);
            row.main(button(0.0, 80.0), "Stop", RED, Press::Stop, None, |p, c| icon(p, Icon::Stop, c, 16.0, BG));
        }
    }
    row.out
}

fn waiting(row: &mut Row, text: &str) {
    let c = pos2(row.x + 20.0, row.middle);
    let turn = (row.ui.input(|i| i.time) * 5.0 % std::f64::consts::TAU) as f32;
    let arc = (0..=24).map(|n| c + Vec2::angled(turn + 4.2 * n as f32 / 24.0) * 8.0);
    let p = row.ui.painter();
    p.circle_stroke(c, 8.0, Stroke::new(2.2, RAISED));
    p.add(egui::Shape::line(arc.collect(), Stroke::new(2.2, ACCENT)));
    p.text(pos2(c.x + 21.0, row.middle), Align2::LEFT_CENTER, text, FontId::proportional(13.0), TEXT);
    row.ui.ctx().request_repaint();
}

fn cancel(row: &mut Row, r: Rect) {
    let (_, color) = row.button(r, "Cancel", None, Press::Cancel);
    row.ui.painter().text(r.center(), Align2::CENTER_CENTER, "Cancel", FontId::proportional(13.0), color.lerp_to_gamma(TEXT, 0.7));
}

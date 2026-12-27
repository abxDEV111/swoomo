//! The recording bar, and the small bar that takes its place while recording.
//! They draw and say what was pressed. `App` decides what that does.

use crate::settings::Source;
use crate::icons::{Icon, icon};
use crate::theme::{colors, cut_off, focus_ring, measured, named, strong};
use crate::words::{self, Words, bar as w};
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::sync::OnceLock;

pub const HEIGHT: f32 = 52.0;
/// See-through room around the bar, for its shadow.
pub const MARGIN: f32 = 26.0;
/// The same above it, where hints show.
pub const TOP: f32 = 44.0;
/// Every button is this high.
const BUTTON: f32 = 36.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Full,
    /// Icons without names, for small screens.
    Narrow,
    /// From the countdown to the end of a recording.
    Small,
}

/// U5. How wide the parts with words are. The approved look is made for English.
/// Where another language has longer words, their parts grow, and the bar too.
struct Widths {
    sources: [f32; 3],
    microphone: f32,
    camera: f32,
    sound: f32,
    /// With names, and with icons alone.
    countdown: [f32; 2],
    record: [f32; 2],
    cancel: f32,
    keep: f32,
    delete: f32,
    stop: f32,
    /// The whole small bar.
    small: f32,
}

/// What one of three choices needs around its name.
const AROUND: f32 = 36.0;
/// How much wider the chosen one is.
const WIDER: f32 = 34.0;
/// Where the texts of the small bar begin.
const WAITING: f32 = 67.0;
const COUNTING: f32 = 78.0;
const ASKING: f32 = 36.0;

impl Widths {
    fn of(words: &Words) -> Self {
        let (w, usual) = (&words.bar, crate::settings::Settings::default());
        measured(|p| {
            let wide = |text: &str, font: FontId| p.layout_no_wrap(text.into(), font, Color32::WHITE).size().x.ceil();
            let plain = |text: &str| wide(text, FontId::proportional(13.0));
            let main = |text: &str| 17.0 + wide(text, strong(13.5));
            let level = |on: &str, off: &str| 32.0 + (plain(on) + 37.0).max(plain(off) + 8.0);
            let seconds = [(w.seconds)(10), w.none.into()].iter().map(|t| plain(t)).fold(0.0, f32::max);
            let keys = 20.0 + wide(&words.numbers.keys(&usual.toggle_key), strong(10.5));
            let (cancel, keep) = (70f32.max(plain(w.cancel) + 22.0), 60f32.max(plain(w.keep) + 22.0));
            let (delete, stop) = (86f32.max(main(w.delete) + 22.0), 80f32.max(main(w.stop) + 22.0));
            // The end of each text, and what stands at the right of it.
            let video = (w.opening_video)(&words.numbers.percent(1.0));
            let waiting = WAITING + [w.opening, w.may_ask, w.saving, &video].into_iter().map(plain).fold(0.0, f32::max);
            let with_keys = (w.hides_keys)(&words.numbers.keys(&usual.toggle_key));
            let how = [w.press_stop, w.hides, &with_keys].into_iter().map(|t| wide(t, FontId::proportional(11.5)));
            let counting = COUNTING + how.fold(wide(w.get_ready, strong(13.5)), f32::max);
            let asking = ASKING + wide(w.delete_question, strong(13.5));
            let small = [waiting.max(counting) + 12.0 + cancel + 8.0, asking + 12.0 + keep + 6.0 + delete + 8.0, 350.0 + stop, 430.0];
            Self {
                sources: [84f32.max(plain(w.screen) + AROUND + 1.0), 88f32.max(plain(w.window) + AROUND + 1.0), 72f32.max(plain(w.area) + AROUND + 1.0)],
                microphone: 94f32.max(level(w.mic, w.mic_off)),
                camera: 80f32.max(31.0 + plain(w.cam).max(plain(w.cam_off))),
                sound: 112f32.max(level(w.sound, w.sound_off)),
                countdown: [56f32.max(34.0 + seconds), 52f32.max(31.0 + seconds)],
                record: [156f32.max(main(w.record) + keys + 14.0), 92f32.max(main(w.record) + 18.0)],
                cancel,
                keep,
                delete,
                stop,
                small: small.into_iter().fold(0.0, f32::max),
            }
        })
    }

    fn size(&self, form: Form) -> Vec2 {
        // The first number is everything without words.
        let width = match form {
            Form::Full => 324.0 + self.sources.iter().sum::<f32>() + self.microphone + self.camera + self.sound + self.countdown[0] + self.record[0],
            Form::Narrow => 488.0 + self.countdown[1] + self.record[1],
            Form::Small => self.small,
        };
        vec2(width, HEIGHT)
    }
}

/// In the language of now. Measured once for each one.
fn widths() -> &'static Widths {
    static ALL: [OnceLock<Widths>; words::ALL.len()] = [const { OnceLock::new() }; words::ALL.len()];
    ALL[words::number()].get_or_init(|| Widths::of(&words::ALL[words::number()]))
}

pub fn size(form: Form) -> Vec2 {
    widths().size(form)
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
    /// R17. Videos of this computer.
    Videos,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Source(Source),
    Microphone,
    Camera,
    System,
    Open(Panel),
    /// U8.
    Projects,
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
    pub hint: Option<(String, Rect)>,
}

pub struct Bar<'a> {
    /// Only icons.
    pub narrow: bool,
    pub source: Source,
    /// What was picked: a window's app, the size of an area, or a screen.
    pub picked: Option<&'a str>,
    /// The levels, or `None` when switched off.
    pub microphone: Option<f32>,
    pub system: Option<f32>,
    /// Why the computer's sound would be missing.
    pub silent: Option<&'a str>,
    pub camera: bool,
    /// In seconds.
    pub countdown: u32,
    pub open: Option<Panel>,
    /// The shortcut that starts and stops, if it works here.
    pub keys: Option<&'a str>,
    /// U9. The settings have something new to say.
    pub news: bool,
}

/// The body with its edge and shadow.
fn body(ui: &Ui, r: Rect) {
    let p = ui.painter();
    p.add(ui.visuals().window_shadow.as_shape(r, 16));
    p.rect(r, 16.0, colors().panel, Stroke::new(1.0, colors().line), StrokeKind::Inside);
}

/// A button's colour, further away from the letters on it. So they are always
/// easy to read.
fn stronger(color: Color32, k: f32) -> Color32 {
    let light_letters = colors().on_accent == Color32::WHITE;
    color.lerp_to_gamma(if light_letters { Color32::BLACK } else { Color32::WHITE }, k)
}

/// A hint above the bar, near `x`. Returns its place.
pub fn pill(ui: &Ui, bar: Rect, x: f32, text: &str, color: Color32) -> Rect {
    let room = bar.expand2(vec2(MARGIN - 6.0, 0.0));
    let widest = room.width() - 20.0;
    let lay = |width: f32| {
        let mut job = egui::text::LayoutJob::simple(text.into(), FontId::proportional(12.0), color, width);
        job.wrap.max_rows = 2;
        job.halign = egui::Align::Center;
        ui.painter().layout_job(job)
    };
    let mut g = lay(widest);
    if g.rows.len() > 1 {
        // Two lines of nearly the same length look best.
        let half = lay(widest.min(g.rows.iter().map(|r| r.size.x).sum::<f32>() / 2.0 + 30.0));
        g = if half.elided { g } else { half };
    }
    let (around, gap) = if g.rows.len() > 1 { (7.0, 5.0) } else { (11.0, 8.0) };
    let size = g.size() + vec2(20.0, around);
    let x = x.clamp(room.left() + size.x / 2.0, room.right() - size.x / 2.0);
    let r = Rect::from_center_size(pos2(x, bar.top() - gap - size.y / 2.0), size);
    ui.interact(r, ui.scope_id().with("pill"), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    let p = ui.painter();
    p.rect(r, 8.0, colors().raised, Stroke::new(1.0, colors().line), StrokeKind::Inside);
    p.galley(r.center() - g.rect.center().to_vec2(), g, color);
    r
}

/// Places buttons from left to right.
struct Row<'a> {
    ui: &'a mut Ui,
    x: f32,
    middle: f32,
    /// Only icons.
    narrow: bool,
    out: Out,
}

impl<'a> Row<'a> {
    fn new(ui: &'a mut Ui, r: Rect, narrow: bool) -> Self {
        Self { x: r.left() + 8.0, middle: r.center().y, narrow, ui, out: Out::default() }
    }

    fn next(&mut self, width: f32) -> Rect {
        let r = Rect::from_min_size(pos2(self.x, self.middle - BUTTON / 2.0), vec2(width, BUTTON));
        self.x += width;
        r
    }

    fn line(&mut self) {
        let around = if self.narrow { 4.0 } else { 6.0 };
        self.ui.painter().vline(self.x + around, self.middle - 11.0..=self.middle + 11.0, Stroke::new(1.0, colors().line));
        self.x += 2.0 * around;
    }

    /// A flat button. Returns its place and the colour for what is on it.
    fn button(&mut self, r: Rect, name: &str, on: Option<bool>, press: Press) -> (Response, Color32) {
        let b = self.ui.interact(r, self.ui.scope_id().with(name), Sense::click());
        named(&b, name, on);
        let over = self.ui.ctx().animate_bool(b.id, b.hovered() || on == Some(true));
        let fill = if b.is_pointer_button_down_on() { colors().line } else { colors().hover };
        self.ui.painter().rect_filled(r, 9.0, fill.gamma_multiply(over));
        focus_ring(self.ui, &b, 9);
        if b.clicked() {
            self.out.press = Some((press, r));
        }
        (b, colors().dim.lerp_to_gamma(colors().text, over))
    }

    /// A button with only a picture on it, so its name shows as a hint.
    fn small(&mut self, i: Icon, hint: &str, open: Option<bool>, press: Press) {
        let r = self.next(if self.narrow { 30.0 } else { BUTTON - 2.0 });
        let (b, color) = self.button(r, hint, open, press);
        icon(self.ui.painter(), i, r.center(), 17.0, color);
        self.hint(&b, hint);
    }

    fn hint(&mut self, b: &Response, text: &str) {
        if b.hovered() || b.has_focus() {
            self.out.hint = Some((text.into(), b.rect));
        }
    }

    /// Six dots to pull the bar by. The logo beside them can be pulled as well.
    fn grip(&mut self, logo: bool) {
        let r = self.next(if logo { 46.0 } else { 18.0 });
        let g = self.ui.interact(r, self.ui.scope_id().with("grip"), Sense::CLICK | Sense::DRAG);
        named(&g, w().move_bar, None);
        let color = if g.hovered() || g.dragged() { colors().text } else { colors().dim.gamma_multiply(0.75) };
        icon(self.ui.painter(), Icon::Grip, r.left_center() + vec2(9.0, 0.0), 17.0, color);
        if logo {
            crate::logo::paint_at(self.ui, Rect::from_center_size(r.right_center() - vec2(15.0, 0.0), Vec2::splat(22.0)), None);
        }
        // With slow pictures, a quick hand is off the handle again before egui
        // looks where the button went down.
        let gone = self.ui.input(|i| i.pointer.primary_pressed() && i.pointer.press_origin().is_some_and(|p| r.contains(p)) && !i.pointer.latest_pos().is_some_and(|p| r.contains(p)));
        if g.double_clicked() {
            self.out.press = Some((Press::Home, r));
        } else if g.drag_started() || gone {
            self.out.press = Some((Press::Move, r));
        }
        self.hint(&g, w().drag);
        g.on_hover_cursor(CursorIcon::Grab);
    }

    /// The one coloured button.
    fn main(&mut self, r: Rect, name: &str, color: Color32, press: Press, keys: Option<&str>, mark: impl Fn(&Painter, Pos2)) {
        let b = self.ui.interact(r, self.ui.scope_id().with(name), Sense::click());
        named(&b, name, None);
        let over = self.ui.ctx().animate_bool(b.id, b.hovered());
        let fill = stronger(color, if b.is_pointer_button_down_on() { 0.26 } else { 0.14 * over });
        let p = self.ui.painter();
        p.rect_filled(r, 10.0, fill);
        if b.has_focus() {
            p.rect_stroke(r.shrink(2.0), 8.0, Stroke::new(2.0, colors().on_accent), StrokeKind::Inside);
        }
        let text = p.layout_no_wrap(name.into(), strong(13.5), colors().on_accent);
        // Someone's own keys can have a longer name than there is room for.
        let cap = keys.map(|k| p.layout_no_wrap(k.into(), strong(10.5), colors().on_accent)).filter(|c| 17.0 + text.size().x + 20.0 + c.size().x + 8.0 <= r.width());
        let width = 17.0 + text.size().x + cap.as_ref().map_or(0.0, |c| c.size().x + 20.0);
        let mut x = r.center().x - width / 2.0;
        mark(p, pos2(x + 5.0, r.center().y));
        x += 17.0;
        p.galley(pos2(x, r.center().y - text.size().y / 2.0), text.clone(), colors().on_accent);
        if let Some(c) = cap {
            let back = Rect::from_min_size(pos2(x + text.size().x + 9.0, r.center().y - 10.0), vec2(c.size().x + 11.0, 20.0));
            p.rect_filled(back, 5.0, stronger(fill, 0.25));
            p.galley(back.center() - c.size() / 2.0, c, colors().on_accent);
        }
        if b.clicked() {
            self.out.press = Some((press, r));
        }
    }

    /// Microphone or computer sound: picture, name and live level.
    fn sound(&mut self, r: Rect, i: Icon, name: &str, text: &str, level: Option<f32>, press: Press) -> Response {
        let b = self.switch(r, i, name, text, level.is_some(), press);
        if let Some(l) = level {
            bars(self.ui.painter(), pos2(r.right() - 20.0, r.center().y), l);
        }
        b
    }

    /// Something that is recorded or not. The picture is crossed out when not.
    fn switch(&mut self, r: Rect, i: Icon, name: &str, text: &str, on: bool, press: Press) -> Response {
        let b = self.ui.interact(r, self.ui.scope_id().with(name), Sense::click());
        named(&b, name, Some(on));
        let over = self.ui.ctx().animate_bool(b.id, b.hovered());
        let fill = if b.is_pointer_button_down_on() { colors().line } else { colors().hover }.gamma_multiply(over);
        let p = self.ui.painter();
        p.rect_filled(r, 9.0, fill);
        let color = if on { colors().text } else { colors().dim };
        let c = pos2(r.left() + 18.0, r.center().y);
        // The one icon that warns.
        icon(p, i, c, 17.0, if i == Icon::SpeakerOff { colors().yellow } else { color });
        if !on {
            let d = vec2(7.5, -7.5);
            let behind = colors().panel.lerp_to_gamma(colors().hover, over);
            p.line_segment([c - d + vec2(1.4, 1.4), c + d + vec2(1.4, 1.4)], Stroke::new(2.6, behind));
            p.line_segment([c - d, c + d], Stroke::new(1.5, color));
        }
        p.text(pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.0), color);
        focus_ring(self.ui, &b, 9);
        if b.clicked() {
            self.out.press = Some((press, r));
        }
        b
    }

    /// Opens the list of microphones or cameras.
    fn more(&mut self, name: &str, open: bool, panel: Panel) {
        let r = self.next(if self.narrow { 20.0 } else { 24.0 });
        let (b, color) = self.button(r, name, Some(open), Press::Open(panel));
        icon(self.ui.painter(), Icon::Down, r.center(), 12.0, color);
        self.hint(&b, name);
        self.x += 2.0;
    }
}

/// How far the bars rise, up to 1. Quiet speech fills about half.
pub fn part(level: f32) -> f32 {
    ((20.0 * level.max(1e-6).log10() + 54.0) / 54.0).clamp(0.0, 1.0)
}

/// Levels with the same step look the same.
pub fn step(level: f32) -> u32 {
    (part(level) * 24.0).round() as u32
}

/// Five bars that rise with the sound.
fn bars(p: &Painter, c: Pos2, level: f32) {
    let part = part(level);
    let color = if level > 0.98 { colors().red } else if part > 0.88 { colors().yellow } else { colors().green };
    for (i, share) in [0.45, 0.8, 1.0, 0.7, 0.4].into_iter().enumerate() {
        let h = 3.0 + 13.0 * part * share;
        let r = Rect::from_center_size(c + vec2((i as f32 - 2.0) * 4.5, 0.0), vec2(2.5, h));
        p.rect_filled(r, 1.25, if part > 0.04 { color } else { colors().dim.gamma_multiply(0.6) });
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

pub fn bar(ui: &mut Ui, whole: Rect, b: &Bar) -> Out {
    body(ui, whole);
    let mut row = Row::new(ui, whole, b.narrow);
    // A width with names, and one for icons alone.
    let wide = |full: f32, narrow: f32| if b.narrow { narrow } else { full };
    let widths = widths();
    // On an icon alone, the name shows as a hint.
    let says = |text: &'static str| if b.narrow { "" } else { text };
    // Made last, so that the keyboard reaches it last.
    let quit = row.next(26.0);
    row.grip(!b.narrow);
    row.line();
    sources(&mut row, b);
    row.line();

    let is_open = |p: Panel| b.open == Some(p);
    let r = row.next(wide(widths.microphone, 60.0));
    let mic = row.sound(r, Icon::Microphone, w().mic, says(if b.microphone.is_some() { w().mic } else { w().mic_off }), b.microphone, Press::Microphone);
    row.more(w().choose_microphone, is_open(Panel::Microphones), Panel::Microphones);
    let r = row.next(wide(widths.camera, 36.0));
    let camera = row.switch(r, Icon::Camera, w().camera, says(if b.camera { w().cam } else { w().cam_off }), b.camera, Press::Camera);
    row.more(w().choose_camera, is_open(Panel::Cameras), Panel::Cameras);
    let r = row.next(wide(widths.sound, 60.0));
    let sound = row.sound(r, if b.silent.is_some() { Icon::SpeakerOff } else { Icon::Speaker }, w().sound, says(if b.system.is_some() { w().sound } else { w().sound_off }), b.system, Press::System);
    if b.narrow {
        for (b, name) in [(&mic, w().microphone), (&camera, w().camera), (&sound, w().computer_sound)] {
            row.hint(b, name);
        }
    }
    if let Some(why) = b.silent {
        row.hint(&sound, why);
    }
    row.line();

    let r = row.next(widths.countdown[usize::from(b.narrow)]);
    let (timer, color) = row.button(r, w().countdown, Some(is_open(Panel::Countdown)), Press::Open(Panel::Countdown));
    icon(row.ui.painter(), Icon::Timer, pos2(r.left() + 17.0, r.center().y), 16.0, color);
    let text = if b.countdown == 0 { w().none.into() } else { (w().seconds)(b.countdown) };
    row.ui.painter().text(pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.0), color);
    row.hint(&timer, w().countdown);
    row.small(Icon::OpenVideo, w().open_video, Some(is_open(Panel::Videos)), Press::Open(Panel::Videos));
    row.small(Icon::Cards, words::projects().title, None, Press::Projects);
    row.small(Icon::Gear, w().settings, Some(is_open(Panel::Settings)), Press::Open(Panel::Settings));
    if b.news {
        let at = pos2(row.x - 12.0, whole.center().y - 9.0);
        row.ui.painter().circle(at, 4.0, colors().accent, Stroke::new(1.5, colors().panel));
    }
    row.x += 6.0;

    let r = row.next(whole.right() - 8.0 - row.x);
    row.main(r, w().record, colors().accent, Press::Record, b.keys.filter(|_| !b.narrow), |p, c| {
        p.circle_filled(c, 5.0, colors().on_accent);
    });

    let (close, color) = row.button(quit, w().quit, None, Press::Quit);
    icon(row.ui.painter(), Icon::Close, quit.center(), 14.0, color);
    row.hint(&close, w().quit);
    row.out
}

/// Three choices, of which one is on. With names, that one is wider and says
/// what was picked.
fn sources(row: &mut Row, b: &Bar) {
    let all = [(Source::Screen, Icon::Screen, w().screen), (Source::Window, Icon::Window, w().window), (Source::Area, Icon::Area, w().area)];
    let width = |i: usize| if b.narrow { 34.0 } else { widths().sources[i] + if all[i].0 == b.source { WIDER } else { 0.0 } };
    let track = row.next(width(0) + width(1) + width(2) + 6.0);
    row.ui.painter().rect_filled(track, 11.0, colors().field);
    let mut x = track.left() + 3.0;
    let spots = [0, 1, 2].map(|i| {
        x += width(i);
        Rect::from_min_size(pos2(x - width(i), track.top() + 3.0), vec2(width(i), BUTTON - 6.0))
    });
    // The light part slides to the new choice.
    if let Some(n) = all.iter().position(|a| a.0 == b.source) {
        let id = row.ui.scope_id().with("source");
        let quick = row.ui.style().animation_time;
        let slide = |key: &str, v: f32| row.ui.ctx().animate_value_with_time(id.with(key), v - track.left(), quick) + track.left();
        let (left, right) = (slide("left", spots[n].left()), slide("right", spots[n].right()));
        row.ui.painter().rect(Rect::from_x_y_ranges(left..=right, spots[n].y_range()), 8.0, colors().pick, Stroke::new(1.0, colors().line), StrokeKind::Inside);
    }
    for ((source, i, name), r) in all.into_iter().zip(spots) {
        let on = source == b.source;
        let b2 = row.ui.interact(r, row.ui.scope_id().with(name), Sense::click());
        named(&b2, name, Some(on));
        let over = row.ui.ctx().animate_bool(b2.id, b2.hovered() && !on);
        row.ui.painter().rect_filled(r, 8.0, colors().hover.gamma_multiply(over * 0.7));
        let color = if on { colors().text } else { colors().dim.lerp_to_gamma(colors().text, over) };
        let picked = b.picked.filter(|_| on);
        if b.narrow {
            icon(row.ui.painter(), i, r.center(), 17.0, color);
            row.hint(&b2, &picked.map_or(name.into(), |p| (w().chosen)(name, p)));
        } else {
            let text = egui::WidgetText::from(egui::RichText::new(picked.unwrap_or(name)).font(FontId::proportional(13.0)).color(color));
            let g = text.into_galley(row.ui, Some(egui::TextWrapMode::Truncate), r.width() - AROUND, egui::TextStyle::Body);
            let left = r.center().x - (g.size().x + 23.0) / 2.0;
            icon(row.ui.painter(), i, pos2(left + 8.0, r.center().y), 16.0, color);
            row.ui.painter().galley(pos2(left + 23.0, r.center().y - g.size().y / 2.0), g, color);
        }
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
        /// The computer's sound is missing.
        silent: bool,
        camera: Option<bool>,
        /// Asks whether to delete it.
        sure: bool,
    },
    Saving,
}

pub fn small(ui: &mut Ui, r: Rect, now: &Now) -> Out {
    body(ui, r);
    let mut row = Row::new(ui, r, false);
    row.grip(false);
    let y = r.center().y;
    let widths = widths();
    let button = |right: f32, w: f32| Rect::from_min_size(pos2(r.right() - 8.0 - right - w, y - BUTTON / 2.0), vec2(w, BUTTON));
    let before_cancel = r.right() - 8.0 - widths.cancel - 8.0;
    match *now {
        Now::Opening(text) => {
            waiting(&mut row, text, before_cancel);
            cancel(&mut row, button(0.0, widths.cancel));
        }
        Now::Saving => waiting(&mut row, w().saving, r.right() - 8.0),
        Now::Countdown(left, all, how) => {
            let c = pos2(row.x + 24.0, y);
            let p = row.ui.painter();
            p.circle_stroke(c, 16.0, Stroke::new(3.0, colors().raised));
            let part = (left / all.max(0.1)).clamp(0.0, 1.0);
            let arc = (0..=40).map(|n| c + Vec2::angled(-std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * part * n as f32 / 40.0) * 16.0);
            p.add(egui::Shape::line(arc.collect(), Stroke::new(3.0, colors().accent)));
            p.text(c, Align2::CENTER_CENTER, (left.ceil() as u32).max(1), strong(15.0), colors().text);
            let left = r.left() + COUNTING;
            text(row.ui, pos2(left, y - 8.5), w().get_ready, strong(13.5), colors().text, before_cancel);
            text(row.ui, pos2(left, y + 8.5), how, FontId::proportional(11.5), colors().dim, before_cancel);
            cancel(&mut row, button(0.0, widths.cancel));
        }
        Now::Recording { sure: true, .. } => {
            let keep = button(widths.delete + 6.0, widths.keep);
            text(row.ui, pos2(r.left() + ASKING, y), w().delete_question, strong(13.5), colors().text, keep.left());
            row.main(button(0.0, widths.delete), w().delete, colors().red, Press::DeleteForGood, None, |p, c| icon(p, Icon::Bin, c, 15.0, colors().on_accent));
            let (_, color) = row.button(keep, w().keep, None, Press::Keep);
            row.ui.painter().text(keep.center(), Align2::CENTER_CENTER, w().keep, FontId::proportional(13.0), color.lerp_to_gamma(colors().text, 0.7));
        }
        Now::Recording { seconds, paused, microphone, system, silent, camera, .. } => {
            let c = pos2(row.x + 14.0, y);
            let p = row.ui.painter();
            if paused {
                icon(p, Icon::Pause, c, 14.0, colors().yellow);
            } else {
                // Breathes once every two seconds.
                let still = row.ui.style().animation_time == 0.0;
                let t = if still { 0.0 } else { (row.ui.input(|i| i.time) * std::f64::consts::PI).sin() as f32 };
                p.circle_filled(c, 8.5, colors().red.gamma_multiply(0.16 + 0.12 * t));
                p.circle_filled(c, 5.0, colors().red);
            }
            let end = time(p, pos2(c.x + 15.0, y), seconds, if paused { colors().yellow } else { colors().text });
            row.x = end.max(c.x + 78.0) + 6.0;
            row.line();
            for (i, level) in [(Icon::Microphone, microphone), (Icon::Speaker, system)] {
                if let Some(l) = level {
                    let (i, color) = if silent && i == Icon::Speaker { (Icon::SpeakerOff, colors().yellow) } else { (i, colors().dim) };
                    icon(row.ui.painter(), i, pos2(row.x + 12.0, y), 14.0, color);
                    bars(row.ui.painter(), pos2(row.x + 34.0, y), l);
                    row.x += 50.0;
                }
            }
            if let Some(works) = camera {
                icon(row.ui.painter(), Icon::Camera, pos2(row.x + 11.0, y), 14.0, if works { colors().dim } else { colors().red });
            }
            row.x = r.right() - 8.0 - widths.stop - 6.0 - 2.0 * (BUTTON - 2.0);
            let (i, hint) = if paused { (Icon::Play, w().resume) } else { (Icon::Pause, w().pause) };
            row.small(i, hint, None, Press::Pause);
            row.small(Icon::Bin, w().delete_this, None, Press::Delete);
            row.main(button(0.0, widths.stop), w().stop, colors().red, Press::Stop, None, |p, c| icon(p, Icon::Stop, c, 16.0, colors().on_accent));
        }
    }
    row.out
}

/// One line that starts at the left and stands in the middle of the height.
fn text(ui: &Ui, at: Pos2, text: &str, font: FontId, color: Color32, end: f32) {
    let g = cut_off(ui, text, font, color, end - at.x);
    let r = Rect::from_min_size(at - vec2(0.0, g.size().y / 2.0), g.size());
    // Screen readers say what the bar is doing.
    let place = (r.left() as i32, r.top() as i32);
    ui.interact(r, ui.scope_id().with(place), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().galley(r.min, g, color);
}

fn waiting(row: &mut Row, say: &str, end: f32) {
    let c = pos2(row.x + 20.0, row.middle);
    let turn = (row.ui.input(|i| i.time) * 5.0 % std::f64::consts::TAU) as f32;
    let arc = (0..=24).map(|n| c + Vec2::angled(turn + 4.2 * n as f32 / 24.0) * 8.0);
    let p = row.ui.painter();
    p.circle_stroke(c, 8.0, Stroke::new(2.2, colors().raised));
    p.add(egui::Shape::line(arc.collect(), Stroke::new(2.2, colors().accent)));
    text(row.ui, pos2(c.x + 21.0, row.middle), say, FontId::proportional(13.0), colors().text, end);
    row.ui.ctx().request_repaint();
}

fn cancel(row: &mut Row, r: Rect) {
    let (_, color) = row.button(r, w().cancel, None, Press::Cancel);
    row.ui.painter().text(r.center(), Align2::CENTER_CENTER, w().cancel, FontId::proportional(13.0), color.lerp_to_gamma(colors().text, 0.7));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The approved widths, with the button for videos, and what longer words need.
    #[test]
    fn u5_the_bar_has_room_for_every_language() {
        let wide = |l: &Words| [Form::Full, Form::Narrow, Form::Small].map(|f| Widths::of(l).size(f).x);
        let all: Vec<_> = words::ALL.iter().map(|l| (l.own, wide(l))).collect();
        assert_eq!(all[0].1, [1066.0, 632.0, 430.0]);
        // Screens of 1280 and of 720 are the smallest ones for each.
        let fits = |[full, narrow, small]: [f32; 3]| full + 2.0 * MARGIN <= 1280.0 && narrow.max(small) + 2.0 * MARGIN <= 720.0;
        assert!(all.iter().all(|(_, w)| fits(*w)), "{all:?}");
    }

    /// What often stands above the small bar. Rare ones may take two lines.
    #[test]
    fn u5_usual_warnings_fit_on_one_line() {
        let usual = [
            "clicks cannot be recorded here, so zooms will be estimated",
            "the pointer is part of the picture here, so there are no automatic zooms",
            "only 1500 MB of disk space left",
            "the desktop sound stopped sending sound",
            "the microphone stopped sending sound",
            "the camera sends no more pictures. The rest is not affected",
            "the camera was unplugged. The rest is not affected",
        ];
        for l in &words::ALL {
            let room = Widths::of(l).small + 2.0 * (MARGIN - 6.0) - 20.0;
            for english in usual {
                let text = words::reasons::translate(english, l) + l.numbers.full_stop;
                let wide = measured(|p| p.layout_no_wrap(text.clone(), FontId::proportional(12.0), Color32::WHITE).size().x);
                assert!(wide <= room, "{}: {wide} of {room}: {text}", l.own);
                assert!(l.own == "English" || !text.starts_with(english), "{}: {text}", l.own);
            }
        }
    }

    /// The names are also how egui knows the buttons.
    #[test]
    fn u5_no_two_buttons_have_the_same_name() {
        for l in &words::ALL {
            let w = &l.bar;
            let large = [w.quit, w.move_bar, w.screen, w.window, w.area, w.mic, w.choose_microphone, w.camera, w.choose_camera, w.sound, w.countdown, w.open_video, l.projects.title, w.settings, w.record];
            let small = [w.move_bar, w.cancel, w.keep, w.delete, w.pause, w.resume, w.delete_this, w.stop];
            for all in [&large[..], &small] {
                let different: std::collections::HashSet<_> = all.iter().collect();
                assert_eq!(different.len(), all.len(), "{}: {all:?}", l.own);
            }
        }
    }
}

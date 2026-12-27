//! The recording bar's window: where it is, what its buttons do, and the
//! windows for choosing on the screen. What opens above it is in `panels`.

use crate::eye::Eye;
use crate::bar::{self, Bar, Form, Now, Out, Panel, Press};
use crate::desktop::wants_no_animations;
use crate::engine::{self, Do, Handle, Shared, Stage, Start, View, lock, on_x11};
use crate::panels::Pop;
use crate::picker::{Answer, Picker, Place, Pointed, Pointing};
use crate::settings::{Settings, Source};
use crate::settings_window::{Page, SettingsWindow};
use crate::theme::{self, colors};
use crate::update::{self, Updates};
use crate::videos::{Found, Search};
use crate::wayland::Region;
use crate::words::{self, bar as w, numbers, why};
use eframe::egui::{self, Pos2, Rect, Ui, Vec2, ViewportCommand, ViewportId, pos2, vec2};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use swoomo_audio::{Audio, Device, Input, Listening, Silent};
use swoomo_capture::portal::{Choice, Kind, NotChosen, Portal};
use swoomo_capture::x11::{self, Area, Monitor, Outline, Target, WindowInfo, X11};
use swoomo_capture::{Still, still};
use swoomo_control::{Server, config_folder};

/// Until the bar has left the screen, before a still is taken.
const VANISH: Duration = Duration::from_millis(200);
/// How long each of several warnings shows.
const TURN: Duration = Duration::from_secs(5);
/// How long the pointer rests on a button before its name shows.
const REST: Duration = Duration::from_millis(350);

/// What the user points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Aim {
    Area,
    Window,
    Screen,
}

type Seen = (Vec<(Monitor, Still)>, Vec<WindowInfo>);

/// The bar is invisible until the stills arrive.
struct Waiting {
    since: Instant,
    aim: Aim,
    got: Option<Receiver<anyhow::Result<Seen>>>,
}

pub struct App {
    pub me: Handle,
    pub x11: bool,
    /// Something draws see-through windows.
    pub composited: bool,
    pub panel: Option<Panel>,
    /// The middle of the button that opened it, in the bar's window. `None` is
    /// the bar's own middle.
    pub panel_x: Option<f32>,
    /// U3. While they are open, and the page that they had last.
    pub settings: Option<SettingsWindow>,
    page: Page,
    /// U9.
    pub updates: Updates,
    pub pop: Option<Pop>,
    /// The bar's screen has no room for names on its buttons.
    narrow: bool,
    pub monitors: Vec<Monitor>,
    monitors_at: Instant,
    pub windows: Vec<WindowInfo>,
    windows_at: Option<Instant>,
    pub window: Option<WindowInfo>,
    /// What takes clicks in the window, on X11 and on Wayland.
    outline: Option<Outline>,
    region: Option<Region>,
    /// The parts that take clicks now, in pixels, or in points on Wayland.
    shape: Option<Vec<Area>>,
    /// Wayland: show the desktop's picker next time.
    pub ask: bool,
    pub microphones: Shared<Vec<Device>>,
    microphone: Option<Ear>,
    system: Option<Ear>,
    speakers: Option<Speakers>,
    /// R5. Names of the cameras. `None` until they are known.
    pub cameras: Shared<Option<Vec<String>>>,
    pub eye: Option<Eye>,
    too_loud: Option<Instant>,
    waiting: Option<Waiting>,
    /// The button that the keyboard was on before choosing.
    focus: Option<egui::Id>,
    picker: Option<Picker>,
    pointing: Option<Pointing>,
    pub search: Search,
    /// Deleting takes a second click.
    pub sure: bool,
    /// Size and place that the window was last given, in points.
    sent: Option<(Vec2, Option<Pos2>)>,
    sent_at: Instant,
    /// The window's corner when the pointer was last looked up.
    corner: Option<Pos2>,
    /// The user pulls the handle: the way from the pointer to the bar's bottom
    /// middle, in the units of `screens`.
    pulled: Option<Vec2>,
    /// Where the user put the small bar on a screen that is not recorded.
    beside: Option<(i32, i32)>,
    /// The desktop moves the bar, and hides from it that the button went up.
    let_go: bool,
    /// How many pixels a point had when the margins were last told.
    margins: f32,
    hint: Option<(String, Instant)>,
    /// How many warnings there are, and when that changed.
    warned: (usize, Instant),
    /// Nobody uses the bar, so it does not film or listen.
    pub away: bool,
    /// It has made room for the editor.
    made_room: bool,
    /// Where the user put the bar: its bottom middle, in screen pixels. Every new
    /// start begins at the bottom again.
    bar_at: Option<(i32, i32)>,
}

/// Listens to one sound while the bar is open, for the level only.
struct Ear {
    input: Input,
    /// Empty until the sound server answers. Listens as long as it is here.
    stream: Shared<Option<Listening>>,
    level: Shared<(f32, Option<Instant>)>,
    since: Instant,
}

impl Ear {
    /// A microphone is never silent for this long. The sound server has started
    /// again, or did not answer.
    const DEAF: Duration = Duration::from_secs(4);
    const WAKING: Duration = Duration::from_millis(1000);

    fn start(input: Input, ctx: egui::Context) -> Self {
        let (stream, level) = (Shared::default(), Shared::<(f32, Option<Instant>)>::default());
        let (owner, l, i) = (Arc::downgrade(&stream), level.clone(), input.clone());
        std::thread::spawn(move || {
            let (mut first, is_microphone) = (None, i != Input::System);
            let heard = move |peak: f32| {
                // Many microphones pop as loud as possible when they wake up.
                let waking = is_microphone && first.get_or_insert_with(Instant::now).elapsed() < Self::WAKING;
                let peak = if waking { 0.0 } else { peak };
                let mut l = lock(&l);
                // Falls slowly, so short sounds can be seen.
                let now = peak.max(l.0 * 0.75);
                // A quiet room costs no new pictures, and two meters share them.
                if bar::step(now) != bar::step(l.0) {
                    ctx.request_repaint_after_for(Duration::from_millis(40), ViewportId::ROOT);
                }
                *l = (now, Some(Instant::now()));
            };
            let opened = Audio::connect().and_then(|a| a.listen(&i, heard)).inspect_err(|e| eprintln!("no level for {i:?}: {e:#}")).ok();
            if let Some(s) = owner.upgrade() {
                *lock(&s) = opened;
            }
        });
        Self { input, stream, level, since: Instant::now() }
    }

    /// Speakers that sleep are silent too, so only a missing stream counts.
    fn is_deaf(&self) -> bool {
        lock(&self.level).1.unwrap_or(self.since).elapsed() > Self::DEAF && (self.input != Input::System || lock(&self.stream).is_none())
    }

    /// The level now, or `None` when it should not listen.
    fn hear(ear: &mut Option<Self>, want: Option<Input>, ctx: &egui::Context) -> Option<f32> {
        if ear.as_ref().map(|e| &e.input) != want.as_ref() || ear.as_ref().is_some_and(Self::is_deaf) {
            *ear = want.map(|i| Self::start(i, ctx.clone()));
        }
        if ear.is_some() {
            ctx.request_repaint_after(Self::DEAF);
        }
        let e = ear.as_ref()?;
        // Devices that are asleep or gone say nothing more.
        let (level, at) = *lock(&e.level);
        Some(if at.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) { level } else { 0.0 })
    }
}

/// R7. Looks every second whether the computer's sound would be missing, because
/// the speakers are muted. Looks as long as it is here.
struct Speakers {
    silent: Shared<Option<Silent>>,
    /// What the bar knows, and since when.
    known: Option<(Silent, Instant)>,
}

impl Speakers {
    /// How long the bar says it by itself. Its button shows it all the time.
    const SAYS: Duration = Duration::from_secs(6);

    fn start(ctx: egui::Context) -> Self {
        let silent = Shared::default();
        let owner = Arc::downgrade(&silent);
        std::thread::spawn(move || {
            let mut audio = None;
            while let Some(silent) = owner.upgrade() {
                audio = audio.or_else(|| Audio::connect().ok());
                let now = audio.as_ref().map(Audio::silent);
                // The sound server may have started again.
                if !matches!(now, Some(Ok(_))) {
                    audio = None;
                }
                let now = now.and_then(Result::ok).flatten();
                if std::mem::replace(&mut *lock(&silent), now) != now {
                    ctx.request_repaint_after_for(Duration::ZERO, ViewportId::ROOT);
                }
                drop(silent);
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        Self { silent, known: None }
    }

    /// Looks or not, and remembers what is new.
    fn watch(speakers: &mut Option<Self>, want: bool, ctx: &egui::Context) {
        if !want {
            *speakers = None;
            return;
        }
        let s = speakers.get_or_insert_with(|| Self::start(ctx.clone()));
        let now = *lock(&s.silent);
        if s.known.map(|k| k.0) != now {
            s.known = now.map(|n| (n, Instant::now()));
        }
    }
}

/// Why the computer's sound would be missing.
pub fn why_silent(s: Silent) -> &'static str {
    match s {
        Silent::Muted => w().computer_muted,
        Silent::NoSpeakers => w().no_speakers,
    }
}

/// Without a graphics card, the soft shadow is half of the work.
fn draws_slowly(cc: &eframe::CreationContext) -> bool {
    use eframe::glow::{HasContext, RENDERER};
    // SAFETY: eframe's own context, which is current while the app is made.
    let name = cc.gl.as_ref().map(|gl| unsafe { gl.get_parameter_string(RENDERER) }.to_lowercase());
    name.is_some_and(|n| ["llvmpipe", "softpipe", "software", "swr"].iter().any(|s| n.contains(s)))
}

pub fn own_window(cc: &eframe::CreationContext) -> Option<u32> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

/// The free part of the screen that the bar is on, and where the user put it
/// there. The bar's middle decides.
fn home(all: &[Monitor], saved: Option<(i32, i32)>, height: i32) -> Option<(Area, Option<(i32, i32)>)> {
    let on = |s: &(i32, i32)| all.iter().find(|m| m.area.holds(s.0, s.1 - height / 2));
    let main = || all.iter().find(|m| m.primary).or(all.first());
    saved.and_then(|s| Some((on(&s)?.work, Some(s)))).or_else(|| Some((main()?.work, None)))
}

/// The bar's bottom middle, in screen pixels. `half` and `height` are the bar's
/// own, and `gap` is what it keeps from a dock or the screen's edge.
fn spot(all: &[Monitor], saved: Option<(i32, i32)>, aside: Option<Area>, (half, height, gap): (i32, i32, i32)) -> Option<(i32, i32)> {
    let (a, put) = aside.map(|a| (a, None)).or_else(|| home(all, saved, height))?;
    let Some((x, y)) = put else { return Some((a.x + a.width as i32 / 2, a.y + a.height as i32 - gap)) };
    let (left, right) = (a.x + half, a.x + a.width as i32 - half);
    Some((if left < right { x.clamp(left, right) } else { a.x + a.width as i32 / 2 }, y.clamp(a.y + height, a.y + a.height as i32)))
}

/// The same place, or the nearest one with the bar's middle on a screen.
fn nearest(all: &[Monitor], (x, y): (i32, i32), height: i32) -> Option<(i32, i32)> {
    let y = y - height / 2;
    let on = |a: Area| (x.clamp(a.x, a.x + a.width as i32 - 1), y.clamp(a.y, a.y + a.height as i32 - 1));
    let near = all.iter().map(|m| on(m.area)).min_by_key(|p| i64::from(p.0 - x).pow(2) + i64::from(p.1 - y).pow(2))?;
    Some((near.0, near.1 + height / 2))
}

/// The same for a bar that is pulled, with its bottom middle `d` away from the
/// pointer.
fn held(all: &[Monitor], own: (i32, i32, i32), d: Vec2, pointer: Pos2) -> Option<(i32, i32)> {
    let p = pointer + d;
    spot(all, nearest(all, (p.x.round() as i32, p.y.round() as i32), own.1), None, own)
}

/// The corner of the window for this place of the bar, in points. `k` is the
/// number of pixels in one.
fn corner(form: Form, k: f32, (x, y): (i32, i32)) -> Pos2 {
    let (size, r) = bar::window(bar::size(form));
    pos2(x as f32 / k - size.x / 2.0, y as f32 / k - r.bottom())
}

/// Whether the bar's screen has no room for names. `k` as above.
fn is_narrow(all: &[Monitor], saved: Option<(i32, i32)>, k: f32) -> bool {
    home(all, saved, (bar::HEIGHT * k) as i32).is_some_and(|(a, _)| (a.width as f32 / k) < bar::size(Form::Full).x)
}

/// Size and place of the bar's window at the start, before its scale is known.
pub fn first_window() -> (Vec2, Option<Pos2>) {
    let all = x11::monitors().unwrap_or_default();
    let form = if is_narrow(&all, None, 1.0) { Form::Narrow } else { Form::Full };
    let size = bar::size(form);
    let at = spot(&all, None, None, ((size.x / 2.0) as i32, size.y as i32, bar::MARGIN as i32));
    (bar::window(size).0, at.map(|p| corner(form, 1.0, p)))
}

/// Round corners without a compositor: the rows of pixels that stay.
fn rows(r: Rect, round: f32) -> Vec<Area> {
    let (x, y, w, h) = (r.left().round() as i32, r.top().round() as i32, r.width().round() as u32, r.height().round() as u32);
    let n = round as u32;
    let mut out = vec![Area { x, y: y + n as i32, width: w, height: h.saturating_sub(2 * n) }];
    for i in 0..n {
        let d = round - i as f32 - 0.5;
        let inset = (round - (round * round - d * d).max(0.0).sqrt()).round() as u32;
        let width = w.saturating_sub(2 * inset);
        out.extend([y + i as i32, y + (h - 1 - i) as i32].map(|y| Area { x: x + inset as i32, y, width, height: 1 }));
    }
    out
}

/// "org.gnome.Nautilus" and "Google-chrome" as people would write them.
pub fn app_name(w: &WindowInfo) -> String {
    let last = w.app.rsplit('.').next().unwrap_or_default().replace(['-', '_'], " ");
    let mut c = last.trim().chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => w.title.clone(),
    }
}

fn is_small(s: &Stage) -> bool {
    !matches!(s, Stage::Ready | Stage::Done(_))
}

impl App {
    pub fn new(cc: &eframe::CreationContext, server: Server, start: Start) -> Self {
        theme::style(&cc.egui_ctx, Settings::load().theme);
        crate::places::watch_bar(&cc.egui_ctx);
        // The bar would outgrow its window.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            if wants_no_animations() {
                ctx.all_styles_mut(|s| s.animation_time = 0.0);
            }
        });
        // E21. Of recordings that someone deleted in the file manager.
        std::thread::spawn(|| {
            if let Ok(c) = swoomo_control::cache_folder() {
                swoomo_export::clean(&c, swoomo_export::LIMIT, None);
            }
        });
        let composited = !on_x11() || x11::has_compositor();
        theme::shadows(&cc.egui_ctx, composited && !draws_slowly(cc));
        let me = engine::start(&cc.egui_ctx, server, start);
        let first = !lock(&me.settings).setup_seen;
        let updates = Updates::start(&cc.egui_ctx, Some(&[]), Some(me.settings.clone()));
        let x11 = on_x11();
        let mut app = Self {
            me,
            x11,
            composited,
            panel: None,
            panel_x: None,
            settings: None,
            page: Page::default(),
            updates,
            pop: None,
            narrow: false,
            monitors: x11::monitors().unwrap_or_default(),
            monitors_at: Instant::now(),
            windows: vec![],
            windows_at: None,
            window: None,
            outline: own_window(cc).filter(|_| x11).and_then(|w| Outline::new(w).ok()),
            region: if x11 { None } else { Region::new(cc) },
            shape: None,
            ask: false,
            microphones: Shared::default(),
            microphone: None,
            system: None,
            speakers: None,
            cameras: Shared::default(),
            eye: None,
            too_loud: None,
            waiting: None,
            focus: None,
            picker: None,
            pointing: None,
            search: Search::No,
            sure: false,
            sent: None,
            sent_at: Instant::now(),
            corner: None,
            pulled: None,
            beside: None,
            let_go: false,
            margins: 0.0,
            hint: None,
            warned: (0, Instant::now()),
            away: false,
            made_room: false,
            bar_at: None,
        };
        if first {
            app.open(Panel::Settings, &cc.egui_ctx);
        }
        app
    }

    pub fn change(&self, f: impl FnOnce(&mut Settings)) {
        let saved = lock(&self.me.settings).change(f);
        if let Err(e) = saved {
            self.me.fail(&(w().not_saved)(&why(&e)));
        }
    }

    pub fn open(&mut self, p: Panel, ctx: &egui::Context) {
        self.panel = Some(p);
        self.outline.as_ref().inspect(|o| drop(o.hear_presses(true)));
        match p {
            Panel::Source => self.windows_at = None,
            Panel::Countdown => {}
            Panel::Videos => self.search = Search::here(ctx),
            Panel::Microphones => {
                let (list, ctx) = (self.microphones.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let found = Audio::connect().and_then(|a| a.microphones());
                    *lock(&list) = found.unwrap_or_default();
                    ctx.request_repaint();
                });
            }
            Panel::Cameras => {
                let (list, ctx) = (self.cameras.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let found = swoomo_camera::list().into_iter().map(|c| c.name).collect();
                    *lock(&list) = Some(found);
                    ctx.request_repaint();
                });
            }
            Panel::Settings => self.settings = Some(SettingsWindow::new(self.page, self.updates.clone())),
        }
    }

    pub fn close(&mut self) {
        if self.panel.take().is_some() {
            self.outline.as_ref().inspect(|o| drop(o.hear_presses(false)));
            // The welcome page came first. Whatever closes it, it was seen.
            if !lock(&self.me.settings).setup_seen {
                self.change(|s| s.setup_seen = true);
                if self.settings.as_ref().is_some_and(SettingsWindow::wants_menu) {
                    let me = self.me.clone();
                    std::thread::spawn(move || update::add_to_menu().map_err(|e| me.fail(&words::reason(&e))));
                }
            }
        }
        if let Some(s) = self.settings.take() {
            self.page = s.page();
        }
    }
}

impl eframe::App for App {
    /// See-through, for round corners and shadows.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    /// X11 says nothing when the bar moves under a resting pointer. The wrong
    /// button would light up then, and even take the next click.
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        if raw.viewport_id != ViewportId::ROOT {
            return;
        }
        if std::mem::take(&mut self.let_go) {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            raw.events.push(egui::Event::PointerButton { pos: Pos2::ZERO, button, pressed: false, modifiers });
            raw.events.push(egui::Event::PointerGone);
        }
        // Right after the editor has opened, only the desktop moves windows.
        let back = |e: &egui::Event| matches!(e, egui::Event::WindowFocused(true) | egui::Event::PointerButton { pressed: true, .. });
        if raw.events.iter().any(back) {
            let mut v = lock(&self.me.view);
            v.away = v.away.filter(|t| t.elapsed() < Duration::from_secs(1));
        }
        let corner = raw.viewport().outer_rect.map(|r| r.min);
        if self.pulled.is_some() || self.corner == corner {
            return;
        }
        self.corner = corner;
        let k = raw.viewport().native_pixels_per_point.unwrap_or(1.0);
        if let Some((x, y)) = self.outline.as_ref().and_then(Outline::pointer) {
            let on = self.shape.iter().flatten().any(|a| a.holds(x, y));
            raw.events.push(if on { egui::Event::PointerMoved(pos2(x as f32, y as f32) / k) } else { egui::Event::PointerGone });
        }
    }

    /// Also runs while the window is minimised.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let (theme, language) = {
            let s = lock(&self.me.settings);
            (s.theme, s.language)
        };
        theme::follow(ctx, theme);
        if words::follow(language) {
            ctx.request_repaint();
        }
        let v = lock(&self.me.view).clone();
        // Back from the editor, it starts at the bottom, like a new one.
        if std::mem::replace(&mut self.made_room, v.away.is_some()) && v.away.is_none() {
            self.bar_at = None;
        }
        self.updates.may_restart(matches!(v.stage, Stage::Ready));
        self.away = v.away.is_some() || ctx.input(|i| i.viewport().minimized == Some(true));
        // The meters go on until the recorder listens itself. When nobody does,
        // some speakers return to long blocks, and up to 2 s would be missing.
        if !matches!(v.stage, Stage::Opening) && (self.away || !matches!(v.stage, Stage::Ready)) {
            (self.microphone, self.system) = (None, None);
        }
        let listens = match v.stage {
            Stage::Ready => {
                let s = lock(&self.me.settings);
                !self.away && s.setup_seen && s.system
            }
            Stage::Opening | Stage::Countdown(_) => self.speakers.is_some(),
            Stage::Recording { .. } => v.system.is_some(),
            _ => false,
        };
        Speakers::watch(&mut self.speakers, listens, ctx);
        // The recorder needs the camera for itself, and nobody is filmed while
        // the bar is away.
        if self.away || !matches!(v.stage, Stage::Ready) {
            self.eye = None;
        }
        // The shortcut can start a recording while a panel is open.
        if is_small(&v.stage) {
            self.close();
        }
        // Closing the window must not end a recording, and a video that is just
        // being opened has to tidy up first.
        let (closes, opens) = (ctx.input(|i| i.viewport().close_requested()), matches!(v.stage, Stage::Importing(_)));
        if closes && (opens || matches!(v.stage, Stage::Recording { .. } | Stage::Saving)) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if opens { self.me.ask(Do::Quit) } else { ctx.send_viewport_cmd(ViewportCommand::Minimized(true)) }
        }
        match self.search.follow() {
            Some(Found::Video(video)) => self.me.ask(Do::OpenVideo(video)),
            Some(Found::NoWindow) => self.open(Panel::Videos, ctx),
            None => {}
        }
        self.pull(ctx, &v);
        // It keeps its form as long as it is in the hand.
        if self.pulled.is_none() {
            let saved = self.bar_at;
            let k = if self.cover(ctx).is_some() { 1.0 } else { Self::scale(ctx) };
            self.narrow = is_narrow(&self.screens(ctx, None), saved, k);
        }
        self.fit(ctx, &v);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.me.drawn.fetch_add(1, Relaxed);
        if self.choosing(&ctx) {
            self.shape(&ctx, &[]);
            return;
        }
        if let Some(id) = self.focus.take() {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let v = lock(&self.me.view).clone();
        if !matches!(v.stage, Stage::Done(_) | Stage::Recording { .. }) {
            self.sure = false;
        }
        let r = self.place(&ctx, self.form(&v.stage));
        let out = if is_small(&v.stage) { self.small(ui, r, &v) } else { self.big(ui, r) };
        let hint = self.hint(ui, r, &out, &v);
        if let Some((p, at)) = out.press {
            self.pressed(p, at, &ctx, &v);
        }
        let above = self.above(&ctx, &v, r);
        let mirror = self.mirror(&ctx, r);
        let mut parts = vec![(r, 16.0)];
        parts.extend(hint.map(|h| (h, 8.0)));
        parts.extend(above.map(|a| (a, 14.0)));
        parts.extend(mirror.map(|m| (m, 14.0)));
        self.shape(&ctx, &parts);
    }
}

impl App {
    fn form(&self, stage: &Stage) -> Form {
        if is_small(stage) { Form::Small } else if self.narrow { Form::Narrow } else { Form::Full }
    }

    fn scale(ctx: &egui::Context) -> f32 {
        ctx.input_for(ViewportId::ROOT, |i| i.viewport().native_pixels_per_point).unwrap_or(1.0)
    }

    /// The whole window, if it covers the screen. Only on Wayland, and only if
    /// the desktop has agreed.
    pub fn cover(&self, ctx: &egui::Context) -> Option<Rect> {
        let (room, own) = (ctx.viewport_rect(), bar::window(bar::size(Form::Narrow)).0);
        (self.region.is_some() && room.width() >= own.x && room.height() > 3.0 * own.y).then_some(room)
    }

    /// The screens that the bar can be on, in pixels: all, or only the one that
    /// is not recorded. A window that covers the screen is one itself, in points.
    fn screens(&self, ctx: &egui::Context, aside: Option<Area>) -> Vec<Monitor> {
        if let Some(a) = aside {
            return vec![Monitor { name: String::new(), area: a, work: a, primary: true }];
        }
        // A Wayland desktop tells only how large the bar's screen is.
        let size = if self.x11 { None } else { ctx.input_for(ViewportId::ROOT, |i| i.viewport().monitor_size).map(|s| Rect::from_min_size(Pos2::ZERO, s)) };
        let Some(room) = self.cover(ctx).or(size) else { return self.monitors.clone() };
        let area = Area { x: 0, y: 0, width: room.width() as u32, height: room.height() as u32 };
        vec![Monitor { name: String::new(), area, work: area, primary: true }]
    }

    /// Half of the bar's width, its height and its distance to a dock, in the
    /// units of `screens`.
    fn own(&self, ctx: &egui::Context, form: Form) -> (f32, (i32, i32, i32)) {
        let k = if self.cover(ctx).is_some() { 1.0 } else { Self::scale(ctx) };
        let (size, px) = (bar::size(form), |v: f32| (v * k).round() as i32);
        (k, (px(size.x / 2.0), px(size.y), px(bar::MARGIN)))
    }

    /// Where the bar is in its window.
    fn place(&self, ctx: &egui::Context, form: Form) -> Rect {
        let size = bar::size(form);
        let window = bar::window(size).1;
        if self.cover(ctx).is_none() {
            return window;
        }
        let saved = self.bar_at;
        spot(&self.screens(ctx, None), saved, None, self.own(ctx, form).1)
            .map_or(window, |(x, y)| Rect::from_min_size(pos2(x as f32 - size.x / 2.0, y as f32 - size.y), size))
    }

    /// The bar follows the pointer for as long as the button is down.
    fn pull(&mut self, ctx: &egui::Context, v: &View) {
        let aside = v.aside.filter(|_| is_small(&v.stage));
        if aside.is_none() {
            self.beside = None;
        }
        let Some(d) = self.pulled else { return };
        let hand = match &self.outline {
            Some(o) => o.pointer_on_screen().map(|(x, y)| pos2(x as f32, y as f32)),
            None => ctx.input(|i| i.pointer.latest_pos()),
        };
        let at = hand.and_then(|p| held(&self.screens(ctx, aside), self.own(ctx, self.form(&v.stage)).1, d, p));
        match (at, aside) {
            (None, _) => {}
            (at, Some(_)) => self.beside = at,
            (at, None) => self.bar_at = at,
        }
        if !ctx.input(|i| i.pointer.primary_down()) {
            // The window goes to its last place in any case.
            (self.pulled, self.sent) = (None, self.sent.map(|s| (s.0, None)));
        }
    }

    /// Gives the window its size and place. Wayland desktops place windows
    /// themselves.
    fn fit(&mut self, ctx: &egui::Context, v: &View) {
        if self.cover(ctx).is_some() {
            self.sent = None;
            return;
        }
        // The window follows the pointer already.
        if self.pulled.is_some() {
            return;
        }
        // Screens can come and go while nothing else happens.
        ctx.request_repaint_after(Duration::from_secs(2));
        if self.x11 && self.monitors_at.elapsed() > Duration::from_secs(2) {
            self.monitors_at = Instant::now();
            if let Ok(m) = x11::monitors() {
                self.monitors = m;
            }
        }
        let k = Self::scale(ctx);
        if let Some(o) = self.outline.as_ref().filter(|_| self.composited && self.margins != k) {
            let px = |v: f32| (v * k).round() as u32;
            drop(o.margins(px(bar::MARGIN), px(bar::TOP), px(bar::MARGIN)));
            self.margins = k;
        }
        let size = bar::window(bar::size(self.form(&v.stage))).0;
        let want = (size, self.target(ctx, v));
        let far = |a: Option<Pos2>, b: Option<Pos2>| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs().max_elem() > 0.6,
            (a, b) => a != b,
        };
        if self.sent.is_some_and(|s| s.0 == want.0 && !far(s.1, want.1)) {
            // Until the desktop has moved the window.
            if self.sent_at.elapsed() < Duration::from_millis(400) {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            return;
        }
        if self.sent.is_none() {
            ctx.send_viewport_cmd(ViewportCommand::Resizable(false));
        }
        if self.sent.is_none_or(|s| s.0 != size) {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        }
        if let Some(p) = want.1 {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(p));
        }
        (self.sent, self.sent_at) = (Some(want), Instant::now());
        ctx.request_repaint();
    }

    /// The window's top left corner, in points.
    fn target(&self, ctx: &egui::Context, v: &View) -> Option<Pos2> {
        if !self.x11 {
            return None;
        }
        let form = self.form(&v.stage);
        let (k, own) = self.own(ctx, form);
        let saved = self.bar_at;
        let at = self.beside.or_else(|| spot(&self.monitors, saved, v.aside.filter(|_| form == Form::Small), own))?;
        Some(corner(form, k, at))
    }

    /// Lets clicks through beside the bar. Without see-through windows, the
    /// rest is cut away.
    fn shape(&mut self, ctx: &egui::Context, parts: &[(Rect, f32)]) {
        let k = if self.region.is_some() { 1.0 } else { Self::scale(ctx) };
        let parts: Vec<Area> = parts.iter().flat_map(|(r, round)| rows(*r * k, if self.composited { 0.0 } else { round * k })).collect();
        if self.shape.as_ref() == Some(&parts) {
            return;
        }
        match (&self.outline, &self.region) {
            (Some(o), _) => drop(o.set(&parts, !self.composited)),
            (_, Some(r)) => r.set(&parts),
            _ if parts.is_empty() || self.shape.as_ref().is_some_and(Vec::is_empty) => {
                ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(parts.is_empty()));
            }
            _ => {}
        }
        self.shape = Some(parts);
    }

    fn big(&mut self, ui: &mut Ui, r: Rect) -> Out {
        let ctx = ui.ctx().clone();
        let s = lock(&self.me.settings).clone();
        // Nothing listens before the user has seen the welcome page.
        let on = s.setup_seen && !self.away && matches!(lock(&self.me.view).stage, Stage::Ready);
        let microphone = Ear::hear(&mut self.microphone, (on && s.microphone).then(|| Input::Microphone(s.microphone_id.clone())), &ctx);
        let system = Ear::hear(&mut self.system, (on && s.system).then_some(Input::System), &ctx);
        if microphone.is_some_and(|l| l >= 0.99) {
            self.too_loud = Some(Instant::now());
        }
        let film = (on && s.camera).then(|| s.camera_name.clone().map_or(swoomo_camera::Choice::First, swoomo_camera::Choice::Name));
        Eye::look(&mut self.eye, film, &ctx);
        if s.source == Source::Window && self.x11 {
            self.look_for_windows(&ctx);
        }
        let picked = match s.source {
            Source::Window => self.window.as_ref().map(app_name),
            Source::Area => s.area.map(|a| format!("{}×{}", a.rect.width, a.rect.height)),
            Source::Screen if self.monitors.len() > 1 => self.monitors.iter().find(|m| s.monitor.as_ref().map_or(m.primary, |n| *n == m.name)).map(|m| m.name.clone()),
            Source::Screen => None,
        };
        let keys = self.shortcut_works().then(|| numbers().keys(&s.toggle_key));
        let b = Bar {
            narrow: self.narrow,
            source: s.source,
            picked: picked.as_deref(),
            microphone: s.microphone.then(|| microphone.unwrap_or(0.0)),
            system: s.system.then(|| system.unwrap_or(0.0)),
            silent: self.silent(),
            camera: s.camera,
            countdown: s.countdown,
            open: self.panel,
            keys: keys.as_deref(),
            news: self.updates.waits(),
        };
        bar::bar(ui, r, &b)
    }

    fn small(&mut self, ui: &mut Ui, r: Rect, v: &View) -> Out {
        let how = self.how_to_stop(v.hidden);
        let opening = if let Stage::Importing(part) = v.stage { (w().opening_video)(&numbers().percent(part)) } else { String::new() };
        let now = match v.stage {
            Stage::Countdown(left) => Now::Countdown(left, v.countdown as f32, &how),
            Stage::Recording { paused } => Now::Recording { seconds: v.seconds, paused, microphone: v.microphone, system: v.system, silent: self.silent().is_some(), camera: v.camera, sure: self.sure },
            Stage::Saving => Now::Saving,
            Stage::Importing(_) => Now::Opening(&opening),
            _ => Now::Opening(if self.x11 { w().opening } else { w().may_ask }),
        };
        bar::small(ui, r, &now)
    }

    /// Why the computer's sound would be missing.
    fn silent(&self) -> Option<&'static str> {
        self.speakers.as_ref()?.known.map(|k| why_silent(k.0))
    }

    fn shortcut_works(&self) -> bool {
        lock(&self.me.keys).as_ref().is_some_and(|k| k.way.works())
    }

    fn how_to_stop(&self, hidden: bool) -> String {
        match (hidden, self.shortcut_works()) {
            (false, _) => w().press_stop.into(),
            (true, true) => (w().hides_keys)(&numbers().keys(&lock(&self.me.settings).toggle_key)),
            (true, false) => w().hides.into(),
        }
    }

    /// The name of the button under the pointer, or something to know.
    fn hint(&mut self, ui: &mut Ui, r: Rect, out: &Out, v: &View) -> Option<Rect> {
        let silent = self.speakers.as_ref().and_then(|s| s.known).filter(|k| k.1.elapsed() < Speakers::SAYS && self.panel.is_none());
        if let Some((s, since)) = silent.filter(|_| matches!(v.stage, Stage::Recording { .. })) {
            ui.ctx().request_repaint_after(Speakers::SAYS - since.elapsed());
            return Some(bar::pill(ui, r, r.center().x, why_silent(s), colors().yellow));
        }
        if matches!(v.stage, Stage::Recording { .. }) && !v.warnings.is_empty() {
            // Only one line fits, so they take turns. The newest comes first.
            let n = v.warnings.len();
            if self.warned.0 != n {
                self.warned = (n, Instant::now());
            }
            let turn = self.warned.1.elapsed().as_secs() / TURN.as_secs();
            return Some(bar::pill(ui, r, r.center().x, &v.warnings[turn as usize % n], colors().yellow));
        }
        let to_know = match (&v.note, &self.too_loud) {
            (Some((text, until)), _) if *until > Instant::now() => Some((text.as_str(), colors().text)),
            (_, Some(t)) if t.elapsed() < Duration::from_secs(4) && self.panel.is_none() => Some((w().too_loud, colors().yellow)),
            _ => silent.map(|k| (why_silent(k.0), colors().yellow)),
        };
        if let Some((text, color)) = to_know {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
            return Some(bar::pill(ui, r, r.center().x, text, color));
        }
        let Some((text, at)) = out.hint.as_ref().filter(|_| self.panel.is_none()) else {
            self.hint = None;
            return None;
        };
        let since = match &self.hint {
            Some((t, since)) if t == text => *since,
            _ => self.hint.insert((text.clone(), Instant::now())).1,
        };
        if since.elapsed() < REST {
            ui.ctx().request_repaint_after(REST - since.elapsed());
            return None;
        }
        Some(bar::pill(ui, r, at.center().x, text, colors().text))
    }

    fn pressed(&mut self, p: Press, at: Rect, ctx: &egui::Context, v: &View) {
        // Anything but the open panel's own button closes it.
        if !matches!(p, Press::Open(_)) {
            self.close();
        }
        self.panel_x = Some(at.center().x);
        match p {
            Press::Source(kind) => self.choose(kind, ctx),
            Press::Microphone => self.change(|s| s.microphone = !s.microphone),
            Press::Camera => self.change(|s| s.camera = !s.camera),
            Press::System => self.change(|s| s.system = !s.system),
            Press::Open(p) if self.panel == Some(p) => self.close(),
            Press::Open(Panel::Videos) => {
                self.close();
                self.search.start(ctx);
            }
            Press::Open(p) => {
                self.close();
                self.open(p, ctx);
            }
            Press::Projects => {
                self.close();
                self.me.ask(Do::Projects);
            }
            Press::Record => self.record(ctx),
            Press::Quit => self.me.ask(Do::Quit),
            Press::Move if self.outline.is_some() || self.cover(ctx).is_some() => {
                let form = self.form(&v.stage);
                let Some(from) = ctx.input(|i| i.pointer.press_origin()) else { return };
                let (k, own) = self.own(ctx, form);
                let d = (self.place(ctx, form).center_bottom() - from) * k;
                self.pulled = Some(d);
                if let Some(o) = &self.outline {
                    let all = self.screens(ctx, v.aside.filter(|_| form == Form::Small));
                    o.follow(move |x, y| {
                        let c = corner(form, k, held(&all, own, d, pos2(x as f32, y as f32))?) * k;
                        Some((c.x.round() as i32, c.y.round() as i32))
                    });
                }
                ctx.request_repaint();
            }
            Press::Move => {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                self.let_go = true;
                ctx.request_repaint();
            }
            Press::Home => {
                (self.sent, self.beside, self.bar_at) = (self.sent.map(|s| (s.0, None)), None, None);
                ctx.request_repaint();
            }
            Press::Pause => self.me.ask(Do::TogglePause),
            Press::Stop => self.me.ask(Do::Stop),
            Press::Cancel => self.me.ask(Do::Cancel),
            Press::Delete => self.sure = matches!(v.stage, Stage::Recording { .. }),
            Press::DeleteForGood => {
                self.sure = false;
                self.me.ask(Do::Discard);
            }
            Press::Keep => self.sure = false,
        }
    }

    /// Keeps the list fresh, and forgets the chosen window once it is closed.
    pub fn look_for_windows(&mut self, ctx: &egui::Context) {
        let every = Duration::from_secs(1);
        ctx.request_repaint_after(every);
        if self.windows_at.is_some_and(|t| t.elapsed() < every) {
            return;
        }
        self.windows_at = Some(Instant::now());
        self.windows = other_windows();
        if let Some(c) = self.window.take() {
            self.pick(self.windows.iter().find(|w| w.id == c.id).cloned());
        }
    }

    pub fn pick(&mut self, w: Option<WindowInfo>) {
        *lock(&self.me.window) = w.as_ref().map(|w| w.id);
        self.window = w;
    }

    /// The first click takes what was picked last. The next one picks again.
    fn choose(&mut self, kind: Source, ctx: &egui::Context) {
        let (before, area) = {
            let s = lock(&self.me.settings);
            (s.source, s.area)
        };
        let again = before == kind;
        match kind {
            Source::Area if again || area.is_none() => return self.aim(Aim::Area, ctx),
            Source::Window if self.x11 && (again || self.window.is_none()) => return self.aim(Aim::Window, ctx),
            Source::Screen if self.x11 && self.monitors.len() > 1 => return self.aim(Aim::Screen, ctx),
            Source::Window if !self.x11 => self.me.note(w().asks_window.into(), Duration::from_secs(4)),
            Source::Screen if !self.x11 && again => self.open(Panel::Source, ctx),
            _ => {}
        }
        self.change(|s| s.source = kind);
    }

    fn record(&mut self, ctx: &egui::Context) {
        lock(&self.me.view).error = None;
        let (source, area) = {
            let s = lock(&self.me.settings);
            (s.source, s.area)
        };
        match source {
            Source::Area if area.is_none() => return self.aim(Aim::Area, ctx),
            Source::Window if self.x11 && self.window.is_none() => return self.aim(Aim::Window, ctx),
            _ => {}
        }
        self.me.ask(Do::Record { ask: std::mem::take(&mut self.ask) });
    }

    fn aim(&mut self, aim: Aim, ctx: &egui::Context) {
        self.close();
        self.focus = ctx.memory(|m| m.focused());
        self.waiting = Some(Waiting { since: Instant::now(), aim, got: None });
        (self.microphone, self.system) = (None, None);
        ctx.request_repaint();
    }

    /// Takes the stills and shows what to choose from. The bar draws nothing
    /// meanwhile.
    fn choosing(&mut self, ctx: &egui::Context) -> bool {
        if let Some(wait) = &mut self.waiting {
            ctx.request_repaint_after(Duration::from_millis(30));
            match &wait.got {
                None if wait.since.elapsed() < VANISH => {}
                None => {
                    let chosen = lock(&self.me.settings).monitor.clone();
                    let one = self.monitors.iter().find(|m| Some(&m.name) == chosen.as_ref()).or(self.monitors.iter().find(|m| m.primary)).or(self.monitors.first());
                    let all = if wait.aim == Aim::Area { one.cloned().into_iter().collect() } else { self.monitors.clone() };
                    wait.got = Some(take_stills(all, self.x11, ctx.clone()));
                }
                Some(rx) => match rx.try_recv() {
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    result => {
                        let aim = wait.aim;
                        self.waiting = None;
                        match result.unwrap_or_else(|_| Err(anyhow::anyhow!(w().no_picture))) {
                            Ok(seen) => self.show_stills(aim, seen, ctx),
                            Err(e) if e.is::<NotChosen>() => {}
                            Err(e) => self.me.fail(&why(&e)),
                        }
                    }
                },
            }
        }
        if let Some(a) = self.picker.as_mut().and_then(|p| p.show(ctx)) {
            self.picker = None;
            if let Answer::Area(a) = a {
                self.change(|s| (s.area, s.source) = (Some(a), Source::Area));
            }
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.request_repaint();
        }
        if let Some(a) = self.pointing.as_mut().and_then(|p| p.show(ctx)) {
            self.pointing = None;
            match a {
                Pointed::Window(w) => {
                    self.pick(Some(w));
                    self.change(|s| s.source = Source::Window);
                }
                Pointed::Screen(name) => self.change(|s| (s.monitor, s.source) = (Some(name), Source::Screen)),
                Pointed::List => {
                    self.change(|s| s.source = Source::Window);
                    self.open(Panel::Source, ctx);
                }
                Pointed::Cancel => {}
            }
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.request_repaint();
        }
        self.waiting.is_some() || self.picker.is_some() || self.pointing.is_some()
    }

    fn show_stills(&mut self, aim: Aim, (stills, windows): Seen, ctx: &egui::Context) {
        let k = Self::scale(ctx);
        match aim {
            Aim::Area => {
                let last = lock(&self.me.settings).area;
                if let Some((m, s)) = stills.first() {
                    self.picker = Some(Picker::new(ctx, s, last, self.x11.then(|| Place::of(m, k))));
                }
            }
            Aim::Window => self.pointing = Some(Pointing::windows(ctx, stills, windows, k)),
            Aim::Screen => self.pointing = Some(Pointing::screens(ctx, stills, k)),
        }
    }

    /// How large the bar's screen is, in points.
    pub fn screen(&self, ctx: &egui::Context) -> Vec2 {
        let k = if self.x11 { Self::scale(ctx) } else { 1.0 };
        self.screens(ctx, None).first().map_or(vec2(1024.0, 600.0), |m| vec2(m.work.width as f32, m.work.height as f32) / k)
    }

    /// The free part of the bar's screen, and the bar's place on it, in points.
    pub fn around(&self, ctx: &egui::Context, r: Rect) -> Option<(Rect, Rect)> {
        if let Some(room) = self.cover(ctx) {
            return Some((room, r));
        }
        if !self.x11 {
            return None;
        }
        let k = Self::scale(ctx);
        let corner = ctx.input_for(ViewportId::ROOT, |i| i.viewport().outer_rect).map(|o| o.min).or(self.sent.and_then(|s| s.1))?;
        let at = r.translate(corner.to_vec2());
        let c = at.center() * k;
        let m = self.monitors.iter().find(|m| m.area.holds(c.x as i32, c.y as i32)).or(self.monitors.first())?;
        let w = m.work;
        let free = Rect::from_min_size(pos2(w.x as f32, w.y as f32) / k, vec2(w.width as f32, w.height as f32) / k);
        Some((free, at))
    }

    /// Whether a button was pressed on the screen, but not in these places, in
    /// points. X11 only.
    pub fn pressed_beside(&self, ctx: &egui::Context, places: &[Rect]) -> bool {
        let Some(o) = &self.outline else { return false };
        ctx.request_repaint_after(Duration::from_millis(100));
        let at = o.pressed().then(|| o.pointer_on_screen()).flatten();
        at.is_some_and(|(x, y)| !places.iter().any(|r| r.contains(pos2(x as f32, y as f32) / Self::scale(ctx))))
    }

    /// The bar is being pulled right now.
    pub fn in_hand(&self) -> bool {
        self.pulled.is_some()
    }
}

/// Every window but Swoomo's own bar.
fn other_windows() -> Vec<WindowInfo> {
    let mut all = x11::windows().unwrap_or_default();
    all.retain(|w| w.pid != Some(std::process::id()));
    all
}

/// A picture of each screen, taken at the same time as the list of windows.
fn take_stills(monitors: Vec<Monitor>, x11: bool, ctx: egui::Context) -> Receiver<anyhow::Result<Seen>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let take = || -> anyhow::Result<Seen> {
            if !x11 {
                let asked = Instant::now();
                let portal = Portal::connect(&Choice { kind: Kind::Screen, ask: false, memory: config_folder()? })?;
                if asked.elapsed() > Duration::from_millis(700) {
                    // KDE's question is still on its way out.
                    std::thread::sleep(Duration::from_millis(600));
                }
                let s = still(portal)?;
                let area = Area { x: 0, y: 0, width: s.width, height: s.height };
                return Ok((vec![(Monitor { name: String::new(), area, work: area, primary: true }, s)], vec![]));
            }
            let windows = other_windows();
            let stills = std::thread::scope(|scope| {
                let all: Vec<_> = monitors.iter().map(|m| scope.spawn(|| still(X11::connect(Target::Monitor(Some(m.name.clone())))?))).collect();
                all.into_iter().map(|t| t.join().unwrap_or_else(|_| Err(anyhow::anyhow!(w().no_picture)))).collect::<anyhow::Result<Vec<_>>>()
            })?;
            Ok((monitors.iter().cloned().zip(stills).collect(), windows))
        };
        let _ = tx.send(take());
        ctx.request_repaint();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: (i32, i32, i32) = (449, 52, 26);

    fn screen(name: &str, x: i32, height: u32, dock: u32) -> Monitor {
        let area = Area { x, y: 0, width: 1920, height };
        Monitor { name: name.into(), area, work: Area { height: height - dock, ..area }, primary: x == 0 }
    }

    #[test]
    fn r9_the_bar_starts_at_the_bottom_middle() {
        let one = [screen("A", 0, 1080, 48)];
        assert_eq!(spot(&one, None, None, OWN), Some((960, 1080 - 48 - 26)));
        let two = [screen("A", 0, 1080, 0), screen("B", 1920, 1200, 0)];
        assert_eq!(spot(&two, None, None, OWN), Some((960, 1054)));
        // While the main screen is recorded, it waits on the other one.
        assert_eq!(spot(&two, Some((500, 500)), Some(two[1].work), OWN), Some((2880, 1174)));
        // Twice as large on a sharp screen.
        assert_eq!(spot(&one, None, None, (898, 104, 52)), Some((960, 980)));
        assert_eq!(spot(&[], None, None, OWN), None);
    }

    #[test]
    fn r9_the_bar_stays_where_it_was_put() {
        let two = [screen("A", 0, 1080, 48), screen("B", 1920, 1200, 0)];
        assert_eq!(spot(&two, Some((2900, 300)), None, OWN), Some((2900, 300)));
        // That screen is gone: back to the bottom middle.
        assert_eq!(spot(&two[..1], Some((2900, 300)), None, OWN), Some((960, 1006)));
        // Half outside: moved in just enough.
        assert_eq!(spot(&two[..1], Some((30, 1090)), None, OWN), Some((449, 1032)));
        assert_eq!(spot(&two[..1], Some((900, 30)), None, OWN), Some((900, 52)));
        // The hand can go where no screen is.
        assert_eq!(nearest(&two, (2900, 300), 52), Some((2900, 300)));
        assert_eq!(nearest(&two, (-40, 1500), 52), Some((0, 1079 + 26)));
        assert_eq!(nearest(&two, (1930, 1500), 52), Some((1930, 1199 + 26)));
        assert_eq!(nearest(&[], (1, 1), 52), None);
        // A screen narrower than the bar.
        let area = Area { x: 0, y: 0, width: 800, height: 600 };
        let tiny = [Monitor { area, work: area, ..two[0].clone() }];
        assert_eq!(spot(&tiny, Some((300, 300)), None, OWN), Some((400, 300)));
    }

    #[test]
    fn u4_a_narrow_screen_gets_the_narrow_bar() {
        let sized = |x: i32, width: u32, height: u32| {
            let area = Area { x, y: 0, width, height };
            Monitor { name: String::new(), area, work: area, primary: x == 0 }
        };
        let narrow = |all: &[Monitor], saved, k| is_narrow(all, saved, k);
        for (width, height, k, is) in [(1920, 1080, 1.0, false), (1280, 720, 1.0, false), (1024, 600, 1.0, true), (720, 480, 1.0, true), (1920, 1080, 2.0, true), (3840, 2160, 2.0, false)] {
            assert_eq!(narrow(&[sized(0, width, height)], None, k), is, "{width}×{height} at {k}");
        }
        // The screen that the bar was put on counts.
        let two = [sized(0, 1920, 1080), sized(1920, 1024, 768)];
        assert_eq!([None, Some((500, 500)), Some((2400, 500)), Some((9000, 0))].map(|at| narrow(&two, at, 1.0)), [false, false, true, false]);
        assert!(!narrow(&[], None, 1.0));
        assert!(bar::window(bar::size(Form::Narrow)).0.x <= 720.0);
    }

    #[test]
    fn corners_are_cut_in_rows() {
        let all = rows(Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 40.0)), 8.0);
        let covered: u32 = all.iter().map(|a| a.width * a.height).sum();
        // A rounded rectangle: the square minus four corners.
        let exact = 100.0 * 40.0 - (4.0 - std::f32::consts::PI) * 64.0;
        assert!((covered as f32 - exact).abs() < 12.0, "{covered} instead of {exact}");
        assert!(all.iter().all(|a| a.x >= 10 && a.y >= 20 && a.x + a.width as i32 <= 110 && a.y + a.height as i32 <= 60));
    }

    #[test]
    fn apps_have_readable_names() {
        let w = |app: &str| WindowInfo { id: 1, title: "A title".into(), app: app.into(), pid: None, area: None };
        for (app, name) in [("firefox", "Firefox"), ("Google-chrome", "Google chrome"), ("org.gnome.Nautilus", "Nautilus"), ("", "A title"), ("éditeur", "Éditeur")] {
            assert_eq!(app_name(&w(app)), name);
        }
    }
}

//! The floating bar, and the panels that open below it.

use crate::desktop::{Check, Level, checks};
use crate::engine::{self, Do, Done, Handle, Mp4, Shared, Stage, Start, View, lock, on_x11};
use crate::picker::{Answer, Picker};
use crate::settings::Source;
use crate::shortcuts::{Shortcuts, Way, gnome};
use crate::theme::{self, ACCENT, BG, DIM, GREEN, Icon, LINE, PANEL, RAISED, RED, TEXT, YELLOW, choice, dim, heading, icon, icon_button, meter, primary, sound_tile, tile};
use crate::tray::clock;
use eframe::egui::{self, Color32, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, ViewportCommand, pos2, vec2};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use swoomo_audio::{Audio, Device, Input, Stream};
use swoomo_capture::portal::{Choice, Kind, NotChosen, Portal};
use swoomo_capture::x11::{self, Monitor, Target, WindowInfo, X11};
use swoomo_capture::{Still, still};
use swoomo_control::{Server, config_folder, default_folder, lasting_command};

pub const BAR: Vec2 = vec2(660.0, 66.0);
const TIMER: f32 = 330.0;
/// Until the bar has left the screen, before a still is taken.
const VANISH: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Panel {
    Source,
    Microphone,
    Setup,
}

/// Which shortcut is waiting for new keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rebind {
    Toggle,
    Pause,
}

pub struct App {
    me: Handle,
    x11: bool,
    panel: Option<Panel>,
    monitors: Vec<Monitor>,
    windows: Vec<WindowInfo>,
    windows_at: Option<Instant>,
    window: Option<WindowInfo>,
    /// This window, which is left out of the list.
    own: Option<u32>,
    /// Wayland: show the desktop's picker next time.
    ask: bool,
    microphones: Shared<Vec<Device>>,
    meter: Option<Meter>,
    level: f32,
    too_loud: Option<Instant>,
    /// The bar is invisible until this still arrives.
    still: Option<(Instant, Option<Receiver<anyhow::Result<Still>>>)>,
    picker: Option<Picker>,
    checks: Shared<Option<Vec<Check>>>,
    shortcuts: Option<Shortcuts>,
    rebind: Option<Rebind>,
    /// Deleting takes a second click.
    sure: bool,
    size: Vec2,
    placed: bool,
}

/// Listens to the microphone while the bar is open, for the level only.
struct Meter {
    id: Option<String>,
    stream: Shared<Option<Stream>>,
}

impl Meter {
    fn start(id: Option<String>, ctx: egui::Context) -> Self {
        let stream = Shared::default();
        let (s, i): (Shared<Option<Stream>>, _) = (std::sync::Arc::clone(&stream), id.clone());
        std::thread::spawn(move || {
            let opened = Audio::connect().and_then(|a| a.record(&Input::Microphone(i), |_| {}));
            *lock(&s) = opened.ok();
            ctx.request_repaint();
        });
        Self { id, stream }
    }
}

pub fn window_icon() -> egui::IconData {
    const N: u32 = 64;
    let c = N as f32 / 2.0 - 0.5;
    let rgba = (0..N * N)
        .flat_map(|i| {
            let d = ((i % N) as f32 - c).hypot((i / N) as f32 - c);
            let ring = (1.0 - (d - 28.0).clamp(0.0, 1.0)) * (d - 17.0).clamp(0.0, 1.0);
            let [r, g, b, _] = ACCENT.to_array();
            [r, g, b, (ring * 255.0) as u8]
        })
        .collect();
    egui::IconData { rgba, width: N, height: N }
}

fn own_window(cc: &eframe::CreationContext) -> Option<u32> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext, server: Server, start: Start) -> Self {
        theme::style(&cc.egui_ctx);
        let me = engine::start(&cc.egui_ctx, server, start);
        let first = !lock(&me.settings).setup_seen;
        let mut app = Self {
            me,
            x11: on_x11(),
            panel: None,
            monitors: x11::monitors().unwrap_or_default(),
            windows: vec![],
            windows_at: None,
            window: None,
            own: own_window(cc),
            ask: false,
            microphones: Shared::default(),
            meter: None,
            level: 0.0,
            too_loud: None,
            still: None,
            picker: None,
            checks: Shared::default(),
            shortcuts: None,
            rebind: None,
            sure: false,
            size: Vec2::ZERO,
            placed: false,
        };
        app.restart_shortcuts();
        if first {
            app.open(Panel::Setup, &cc.egui_ctx);
        }
        app
    }

    fn restart_shortcuts(&mut self) {
        // Frees the old keys first.
        self.shortcuts = None;
        let (t, p) = {
            let s = lock(&self.me.settings);
            (s.toggle_key.clone(), s.pause_key.clone())
        };
        self.shortcuts = Some(Shortcuts::start(&self.me, &t, &p));
    }

    fn change(&self, f: impl FnOnce(&mut crate::settings::Settings)) {
        let mut s = lock(&self.me.settings);
        f(&mut s);
        if let Err(e) = s.save() {
            lock(&self.me.view).error = Some(format!("Your settings could not be saved: {e:#}"));
        }
    }

    fn open(&mut self, p: Panel, ctx: &egui::Context) {
        self.panel = Some(p);
        match p {
            Panel::Source => {
                self.windows_at = None;
                self.monitors = x11::monitors().unwrap_or_default();
            }
            Panel::Microphone => {
                let (list, ctx) = (self.microphones.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let found = Audio::connect().and_then(|a| a.microphones());
                    *lock(&list) = found.unwrap_or_default();
                    ctx.request_repaint();
                });
            }
            Panel::Setup => {
                let (list, ctx) = (self.checks.clone(), ctx.clone());
                *lock(&list) = None;
                std::thread::spawn(move || {
                    let found = checks(tray_host());
                    *lock(&list) = Some(found);
                    ctx.request_repaint();
                });
            }
        }
    }

    fn toggle(&mut self, p: Panel, ctx: &egui::Context) {
        if self.panel == Some(p) { self.panel = None } else { self.open(p, ctx) }
    }
}

/// Whether anything on this desktop shows tray icons.
fn tray_host() -> bool {
    let watcher = "org.kde.StatusNotifierWatcher";
    let ask = || -> Option<bool> {
        let bus = zbus::block_on(zbus::Connection::session()).ok()?;
        let p = zbus::block_on(zbus::Proxy::new(&bus, watcher, "/StatusNotifierWatcher", watcher)).ok()?;
        zbus::block_on(p.get_property("IsStatusNotifierHostRegistered")).ok()
    };
    ask().unwrap_or(false)
}

impl eframe::App for App {
    /// See-through, so the bar can have round corners.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    /// Also runs while the window is minimised.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let stage = lock(&self.me.view).stage.clone();
        let away = ctx.input(|i| i.viewport().minimized == Some(true));
        if away || !matches!(stage, Stage::Ready) || self.panel == Some(Panel::Setup) {
            self.meter = None;
        }
        // Closing the window must not end a recording.
        let busy = matches!(stage, Stage::Recording { .. } | Stage::Saving);
        if ctx.input(|i| i.viewport().close_requested()) && busy {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.place(&ctx);
        if self.choosing_area(&ctx) {
            return;
        }
        let v = lock(&self.me.view).clone();
        if !matches!(v.stage, Stage::Done(_) | Stage::Recording { .. }) {
            self.sure = false;
        }
        let small = matches!(v.stage, Stage::Recording { .. } | Stage::Saving);
        let width = if small { TIMER } else { BAR.x };
        let used = egui::Area::new(egui::Id::unique("bar")).fixed_pos(Pos2::ZERO).constrain(false).show(&ctx, |ui| {
            let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(15.0).inner_margin(8.0);
            let used = frame.show(ui, |ui| {
                ui.set_width(width - 18.0);
                let top = Rect::from_min_size(ui.max_rect().min, vec2(width - 18.0, 48.0));
                // Below everything else, so buttons get their clicks first.
                if ui.interact(top, ui.scope_id().with("move"), Sense::drag()).drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                ui.vertical(|ui| self.content(ui, &v));
            });
            used.response.rect.size()
        });
        self.resize(&ctx, vec2(width, used.inner.y.ceil()));
    }
}

impl App {
    /// The window is always as large as its content.
    fn resize(&mut self, ctx: &egui::Context, size: Vec2) {
        if (size - self.size).abs().max_elem() > 0.5 {
            self.size = size;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            ctx.request_repaint();
        }
    }

    /// Top middle of the main screen. Wayland desktops place windows themselves.
    fn place(&mut self, ctx: &egui::Context) {
        if self.placed || !self.x11 {
            return;
        }
        self.placed = true;
        ctx.send_viewport_cmd(ViewportCommand::Resizable(false));
        let Some(m) = self.monitors.iter().find(|m| m.primary).or(self.monitors.first()) else { return };
        let scale = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0);
        let (x, y) = (m.area.x as f32 + (m.area.width as f32 - BAR.x * scale) / 2.0, m.area.y as f32 + m.area.height as f32 * 0.14);
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(x / scale, y / scale)));
    }

    fn content(&mut self, ui: &mut Ui, v: &View) {
        match &v.stage {
            Stage::Ready => self.bar(ui, v),
            Stage::Opening | Stage::Countdown(_) => self.starting(ui, v),
            Stage::Recording { paused } => self.timer(ui, v, *paused),
            Stage::Saving => {
                ui.horizontal_centered(|ui| {
                    ui.set_height(48.0);
                    ui.add_space(8.0);
                    ui.add(egui::Spinner::new().size(18.0).color(ACCENT));
                    ui.label("Saving…");
                });
            }
            Stage::Done(d) => self.done(ui, d),
        }
        if let Some(e) = &v.error
            && message(ui, RED, e)
        {
            lock(&self.me.view).error = None;
        }
    }

    fn bar(&mut self, ui: &mut Ui, v: &View) {
        let ctx = ui.ctx().clone();
        let s = lock(&self.me.settings).clone();
        self.listen(&ctx, s.microphone, &s.microphone_id);
        if s.source == Source::Window && self.x11 {
            self.look_for_windows(&ctx);
        }
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            ui.spacing_mut().item_spacing.x = 3.0;
            let (r, _) = ui.allocate_exact_size(vec2(34.0, 48.0), Sense::hover());
            ui.painter().circle_stroke(r.center(), 9.0, Stroke::new(3.5, ACCENT));
            for (kind, i, name) in [(Source::Screen, Icon::Screen, "Screen"), (Source::Window, Icon::Window, "Window"), (Source::Area, Icon::Area, "Area")] {
                if tile(ui, i, name, s.source == kind, 62.0).clicked() {
                    self.choose(kind, s.source, &ctx);
                }
            }
            line(ui);
            let level = self.level;
            if sound_tile(ui, Icon::Microphone, "Mic", s.microphone, Some(level)).on_hover_text("Record your microphone").clicked() {
                self.change(|s| s.microphone = !s.microphone);
            }
            if small_button(ui, "Choose a microphone") {
                self.toggle(Panel::Microphone, &ctx);
            }
            if sound_tile(ui, Icon::Speaker, "Desktop", s.system, None).on_hover_text("Record what your computer plays").clicked() {
                self.change(|s| s.system = !s.system);
            }
            line(ui);
            if icon_button(ui, Icon::Gear, "Setup and shortcuts").clicked() {
                self.toggle(Panel::Setup, &ctx);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, "Quit").clicked() {
                    self.me.ask(Do::Quit);
                }
                ui.add_space(4.0);
                if primary(ui, "Record").clicked() {
                    self.record(&s, &ctx);
                }
            });
        });
        if !v.unfinished.is_empty() {
            self.offer_recovery(ui, v);
        }
        if self.too_loud.is_some_and(|t| t.elapsed() < Duration::from_secs(4)) {
            hint(ui, YELLOW, "Your microphone is too loud and will sound distorted. Lower it in your sound settings.");
        }
        match self.panel {
            Some(Panel::Source) => section(ui, |ui| self.sources(ui, s.source)),
            Some(Panel::Microphone) => section(ui, |ui| self.pick_microphone(ui, &s.microphone_id)),
            Some(Panel::Setup) => section(ui, |ui| self.setup(ui)),
            None => self.summary(ui, &s),
        }
    }

    /// Keeps the list fresh, and forgets the chosen window once it is closed.
    fn look_for_windows(&mut self, ctx: &egui::Context) {
        let every = Duration::from_secs(1);
        ctx.request_repaint_after(every);
        if self.windows_at.is_some_and(|t| t.elapsed() < every) {
            return;
        }
        self.windows_at = Some(Instant::now());
        self.windows = x11::windows().unwrap_or_default();
        self.windows.retain(|w| Some(w.id) != self.own);
        self.window = self.window.take().and_then(|c| self.windows.iter().find(|w| w.id == c.id).cloned());
    }

    fn choose(&mut self, kind: Source, before: Source, ctx: &egui::Context) {
        self.change(|s| s.source = kind);
        let has_area = lock(&self.me.settings).area.is_some();
        match kind {
            Source::Area if before == kind || !has_area => {
                self.panel = None;
                self.start_area(ctx);
            }
            Source::Area => self.panel = None,
            // One screen on X11 leaves nothing to choose.
            Source::Screen if self.x11 && self.monitors.len() < 2 => self.panel = None,
            _ if before == kind => self.toggle(Panel::Source, ctx),
            _ => self.open(Panel::Source, ctx),
        }
    }

    fn record(&mut self, s: &crate::settings::Settings, ctx: &egui::Context) {
        lock(&self.me.view).error = None;
        let window = self.window.as_ref().map(|w| w.id);
        if s.source == Source::Area && s.area.is_none() {
            return self.start_area(ctx);
        }
        if s.source == Source::Window && self.x11 && window.is_none() {
            return self.open(Panel::Source, ctx);
        }
        self.panel = None;
        // Frees the microphone before the recorder opens it.
        self.meter = None;
        self.me.ask(Do::Record { window, ask: std::mem::take(&mut self.ask) });
    }

    fn listen(&mut self, ctx: &egui::Context, on: bool, id: &Option<String>) {
        if !on || self.panel == Some(Panel::Setup) {
            self.meter = None;
            self.level = 0.0;
            return;
        }
        if self.meter.as_ref().is_none_or(|m| m.id != *id) {
            self.meter = Some(Meter::start(id.clone(), ctx.clone()));
        }
        let now = self.meter.as_ref().and_then(|m| lock(&m.stream).as_ref().map(Stream::level)).unwrap_or(0.0);
        if now >= 0.99 {
            self.too_loud = Some(Instant::now());
        }
        // Falls slowly, so short sounds can be seen.
        self.level = now.max(self.level * 0.8);
        ctx.request_repaint_after(Duration::from_millis(60));
    }

    fn summary(&mut self, ui: &mut Ui, s: &crate::settings::Settings) {
        let text = match s.source {
            Source::Screen => return,
            Source::Window => match &self.window {
                Some(w) => format!("Window: {}", w.title),
                None => return,
            },
            Source::Area => match s.area {
                Some(a) => format!("Area: {} × {} at {}, {}", a.rect.width, a.rect.height, a.rect.x, a.rect.y),
                None => return,
            },
        };
        section(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Change").clicked() {
                        let ctx = ui.ctx().clone();
                        if s.source == Source::Area { self.start_area(&ctx) } else { self.open(Panel::Source, &ctx) }
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(text).truncate());
                    });
                });
            });
        });
    }

    fn sources(&mut self, ui: &mut Ui, source: Source) {
        match (source, self.x11) {
            (Source::Window, true) => {
                heading(ui, "WHICH WINDOW?");
                if self.windows.is_empty() {
                    ui.label(dim("There is no open window to record."));
                }
                egui::ScrollArea::vertical().max_height(250.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for w in self.windows.clone() {
                        let on = self.window.as_ref().is_some_and(|c| c.id == w.id);
                        let title = if w.title.is_empty() { "Window without a name" } else { &w.title };
                        if choice(ui, title, on).clicked() {
                            self.window = Some(w);
                            self.panel = None;
                        }
                    }
                });
            }
            (Source::Window, false) => {
                ui.label(dim("Your desktop asks which window to record when you press Record."));
            }
            (_, true) => {
                heading(ui, "WHICH SCREEN?");
                let now = lock(&self.me.settings).monitor.clone();
                for m in self.monitors.clone() {
                    let on = now.as_ref().map_or(m.primary, |n| *n == m.name);
                    let text = format!("{}   {} × {}{}", m.name, m.area.width, m.area.height, if m.primary { "   (main)" } else { "" });
                    if choice(ui, &text, on).clicked() {
                        self.change(|s| s.monitor = Some(m.name));
                        self.panel = None;
                    }
                }
            }
            (_, false) => {
                ui.checkbox(&mut self.ask, "Choose the screen again");
                ui.label(dim("Your desktop remembers the screen you shared last."));
            }
        }
    }

    fn pick_microphone(&mut self, ui: &mut Ui, now: &Option<String>) {
        heading(ui, "WHICH MICROPHONE?");
        let list = lock(&self.microphones).clone();
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut picked = None;
        let main = list.iter().find(|d| d.is_default).map_or(String::new(), |d| format!(" ({})", d.name));
        if choice(ui, &format!("The desktop's default{main}"), now.is_none()).clicked() {
            picked = Some(None);
        }
        for d in &list {
            if choice(ui, &d.name, now.as_ref() == Some(&d.id)).clicked() {
                picked = Some(Some(d.id.clone()));
            }
        }
        if let Some(id) = picked {
            self.change(|s| (s.microphone, s.microphone_id) = (true, id));
            self.panel = None;
        }
    }

    fn setup(&mut self, ui: &mut Ui) {
        let first = !lock(&self.me.settings).setup_seen;
        if first {
            ui.label(RichText::new("Welcome to Swoomo").size(17.0).strong());
            ui.label(dim("This is what works on your desktop."));
            ui.add_space(4.0);
        }
        heading(ui, "YOUR DESKTOP");
        match lock(&self.checks).clone() {
            None => drop(ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(ACCENT));
                ui.label(dim("Checking…"));
            })),
            Some(all) => all.iter().for_each(|c| show_check(ui, c)),
        }
        ui.add_space(6.0);
        heading(ui, "SHORTCUTS");
        self.edit_shortcuts(ui);
        ui.add_space(6.0);
        heading(ui, "RECORDING");
        let mut countdown = lock(&self.me.settings).countdown;
        if ui.checkbox(&mut countdown, "Count down 3 seconds before recording").changed() {
            self.change(|s| s.countdown = countdown);
        }
        ui.label(dim("While you record a screen or an area, the bar hides, so it is not in your video."));
        if let Ok(f) = default_folder() {
            ui.horizontal(|ui| {
                ui.label(dim(format!("Recordings are saved in {}", f.display())));
                if f.is_dir() && ui.small_button("Open").clicked() {
                    self.me.ask(Do::OpenFolder(f));
                }
            });
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary(ui, if first { "Start" } else { "Done" }).clicked() {
                self.panel = None;
                self.rebind = None;
                self.change(|s| s.setup_seen = true);
                if self.shortcuts.is_none() {
                    self.restart_shortcuts();
                }
            }
        });
    }

    fn edit_shortcuts(&mut self, ui: &mut Ui) {
        let (t, p) = {
            let s = lock(&self.me.settings);
            (s.toggle_key.clone(), s.pause_key.clone())
        };
        for (which, name, keys) in [(Rebind::Toggle, "Start or stop", &t), (Rebind::Pause, "Pause or resume", &p)] {
            ui.horizontal(|ui| {
                column(ui, name, vec2(130.0, 26.0));
                let waiting = self.rebind == Some(which);
                let text = if waiting { RichText::new("Press the new keys…").color(ACCENT) } else { RichText::new(keys).monospace() };
                if ui.button(text).on_hover_text("Click to change").clicked() {
                    self.rebind = if waiting { None } else { Some(which) };
                    // Reserved keys would not reach this window.
                    self.shortcuts = None;
                }
            });
        }
        if let Some(which) = self.rebind {
            let pressed = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                    _ => None,
                })
            });
            if let Some((key, m)) = pressed {
                self.rebind = None;
                let mut keys = String::new();
                for (on, name) in [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
                    if on {
                        keys += name;
                    }
                }
                keys += key.name();
                if key != Key::Escape {
                    match crate::shortcuts::Keys::parse(&keys) {
                        Ok(k) => self.change(|s| *(if which == Rebind::Toggle { &mut s.toggle_key } else { &mut s.pause_key }) = k.to_string()),
                        Err(e) => lock(&self.me.view).error = Some(format!("{keys} cannot be a shortcut: {e:#}.")),
                    }
                }
                self.restart_shortcuts();
                if gnome::added() && !self.x11 {
                    self.add_to_gnome();
                }
            }
            return;
        }
        if self.shortcuts.is_none() {
            self.restart_shortcuts();
        }
        match self.shortcuts.as_ref().map(|s| s.way.clone()) {
            Some(Way::Working) | None => drop(ui.label(dim("They work in every app while Swoomo is open."))),
            Some(Way::InGnome) => drop(ui.horizontal(|ui| {
                ui.label(dim("They are in GNOME's keyboard settings."));
                if ui.small_button("Remove them").clicked() {
                    self.report(gnome::remove());
                    self.restart_shortcuts();
                }
            })),
            Some(Way::AddToGnome) => {
                ui.label(dim("On Wayland, only GNOME itself can offer shortcuts. Swoomo can add these two to GNOME's keyboard settings. Your own shortcuts stay as they are."));
                if ui.button("Add them to GNOME").clicked() {
                    self.add_to_gnome();
                    self.restart_shortcuts();
                }
            }
            Some(Way::ByHand) => {
                let command = format!("\"{}\" record toggle", lasting_command().display());
                ui.label(dim("This desktop gives apps no shortcuts. In its keyboard settings, you can add one that runs this command:"));
                ui.horizontal(|ui| {
                    if ui.small_button("Copy").clicked() {
                        ui.ctx().copy_text(command.clone());
                    }
                    ui.add(egui::Label::new(RichText::new(&command).monospace().size(11.0).color(DIM)).truncate());
                });
            }
            Some(Way::Failed(why)) => drop(ui.label(RichText::new(why).color(YELLOW))),
        }
    }

    fn add_to_gnome(&self) {
        let (t, p) = {
            let s = lock(&self.me.settings);
            (s.toggle_key.clone(), s.pause_key.clone())
        };
        self.report(gnome::add(&t, &p));
    }

    fn report(&self, r: anyhow::Result<()>) {
        if let Err(e) = r {
            lock(&self.me.view).error = Some(format!("{e:#}"));
        }
    }

    fn offer_recovery(&mut self, ui: &mut Ui, v: &View) {
        section(ui, |ui| {
            for p in v.unfinished.iter().take(3) {
                ui.horizontal(|ui| {
                    let name = p.file_stem().unwrap_or_default().to_string_lossy();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Not now").clicked() {
                            self.me.ask(Do::IgnoreUnfinished);
                        }
                        if ui.button(RichText::new("Recover").color(ACCENT)).clicked() {
                            self.me.ask(Do::Recover(p.clone()));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(format!("“{name}” was interrupted.")).truncate());
                        });
                    });
                });
            }
        });
    }

    fn starting(&mut self, ui: &mut Ui, v: &View) {
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            ui.add_space(8.0);
            match v.stage {
                Stage::Countdown(left) => {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(42.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 20.0, ACCENT);
                    let n = (left.ceil() as u32).max(1).to_string();
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n, FontId::proportional(24.0), BG);
                    ui.vertical(|ui| {
                        ui.add_space(3.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new("Get ready").strong());
                        ui.label(dim(self.how_to_stop(v.hidden)));
                    });
                }
                _ => {
                    ui.add(egui::Spinner::new().size(18.0).color(ACCENT));
                    ui.label(if self.x11 { "Opening the screen and sound…" } else { "Waiting for your desktop. It may ask what to share." });
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                if ui.button("Cancel").clicked() {
                    self.me.ask(Do::Cancel);
                }
            });
        });
    }

    fn how_to_stop(&self, hidden: bool) -> String {
        let keys = lock(&self.me.settings).toggle_key.clone();
        let works = self.shortcuts.as_ref().is_some_and(|s| matches!(s.way, Way::Working | Way::InGnome));
        match (hidden, works) {
            (false, _) => "Press Stop when you are done.".into(),
            (true, true) => format!("This bar hides. Stop with {keys}, or open Swoomo again."),
            (true, false) => "This bar hides. To stop, open Swoomo again, or use its tray icon.".into(),
        }
    }

    fn timer(&mut self, ui: &mut Ui, v: &View, paused: bool) {
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 48.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 6.0, if paused { YELLOW } else { RED });
            ui.label(RichText::new(clock(v.seconds)).monospace().size(19.0));
            let (r, _) = ui.allocate_exact_size(vec2(56.0, 48.0), Sense::hover());
            for (i, l) in [v.microphone, v.system].into_iter().flatten().enumerate() {
                let bar = Rect::from_min_size(pos2(r.left() + 4.0, r.center().y - 5.0 + i as f32 * 8.0), vec2(48.0, 4.0));
                meter(ui.painter(), bar, l);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if icon_button(ui, Icon::Close, "Delete this recording").clicked() {
                    self.sure = !self.sure;
                }
                let (r, stop) = ui.allocate_exact_size(vec2(40.0, 34.0), Sense::click());
                ui.painter().rect_filled(r, 9.0, if stop.hovered() { RED.gamma_multiply(0.85) } else { RED });
                icon(ui.painter(), Icon::Stop, r.center(), 18.0, Color32::WHITE);
                stop.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Stop"));
                if stop.on_hover_text("Stop and save").clicked() {
                    self.me.ask(Do::Stop);
                }
                let (i, text) = if paused { (Icon::Play, "Resume") } else { (Icon::Pause, "Pause") };
                if icon_button(ui, i, text).clicked() {
                    self.me.ask(Do::TogglePause);
                }
            });
        });
        if self.sure {
            section(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(28.0);
                    ui.label("Delete this recording?");
                    if ui.button(RichText::new("Delete").color(RED)).clicked() {
                        self.sure = false;
                        self.me.ask(Do::Discard);
                    }
                    if ui.button("Keep").clicked() {
                        self.sure = false;
                    }
                });
            });
        }
        if let Some(w) = v.warnings.first() {
            hint(ui, YELLOW, w);
        }
    }

    fn done(&mut self, ui: &mut Ui, d: &Done) {
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 14.0, GREEN.gamma_multiply(0.18));
            icon(ui.painter(), Icon::Check, r.center(), 17.0, GREEN);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(d.project.file_stem().unwrap_or_default().to_string_lossy()).strong());
                ui.label(dim(format!("Saved, {}", clock(d.seconds))));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, "Quit").clicked() {
                    self.me.ask(Do::Quit);
                }
                if ui.button("New recording").clicked() {
                    self.me.ask(Do::Dismiss);
                }
            });
        });
        if let Some(n) = &d.note {
            hint(ui, YELLOW, n);
        }
        section(ui, |ui| match &d.mp4 {
            Mp4::Working(p) => drop(ui.horizontal(|ui| {
                ui.set_height(30.0);
                ui.label("Saving the MP4");
                ui.add(egui::ProgressBar::new(*p).desired_width(360.0).fill(ACCENT).text(RichText::new(format!("{:.0}%", p * 100.0)).color(TEXT)));
                if ui.button("Cancel").clicked() {
                    self.me.ask(Do::Cancel);
                }
            })),
            Mp4::Saved(path) => {
                ui.horizontal(|ui| {
                    if primary(ui, "Play the video").clicked() {
                        self.me.ask(Do::OpenFolder(path.clone()));
                    }
                    self.folder_and_delete(ui, d);
                });
                ui.label(dim(format!("Saved as {}", path.display())));
            }
            other => {
                if let Mp4::Failed(why) = other {
                    ui.label(RichText::new(format!("The MP4 could not be saved: {why}")).color(RED));
                }
                ui.horizontal(|ui| {
                    if primary(ui, "Save MP4").clicked() {
                        self.me.ask(Do::SaveMp4);
                    }
                    self.folder_and_delete(ui, d);
                });
            }
        });
    }

    fn folder_and_delete(&mut self, ui: &mut Ui, d: &Done) {
        if ui.button("Open folder").clicked()
            && let Some(p) = d.project.parent()
        {
            self.me.ask(Do::OpenFolder(p.to_owned()));
        }
        if !self.sure {
            self.sure = ui.button("Delete").clicked();
            return;
        }
        if ui.button(RichText::new("Delete for good").color(RED)).clicked() {
            self.sure = false;
            self.me.ask(Do::Delete);
        }
        if ui.button("Keep").clicked() {
            self.sure = false;
        }
        if matches!(d.mp4, Mp4::Saved(_)) {
            ui.label(dim("The MP4 stays."));
        }
    }

    fn start_area(&mut self, ctx: &egui::Context) {
        self.still = Some((Instant::now(), None));
        self.meter = None;
        ctx.request_repaint();
    }

    /// Takes the still and shows the picker. The bar draws nothing meanwhile.
    fn choosing_area(&mut self, ctx: &egui::Context) -> bool {
        if let Some((since, got)) = &mut self.still {
            ctx.request_repaint_after(Duration::from_millis(30));
            match got {
                None if since.elapsed() < VANISH => {}
                None => *got = Some(take_still(lock(&self.me.settings).monitor.clone(), self.x11, ctx.clone())),
                Some(rx) => match rx.try_recv() {
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    result => {
                        self.still = None;
                        match result.unwrap_or_else(|_| Err(anyhow::anyhow!("the picture of your screen did not arrive"))) {
                            Ok(s) => {
                                let last = lock(&self.me.settings).area;
                                self.picker = Some(Picker::new(ctx, &s, last, self.monitor_corner(ctx)));
                                ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(true));
                            }
                            Err(e) if e.is::<NotChosen>() => {}
                            Err(e) => lock(&self.me.view).error = Some(format!("{e:#}")),
                        }
                    }
                },
            }
        }
        if let Some(p) = &mut self.picker {
            let answer = p.show(ctx);
            if let Some(a) = answer {
                self.picker = None;
                ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                if let Answer::Area(a) = a {
                    self.change(|s| (s.area, s.source) = (Some(a), Source::Area));
                }
                ctx.request_repaint();
            }
        }
        self.still.is_some() || self.picker.is_some()
    }

    fn monitor_corner(&self, ctx: &egui::Context) -> Option<Pos2> {
        let name = lock(&self.me.settings).monitor.clone();
        let m = self.monitors.iter().find(|m| Some(&m.name) == name.as_ref()).or(self.monitors.iter().find(|m| m.primary))?;
        let scale = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0);
        Some(pos2(m.area.x as f32 / scale, m.area.y as f32 / scale))
    }
}

fn take_still(monitor: Option<String>, x11: bool, ctx: egui::Context) -> Receiver<anyhow::Result<Still>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let take = || {
            if x11 {
                still(X11::connect(Target::Monitor(monitor))?)
            } else {
                still(Portal::connect(&Choice { kind: Kind::Screen, ask: false, memory: config_folder()? })?)
            }
        };
        let _ = tx.send(take());
        ctx.request_repaint();
    });
    rx
}

fn show_check(ui: &mut Ui, c: &Check) {
    let color = match c.level {
        Level::Good => GREEN,
        Level::Limited => YELLOW,
        Level::Missing => RED,
    };
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 18.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, color);
        column(ui, c.name, vec2(72.0, 17.0));
        ui.vertical(|ui| {
            ui.add(egui::Label::new(dim(&c.text)).wrap());
            if let Some(command) = &c.command {
                ui.horizontal(|ui| {
                    if ui.small_button("Copy the command").clicked() {
                        ui.ctx().copy_text(command.clone());
                    }
                    ui.add(egui::Label::new(RichText::new(command).monospace().size(11.0).color(DIM)).truncate());
                });
            }
        });
    });
}

/// A name at the left of a row, as wide as the others.
fn column(ui: &mut Ui, text: &str, size: Vec2) {
    let (r, label) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, text, FontId::proportional(13.0), TEXT);
    label.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
}

fn line(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(13.0, 48.0), Sense::hover());
    ui.painter().vline(r.center().x, r.top() + 10.0..=r.bottom() - 10.0, Stroke::new(1.0, LINE));
}

fn small_button(ui: &mut Ui, text: &str) -> bool {
    let (r, b) = ui.allocate_exact_size(vec2(18.0, 48.0), Sense::click());
    if b.hovered() {
        ui.painter().rect_filled(r.shrink2(vec2(0.0, 8.0)), 6.0, RAISED);
    }
    icon(ui.painter(), Icon::Down, r.center(), 13.0, if b.hovered() || b.has_focus() { TEXT } else { DIM });
    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    b.on_hover_text(text).clicked()
}

/// A part below the bar.
fn section(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.add_space(2.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, LINE));
    egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

fn hint(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
    });
}

/// Returns true when the user closes it.
fn message(ui: &mut Ui, color: Color32, text: &str) -> bool {
    let mut close = false;
    section(ui, |ui| {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = icon_button(ui, Icon::Close, "Close this message").clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                });
            });
        });
    });
    close
}

//! U8. The window with all projects, in a process of its own. A second start brings
//! the first one to the front.

pub mod list;
mod show;

use crate::engine::{self, Opened, Shared, Work, lock, on_x11};
use crate::icons::{Icon, icon};
use crate::logo;
use crate::manage::{self, Naming, why_not};
use crate::settings::{self, Order, Settings};
use crate::settings_window::{self, Page, SettingsWindow, amount, place_name, waiting};
use crate::theme::{self, button, choice, colors, cut_off, dim, focus_ring, icon_button, medium, named, primary_with, quiet, sheet, strong, title};
use crate::update::{self, Step, Updates};
use crate::videos::{Found, Search};
use crate::words::{self, bar, editor, projects as w, reason, settings as texts, why};
use eframe::egui::{self, Align, Color32, FocusDirection, FontId, Key, Label, Layout, Margin, Modifiers, Popup, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, ViewportCommand, ViewportId, pos2, vec2};
pub use list::when_was;
use list::{List, One, sorted};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::TryRecvError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use swoomo_control::{Server, recordings_folder};
use swoomo_export::{No, Trashed, name_of};

pub const SIZE: Vec2 = vec2(1120.0, 720.0);
/// U4.
pub const LEAST_SIZE: Vec2 = vec2(720.0, 480.0);
/// The heights of the rows at the top and at the bottom.
const TOP: f32 = 56.0;
const BOTTOM: f32 = 42.0;
/// How long one can bring something back with the button.
const UNDO: Duration = Duration::from_secs(12);
/// An editor needs a moment until it is there. A second one for the same project
/// must not open meanwhile.
const OPENS: Duration = Duration::from_secs(3);

/// What it says at the bottom. An error stays until someone closes it.
struct Message {
    text: String,
    until: Option<Instant>,
    undo: bool,
    /// U10. Something went wrong that others may want to know.
    report: bool,
}

/// Where a key goes from this one, with the last one and how many stand side by side.
type Way = fn(usize, usize, usize) -> usize;

/// What can be done with a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Open,
    Rename,
    Folder,
    Trash,
}

pub struct Projects {
    settings: Shared<Settings>,
    list: List,
    /// What shows, in its order, and what that depends on.
    shown: Vec<One>,
    from: Option<(Arc<Vec<One>>, Order, String)>,
    /// What someone looks for.
    wanted: String,
    /// The field for that has the keyboard.
    finding: bool,
    chosen: Option<PathBuf>,
    /// The chosen one gets the keyboard, and is scrolled to where it can be seen.
    go_there: bool,
    /// How many stand side by side.
    columns: usize,
    naming: Option<(PathBuf, Naming)>,
    /// What went to the trash, the last one at the end.
    gone: Vec<Trashed>,
    /// Asks before this one is deleted for good.
    sure: Option<PathBuf>,
    message: Option<Message>,
    /// U10. Only for a report: this window has no button for the settings.
    settings_window: Option<SettingsWindow>,
    /// U9. And whether "What is new" is open.
    updates: Updates,
    news: bool,
    search: Search,
    import: Option<Work<Opened>>,
    /// Nothing may end this program now.
    busy: Arc<AtomicBool>,
    opened: Option<(PathBuf, Instant)>,
    /// The title of the window, in the language of now.
    title: &'static str,
    stats: Option<Stats>,
}

/// Brings the window to the front when Swoomo starts it once more. Wayland allows
/// that only to new windows, so there the program begins again.
fn serve(server: Server, ctx: egui::Context, busy: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new().name("socket".into()).spawn(move || {
        loop {
            let Some(q) = server.next() else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let known = q.command == "show";
            q.answer(&if known { serde_json::json!({ "ok": true }) } else { serde_json::json!({ "error": "unknown command" }) });
            if !known {
                continue;
            }
            let here = ctx.input_for(ViewportId::ROOT, |i| i.viewport().focused) == Some(true);
            if !on_x11() && !here && !busy.load(Relaxed) {
                use std::os::unix::process::CommandExt;
                let _ = crate::desktop::this_app().arg("--projects").exec();
            }
            for c in [ViewportCommand::Minimized(false), ViewportCommand::Focus] {
                ctx.send_viewport_cmd_to(ViewportId::ROOT, c);
            }
            ctx.request_repaint();
        }
    });
}

/// Counts pictures for tests, with SWOOMO_STATS set.
struct Stats {
    since: Instant,
    last: Instant,
    frames: u32,
    /// The longest time between two of them, and for drawing one.
    wait: Duration,
    work: Duration,
}

impl Stats {
    fn count(&mut self, work: Duration) {
        (self.frames, self.wait, self.work) = (self.frames + 1, self.wait.max(self.last.elapsed()), self.work.max(work));
        self.last = Instant::now();
        if self.since.elapsed() >= Duration::from_secs(1) {
            println!("projects: {:.1} pictures a second, longest wait {:.0} ms, longest work {:.1} ms", self.frames as f32 / self.since.elapsed().as_secs_f32(), self.wait.as_secs_f32() * 1000.0, self.work.as_secs_f32() * 1000.0);
            (self.since, self.frames, self.wait, self.work) = (Instant::now(), 0, Duration::ZERO, Duration::ZERO);
        }
    }
}

/// "3:05", or "1:02:03".
fn length(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn order_name(o: Order) -> &'static str {
    match o {
        Order::Newest => w().newest,
        Order::Name => w().by_name,
        Order::Longest => w().longest,
        Order::Largest => w().largest,
    }
}

const ORDERS: [Order; 4] = [Order::Newest, Order::Name, Order::Longest, Order::Largest];

/// What the row at the top has room for.
#[derive(Clone, Copy)]
struct Fit {
    title: bool,
    /// The word before what they are sorted by.
    sort: bool,
    /// Names on both buttons at the right.
    video: bool,
    record: bool,
}

/// The first one goes first when there is less room.
const FITS: [Fit; 5] = [
    Fit { title: true, sort: true, video: true, record: true },
    Fit { title: true, sort: false, video: true, record: true },
    Fit { title: true, sort: false, video: false, record: true },
    Fit { title: false, sort: false, video: false, record: true },
    Fit { title: false, sort: false, video: false, record: false },
];
/// How wide the field for searching is.
const FIND: std::ops::RangeInclusive<f32> = 150.0..=260.0;
/// Between the things in that row.
const GAP: f32 = 8.0;
/// The switch between cards and the list.
const VIEWS: f32 = 70.0;

impl Fit {
    /// How wide all of the row is, without the field for searching.
    fn width(self, wide: &impl Fn(&str, FontId) -> f32) -> f32 {
        let order = ORDERS.iter().map(|o| wide(order_name(*o), medium(12.5))).fold(0.0, f32::max);
        let title = if self.title { wide(w().title, strong(15.0)) + GAP } else { 0.0 };
        let sort = if self.sort { wide(w().sort, FontId::proportional(12.5)) + 6.0 } else { 0.0 };
        let video = if self.video { wide(bar().open_video, medium(12.5)) + 46.0 } else { 34.0 };
        let record = if self.record { wide(editor().new_recording, strong(12.5)) + 45.0 } else { 34.0 };
        26.0 + title + order + 44.0 + sort + VIEWS + video + record + 6.0 * GAP
    }

    fn of(room: f32, wide: &impl Fn(&str, FontId) -> f32) -> Self {
        FITS.into_iter().find(|f| f.width(wide) + FIND.start() <= room).unwrap_or(FITS[4])
    }
}

impl Projects {
    pub fn new(cc: &eframe::CreationContext, server: Server) -> Self {
        let settings: Shared<Settings> = Arc::new(Mutex::new(Settings::load()));
        theme::style(&cc.egui_ctx, lock(&settings).theme);
        crate::places::watch_projects(&cc.egui_ctx);
        let (mine, ctx) = (settings.clone(), cc.egui_ctx.clone());
        settings::watch(move |s| {
            *lock(&mine) = s;
            ctx.request_repaint();
        });
        let busy = Arc::new(AtomicBool::new(false));
        serve(server, cc.egui_ctx.clone(), busy.clone());
        let updates = Updates::start(&cc.egui_ctx, Some(&["--projects"]), Some(settings.clone()));
        Self {
            settings,
            list: List::start(&cc.egui_ctx),
            shown: vec![],
            from: None,
            wanted: String::new(),
            finding: false,
            chosen: None,
            go_there: false,
            columns: 1,
            naming: None,
            gone: vec![],
            sure: None,
            message: None,
            settings_window: None,
            updates,
            news: false,
            search: Search::No,
            import: None,
            busy,
            opened: None,
            title: w().title,
            stats: std::env::var_os("SWOOMO_STATS").map(|_| Stats { since: Instant::now(), last: Instant::now(), frames: 0, wait: Duration::ZERO, work: Duration::ZERO }),
        }
    }

    fn change(&mut self, f: impl FnOnce(&mut Settings)) {
        let saved = lock(&self.settings).change(f);
        if let Err(e) = saved {
            self.fail((bar().not_saved)(&why(&e)));
        }
    }

    fn fail(&mut self, text: String) {
        self.message = Some(Message { text: engine::sentence(&text), until: None, undo: false, report: true });
    }

    /// Nobody needs a report about a name that is taken.
    fn refuse(&mut self, no: &No, name: &str, new: &str) {
        self.fail(why_not(no, name, new));
        if let Some(m) = &mut self.message {
            m.report = matches!(no, No::Failed(_));
        }
    }

    /// It stays long enough to be read.
    fn note(&mut self, text: String) {
        let long = Duration::from_millis(3000 + 60 * text.chars().count() as u64);
        self.message = Some(Message { text, until: Some(Instant::now() + long), undo: false, report: false });
    }

    /// Takes over what has changed in the folders and in the settings.
    fn follow(&mut self) {
        let order = lock(&self.settings).projects_order;
        let Some(all) = self.list.all() else { return };
        if self.from.as_ref().is_some_and(|(a, o, t)| Arc::ptr_eq(a, &all) && *o == order && *t == self.wanted) {
            return;
        }
        let before = self.place();
        self.shown = sorted(&all, order, &self.wanted);
        self.from = Some((all, order, self.wanted.clone()));
        // It is gone: the one that took its place is chosen now.
        if self.chosen.is_some() && self.place().is_none() {
            let next = before.map(|i| i.min(self.shown.len().saturating_sub(1))).and_then(|i| self.shown.get(i));
            self.chosen = next.map(|o| o.path.clone());
            self.go_there = self.wanted.is_empty();
        }
    }

    /// Which one is chosen.
    fn place(&self) -> Option<usize> {
        let path = self.chosen.as_ref()?;
        self.shown.iter().position(|o| o.path == *path)
    }

    fn choose(&mut self, ctx: &egui::Context, i: usize) {
        // egui would go one further with the same key, to another control.
        ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
        if let Some(o) = self.shown.get(i) {
            self.chosen = Some(o.path.clone());
            self.go_there = true;
        }
    }

    /// Something else has the keyboard, or lies in front.
    fn covered(&self, ctx: &egui::Context) -> bool {
        self.sure.is_some() || self.news || self.import.is_some() || matches!(self.search, Search::Here(_)) || self.settings_window.is_some() || self.naming.is_some() || ctx.text_edit_focused() || Popup::is_any_open(ctx)
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let with = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if self.covered(ctx) {
            // From the field for searching down to what was found.
            if ctx.memory(|m| m.has_focus(find_id())) && self.naming.is_none() && (with(Modifiers::NONE, Key::ArrowDown) || with(Modifiers::NONE, Key::Enter)) {
                self.choose(ctx, 0);
            }
            return;
        }
        if with(Modifiers::COMMAND, Key::F) {
            ctx.memory_mut(|m| m.request_focus(find_id()));
        }
        if with(Modifiers::COMMAND, Key::Z) {
            self.bring_back();
        }
        // Not for a button that Tab has reached.
        let on = ctx.memory(|m| m.focused());
        if on.is_some_and(|f| self.chosen.as_ref().is_none_or(|c| f != card_id(c))) {
            return;
        }
        let (now, last) = (self.place(), self.shown.len().saturating_sub(1));
        let row = self.columns;
        let ways: [(Key, Way); 6] = [
            (Key::ArrowRight, |i, last, _| (i + 1).min(last)),
            (Key::ArrowLeft, |i, _, _| i.saturating_sub(1)),
            // In the last row, there may be nothing right below.
            (Key::ArrowDown, |i, last, row| if i / row < last / row { (i + row).min(last) } else { i }),
            (Key::ArrowUp, |i, _, row| if i >= row { i - row } else { i }),
            (Key::Home, |_, _, _| 0),
            (Key::End, |_, last, _| last),
        ];
        for (key, to) in ways {
            if with(Modifiers::NONE, key) {
                self.choose(ctx, now.map_or(if key == Key::End { last } else { 0 }, |i| to(i, last, row)));
                return;
            }
        }
        let Some(path) = self.chosen.clone().filter(|_| now.is_some()) else { return };
        if on.is_none() && with(Modifiers::NONE, Key::Enter) {
            self.act(Act::Open, &path);
        } else if with(Modifiers::NONE, Key::F2) {
            self.act(Act::Rename, &path);
        } else if with(Modifiers::NONE, Key::Delete) {
            self.act(Act::Trash, &path);
        }
    }

    fn act(&mut self, what: Act, path: &Path) {
        self.chosen = Some(path.to_owned());
        match what {
            Act::Open => self.open(path),
            Act::Rename => {
                self.naming = Some((path.to_owned(), Naming::new(path)));
                self.go_there = true;
            }
            Act::Folder => {
                let folder = path.parent().unwrap_or(path);
                if let Err(e) = crate::desktop::open(folder) {
                    self.fail(why(&e));
                }
            }
            Act::Trash => self.throw_away(path),
        }
    }

    fn open(&mut self, path: &Path) {
        if self.opened.as_ref().is_some_and(|(p, t)| p == path && t.elapsed() < OPENS) {
            return;
        }
        // Two editors would overwrite what the other one saves.
        if swoomo_export::in_use(path) {
            return self.note((w().is_open)(&name_of(path)));
        }
        match crate::editor::open(path) {
            Ok(()) => self.opened = Some((path.to_owned(), Instant::now())),
            Err(e) => self.fail(why(&e)),
        }
    }

    fn rename(&mut self, path: &Path, new: &str) {
        match manage::rename(path, new) {
            Ok(p) => {
                self.list.renamed(path, p.dir());
                (self.chosen, self.go_there, self.naming, self.message) = (Some(p.dir().to_owned()), true, None, None);
            }
            Err(no) => {
                self.refuse(&no, &name_of(path), new);
                if let Some((_, n)) = &mut self.naming {
                    n.refuse();
                }
            }
        }
    }

    fn throw_away(&mut self, path: &Path) {
        match manage::throw_away(path) {
            Ok(Some(t)) => {
                self.message = Some(Message { text: (w().in_trash)(&name_of(path)), until: Some(Instant::now() + UNDO), undo: true, report: false });
                self.gone.push(t);
                self.list.gone(path);
            }
            Ok(None) => self.sure = Some(path.to_owned()),
            Err(no) => self.refuse(&no, &name_of(path), ""),
        }
    }

    fn bring_back(&mut self) {
        let Some(t) = self.gone.pop() else { return };
        self.message = None;
        match t.restore() {
            Ok(p) => {
                (self.chosen, self.go_there) = (Some(p.dir().to_owned()), true);
                // Otherwise nobody would see it.
                self.wanted.clear();
                self.from = None;
                self.list.look_again();
            }
            Err(no) => {
                let name = name_of(&t.from);
                self.refuse(&no, &name, &name);
                self.gone.push(t);
            }
        }
    }

    /// R17. A video of this computer becomes a project.
    fn follow_import(&mut self, ctx: &egui::Context) {
        match self.search.follow() {
            Some(Found::Video(v)) => self.start_import(v),
            Some(Found::NoWindow) => self.search = Search::here(ctx),
            None => {}
        }
        self.busy.store(self.import.is_some() || self.naming.is_some(), Relaxed);
        self.updates.may_restart(self.import.is_none());
        let Some(i) = &self.import else { return };
        let r = match i.result.try_recv() {
            Err(TryRecvError::Empty) => return ctx.request_repaint_after(Duration::from_millis(80)),
            r => r.ok(),
        };
        let cancelled = i.is_cancelled();
        self.import = None;
        match r {
            Some(Ok(o)) if cancelled => drop(engine::delete(&o.project)),
            Some(Ok(o)) => {
                engine::dress_video(&o.project, &lock(&self.settings).new_look.clone());
                (self.chosen, self.go_there) = (Some(o.project.clone()), true);
                self.wanted.clear();
                self.list.look_again();
                self.open(&o.project);
                if let Some(n) = o.note {
                    self.note(engine::sentence(&n));
                }
            }
            Some(Err(_)) if cancelled => {}
            Some(Err(why)) => self.fail(why),
            None => self.fail(reason("a thread crashed while opening the video")),
        }
    }

    fn start_import(&mut self, video: PathBuf) {
        self.message = None;
        match engine::import(video) {
            Ok(i) => self.import = Some(i),
            Err(e) => self.fail(why(&e)),
        }
    }

    fn new_recording(&mut self) {
        match crate::desktop::this_app().spawn() {
            // Not waiting for it leaves a trace in the process list.
            Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
            Err(e) => self.fail((editor().not_opened)(&why(&e.into()))),
        }
    }

    fn top(&mut self, ui: &mut Ui) {
        let p = ui.painter().clone();
        let wide = |t: &str, f: FontId| p.layout_no_wrap(t.into(), f, Color32::WHITE).size().x;
        let room = ui.available_width();
        let fit = Fit::of(room, &wide);
        let find = (room - fit.width(&wide)).clamp(60.0, *FIND.end());
        ui.spacing_mut().item_spacing.x = GAP;
        ui.horizontal_centered(|ui| {
            logo::show(ui, 26.0, None);
            if fit.title {
                title(ui, w().title);
            }
            self.find(ui, find);
            self.order(ui, fit.sort);
            self.views(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_with(ui, Icon::Record, editor().new_recording, fit.record).clicked() {
                    self.new_recording();
                }
                let r = if fit.video { theme::labelled(ui, Icon::OpenVideo, bar().open_video) } else { icon_button(ui, Icon::OpenVideo, bar().open_video) };
                if r.clicked() {
                    self.search.start(ui.ctx());
                }
            });
        });
    }

    fn find(&mut self, ui: &mut Ui, width: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
        let c = colors();
        let on = ui.memory(|m| m.has_focus(find_id()));
        ui.painter().rect(rect, 9.0, c.field, Stroke::new(if on { 1.5 } else { 1.0 }, if on { c.accent } else { c.line }), StrokeKind::Inside);
        icon(ui.painter(), Icon::Find, rect.left_center() + vec2(18.0, 0.0), 16.0, c.dim);
        let some = !self.wanted.is_empty();
        let place = rect.with_min_x(rect.left() + 30.0).with_max_x(rect.right() - if some { 32.0 } else { 6.0 });
        // egui has taken the keyboard away from the field before this.
        let clear = std::mem::take(&mut self.finding) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let edit = TextEdit::singleline(&mut self.wanted).id(find_id()).hint_text(w().search).char_limit(100).frame(egui::Frame::NONE).margin(Margin::symmetric(4, 0)).align(egui::Align2::LEFT_CENTER).desired_width(place.width());
        let r = ui.put(place, edit);
        self.finding = r.has_focus();
        let (ready, text) = (r.enabled(), self.wanted.clone());
        r.widget_info(|| egui::WidgetInfo { label: Some(w().search.into()), ..egui::WidgetInfo::text_edit(ready, "", &text, "") });
        let x = some && ui.scope_builder(egui::UiBuilder::new().max_rect(rect.with_min_x(rect.right() - 30.0)).layout(Layout::left_to_right(Align::Center)), |ui| theme::small_button(ui, Icon::Close, w().clear, 26.0, 14.0)).inner.clicked();
        if clear || x {
            self.wanted.clear();
        }
    }

    fn order(&mut self, ui: &mut Ui, word: bool) {
        let c = colors();
        let now = lock(&self.settings).projects_order;
        let before = ui.painter().layout_no_wrap(if word { w().sort.into() } else { String::new() }, FontId::proportional(12.5), c.dim);
        let text = ui.painter().layout_no_wrap(order_name(now).into(), medium(12.5), c.text);
        let gap = if word { before.size().x + 6.0 } else { 0.0 };
        let (rect, r) = ui.allocate_exact_size(vec2(gap + text.size().x + 44.0, 32.0), Sense::click());
        ui.painter().rect_filled(rect, 9.0, c.under(&r));
        let left = rect.left_center() + vec2(13.0, 0.0);
        ui.painter().galley(left - vec2(0.0, before.size().y / 2.0), before, c.dim);
        ui.painter().galley(left + vec2(gap, -text.size().y / 2.0), text, c.text);
        icon(ui.painter(), Icon::Down, rect.right_center() - vec2(18.0, 0.0), 14.0, c.text);
        named(&r, &format!("{} {}", w().sort, order_name(now)), None);
        focus_ring(ui, &r, 9);
        let new = theme::list_of(ui, &r, 5.0, |ui| {
            let widest = ORDERS.iter().map(|o| ui.painter().layout_no_wrap(order_name(*o).into(), FontId::proportional(13.0), c.text).size().x).fold(0.0, f32::max);
            ui.set_width((widest + 56.0).max(150.0));
            ui.spacing_mut().item_spacing.y = 1.0;
            ORDERS.into_iter().filter(|o| choice(ui, order_name(*o), *o == now).clicked()).last()
        });
        if let Some(o) = new.flatten() {
            self.change(|s| s.projects_order = o);
        }
    }

    /// Cards or a list.
    fn views(&mut self, ui: &mut Ui) {
        let c = colors();
        let now = lock(&self.settings).projects_list;
        let (rect, row) = ui.allocate_exact_size(vec2(VIEWS, 32.0), Sense::hover());
        ui.painter().rect(rect, 9.0, c.field, Stroke::new(1.0, c.line), StrokeKind::Inside);
        for (list, i, name) in [(false, Icon::Cards, w().cards), (true, Icon::Menu, w().list)] {
            let part = Rect::from_min_size(rect.min + vec2(if list { VIEWS / 2.0 } else { 3.0 }, 3.0), vec2(VIEWS / 2.0 - 3.0, 26.0));
            let r = ui.interact(part, row.id.with(list), Sense::click());
            let on = list == now;
            if on {
                ui.painter().rect_filled(part, 7.0, c.raised);
            }
            icon(ui.painter(), i, part.center(), 16.0, if on || r.hovered() { c.text } else { c.dim });
            named(&r, name, Some(on));
            focus_ring(ui, &r, 7);
            if r.on_hover_text(name).clicked() && !on {
                self.change(|s| s.projects_list = list);
                self.go_there = self.chosen.is_some();
            }
        }
    }

    fn bottom(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            if self.from.is_some() {
                ui.label(RichText::new((w().count)(self.shown.len())).font(medium(12.0)));
                let size: u64 = self.shown.iter().filter_map(|o| o.size).sum();
                if size > 0 {
                    ui.label(dim(amount(size)));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let Some(folder) = recordings_folder().ok().filter(|f| f.is_dir()) else { return };
                let name = place_name(&folder);
                let g = cut_off(ui, &name, medium(12.0), colors().text, (ui.available_width() - 50.0).max(40.0));
                let short = g.elided;
                let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 40.0, 30.0), Sense::click());
                if r.hovered() {
                    ui.painter().rect_filled(rect, 8.0, colors().hover);
                }
                icon(ui.painter(), Icon::Folder, rect.left_center() + vec2(17.0, 0.0), 16.0, colors().text);
                ui.painter().galley(rect.left_center() + vec2(31.0, -g.size().y / 2.0), g, colors().text);
                named(&r, &format!("{}: {name}", bar().open_folder), None);
                focus_ring(ui, &r, 8);
                let r = r.on_hover_text(if short { &name } else { bar().open_folder });
                if r.clicked()
                    && let Err(e) = crate::desktop::open(&folder)
                {
                    self.fail(why(&e));
                }
            });
        });
    }

    /// Where there is no trash.
    fn ask(&mut self, ctx: &egui::Context) {
        let Some(path) = self.sure.clone() else { return };
        let import = self.shown.iter().any(|o| o.path == path && o.import);
        let m = egui::Modal::new(egui::Id::unique("delete")).frame(sheet(ctx)).show(ctx, |ui| {
            ui.set_width(340.0);
            title(ui, bar().delete_question);
            ui.add(Label::new(RichText::new(name_of(&path)).font(medium(12.5))).wrap());
            ui.add(Label::new(dim(w().no_trash)).wrap());
            ui.add(Label::new(dim(if import { editor().remove_about } else { editor().delete_exports })).wrap());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add(egui::Button::new(RichText::new(bar().delete_for_good).color(colors().red)).min_size(vec2(0.0, 32.0))).clicked() {
                    self.sure = None;
                    match engine::delete(&path) {
                        Ok(()) => {
                            self.list.gone(&path);
                            self.note((w().gone)(&name_of(&path)));
                        }
                        Err(e) => self.fail(why(&e)),
                    }
                }
                if button(ui, bar().keep).clicked() {
                    self.sure = None;
                }
            });
        });
        if m.should_close() {
            self.sure = None;
        }
    }

    /// R17. The dialogs for a video of this computer.
    fn video(&mut self, ctx: &egui::Context) {
        if let Some(i) = &self.import {
            egui::Modal::new(egui::Id::unique("import")).frame(sheet(ctx)).show(ctx, |ui| {
                ui.set_width(320.0);
                let part = i.part();
                waiting(ui, &(bar().opening_video)(&words::numbers().percent(part)));
                ui.add(egui::ProgressBar::new(part).desired_height(6.0).fill(colors().accent));
                ui.add_space(4.0);
                if button(ui, bar().cancel).clicked() {
                    i.cancel();
                }
            });
        }
        if !matches!(self.search, Search::Here(_)) {
            return;
        }
        let m = egui::Modal::new(egui::Id::unique("find a video")).frame(sheet(ctx)).show(ctx, |ui| {
            ui.set_width(420.0);
            let video = self.search.show(ui, 420.0);
            ui.add_space(6.0);
            (video, button(ui, bar().cancel).clicked())
        });
        let (video, cancel) = m.inner.clone();
        if cancel || m.should_close() || video.is_some() {
            self.search = Search::No;
        }
        if let Some(v) = video {
            self.start_import(v);
        }
    }

    /// U9. A new version, where the messages show, and what is new in it.
    fn say_news(&mut self, ctx: &egui::Context, area: Rect) {
        if self.news {
            let step = self.updates.step();
            let m = egui::Modal::new(egui::Id::unique("news")).frame(sheet(ctx)).show(ctx, |ui| {
                ui.set_width(440.0_f32.min(ctx.content_rect().width() - 64.0));
                self.updates.card(ui, &step)
            });
            self.news = !(m.inner || m.should_close() || step == Step::Newest);
            return;
        }
        if self.message.is_some() || self.import.is_some() {
            return;
        }
        let step = match self.updates.to_say() {
            Some(Step::Failed(_)) if !self.covered(ctx) => return self.news = true,
            Some(step @ (Step::Found(_) | Step::Ready(_))) => step,
            _ => return,
        };
        let c = colors();
        let at = pos2(area.center().x, area.bottom() - 16.0);
        egui::Area::new(egui::Id::unique("new version")).order(egui::Order::Foreground).pivot(egui::Align2::CENTER_BOTTOM).fixed_pos(at).show(ctx, |ui| {
            egui::Frame::new().fill(c.panel).stroke(Stroke::new(1.0, c.line)).corner_radius(12.0).shadow(ctx.global_style().visuals.popup_shadow).inner_margin(Margin { left: 16, right: 7, top: 7, bottom: 7 }).show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 32.0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(update::headline(&step)).size(12.5));
                    ui.add_space(4.0);
                    let found = matches!(step, Step::Found(_));
                    if found && update::quiet(ui, texts().what_is_new).clicked() {
                        self.news = true;
                    }
                    if theme::primary(ui, if found { texts().update } else { texts().start_again }).clicked() {
                        if found {
                            self.updates.update();
                            self.news = true;
                        } else {
                            self.updates.start_again();
                        }
                    }
                    if icon_button(ui, Icon::Close, editor().close_message).clicked() {
                        self.updates.later();
                    }
                });
            });
        });
    }

    /// Above the row at the bottom.
    fn say(&mut self, ctx: &egui::Context, area: Rect) {
        let Some(m) = &mut self.message else { return };
        let c = colors();
        let at = pos2(area.center().x, area.bottom() - 16.0);
        let edge = if m.until.is_none() { c.red } else { c.line };
        let shown = egui::Area::new(egui::Id::unique("message")).order(egui::Order::Foreground).pivot(egui::Align2::CENTER_BOTTOM).fixed_pos(at).show(ctx, |ui| {
            egui::Frame::new().fill(c.panel).stroke(Stroke::new(1.0, edge)).corner_radius(12.0).shadow(ctx.global_style().visuals.popup_shadow).inner_margin(Margin { left: 16, right: 7, top: 7, bottom: 7 }).show(ui, |ui| {
                let undo = ui.painter().layout_no_wrap(w().undo.into(), medium(12.5), c.text).size().x + 34.0;
                let room = (area.width() - 44.0).min(620.0) - 24.0 - if m.undo { undo + 40.0 } else { 40.0 };
                let text = ui.painter().layout(m.text.clone(), FontId::proportional(12.5), c.text, room);
                ui.spacing_mut().interact_size.y = text.size().y.max(32.0);
                ui.horizontal(|ui| {
                    let report = ui.vertical(|ui| {
                        ui.label(text);
                        m.report && quiet(ui, texts().report).clicked()
                    }).inner;
                    let back = m.undo && button(ui, w().undo).clicked();
                    (back, icon_button(ui, Icon::Close, editor().close_message).clicked(), report)
                }).inner
            }).inner
        });
        if let Some(until) = &mut m.until {
            // Nobody reads faster because the mouse is on it.
            if shown.response.contains_pointer() {
                *until = (*until).max(Instant::now() + Duration::from_secs(2));
            }
            ctx.request_repaint_after(until.saturating_duration_since(Instant::now()));
        }
        let (back, close, report) = shown.inner;
        if report {
            self.settings_window = Some(SettingsWindow::new(Page::Report, self.updates.clone()));
        }
        if back {
            self.bring_back();
        } else if close || report || m.until.is_some_and(|t| t <= Instant::now()) {
            self.message = None;
        }
    }
}

fn find_id() -> egui::Id {
    egui::Id::unique("find a project")
}

fn card_id(path: &Path) -> egui::Id {
    egui::Id::unique(("project", path))
}

impl eframe::App for Projects {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let (theme, language) = {
            let s = lock(&self.settings);
            (s.theme, s.language)
        };
        theme::follow(ctx, theme);
        if words::follow(language) {
            ctx.request_repaint();
        }
        if std::mem::replace(&mut self.title, w().title) != w().title {
            ctx.send_viewport_cmd(ViewportCommand::Title(format!("{} - Swoomo", w().title)));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let (ctx, begun) = (ui.ctx().clone(), Instant::now());
        self.follow_import(&ctx);
        self.follow();
        self.keys(&ctx);
        let row = |side: i8| egui::Frame::new().fill(colors().panel).inner_margin(Margin::symmetric(side, 0));
        egui::Panel::top("top").exact_size(TOP).frame(row(14)).show(ui, |ui| self.top(ui));
        egui::Panel::bottom("bottom").exact_size(BOTTOM).frame(row(18)).show(ui, |ui| self.bottom(ui));
        let area = egui::CentralPanel::default().frame(egui::Frame::new().fill(colors().ground)).show(ui, |ui| {
            let area = ui.max_rect();
            self.content(ui);
            area
        }).inner;
        self.ask(&ctx);
        self.video(&ctx);
        self.say(&ctx, area);
        self.say_news(&ctx, area);
        settings_window::modal(&ctx, &mut self.settings_window, &self.settings);
        if let Some(s) = &mut self.stats {
            s.count(begun.elapsed());
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        // Half a video would stay on the disk for ever.
        if let Some(i) = self.import.take() {
            i.cancel();
            if let Ok(Ok(o)) = i.result.recv_timeout(Duration::from_secs(3)) {
                let _ = engine::delete(&o.project);
            }
        }
    }
}

/// For the bar and the editor: opens the window, or brings it to the front.
pub fn open() -> anyhow::Result<()> {
    use anyhow::Context;
    use std::os::unix::process::CommandExt;
    let mut c = crate::desktop::this_app().arg("--projects").process_group(0).spawn().context("cannot open the projects")?;
    std::thread::spawn(move || c.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::ALL;

    #[test]
    fn u8_lengths_are_short() {
        assert_eq!([0.4, 35.0, 84.4, 3723.0].map(length), ["0:00", "0:35", "1:24", "1:02:03"]);
    }

    /// U4, U5. In the smallest window too, and in every language.
    #[test]
    fn u8_the_row_at_the_top_has_room_in_every_language() {
        for (i, l) in ALL.iter().enumerate() {
            let p = &l.projects;
            let (names, record, video) = ([p.newest, p.by_name, p.longest, p.largest], l.editor.new_recording, l.bar.open_video);
            assert!(names.iter().all(|n| !n.is_empty()), "{}", l.own);
            let least = theme::measured(|painter| {
                let wide = |t: &str, f| painter.layout_no_wrap(t.into(), f, Color32::WHITE).size().x;
                let order = names.iter().map(|n| wide(n, medium(12.5))).fold(0.0, f32::max);
                let _ = (wide(record, strong(12.5)), wide(video, medium(12.5)));
                26.0 + order + 44.0 + VIEWS + 34.0 + 34.0 + 6.0 * GAP + FIND.start()
            });
            assert!(least <= LEAST_SIZE.x - 28.0, "{i}: {least}");
        }
    }
}

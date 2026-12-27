//! U9. New versions, as the windows show them. Nothing in here speaks with the
//! network: that is `swoomo update`, a program of its own, which writes down what it
//! finds. So all windows know the same, and an update goes on when a window closes.

use crate::engine::{Shared, lock, sentence};
use crate::settings::{Settings, watch_file};
use crate::settings_window::amount;
use crate::theme::{button, colors, dim, focus_ring, medium, primary, strong};
use crate::words::{self, bar, reason, settings as w};
use anyhow::Context;
use eframe::egui::{self, Align, Label, Layout, Margin, RichText, Sense, Stroke, Ui, Vec2, vec2};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use swoomo_control::program;
use swoomo_control::versions::{Newest, Versions, own_command, own_file, seconds_now};

/// The version of this program. scripts/made-up-release.py changes it in the finished
/// file, so the compiler must not work with it.
pub fn mine() -> &'static str {
    std::hint::black_box(env!("CARGO_PKG_VERSION"))
}

/// After it could not reach the server.
const AGAIN: Duration = Duration::from_secs(3600);

/// Where somebody is on the way to a new version.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Newest,
    Found(Newest),
    /// So many bytes, of so many.
    Loading(String, u64, u64),
    /// In its place. It is used from the next start on.
    Ready(String),
    Failed(String),
}

struct Loading {
    version: String,
    part: u64,
    all: u64,
    child: Child,
}

#[derive(Default)]
struct State {
    known: Versions,
    looking: bool,
    /// Why the last look did not work, and below why an update did not. In English.
    wrong: Option<String>,
    loading: Option<Loading>,
    failed: Option<String>,
    cancelled: bool,
    tried: Option<Instant>,
}

/// Every window has one. A copy means the same one.
#[derive(Clone)]
pub struct Updates {
    ctx: egui::Context,
    state: Shared<State>,
    /// What this window needs to start again. The editor does not do that.
    again: Option<&'static [&'static str]>,
    /// Nothing is going on that would be lost.
    may_restart: Arc<AtomicBool>,
}

impl Updates {
    /// Looks by itself only for a window that has settings to say whether it may.
    pub fn start(ctx: &egui::Context, again: Option<&'static [&'static str]>, settings: Option<Shared<Settings>>) -> Self {
        let me = Self { ctx: ctx.clone(), state: Shared::default(), again, may_restart: Arc::new(AtomicBool::new(true)) };
        lock(&me.state).known = Versions::load();
        let one = me.clone();
        watch_file("versions.json", move || {
            lock(&one.state).known = Versions::load();
            one.ctx.request_repaint();
        });
        if let Some(settings) = settings {
            let one = me.clone();
            let _ = std::thread::Builder::new().name("updates".into()).spawn(move || one.look_every_day(&settings));
        }
        me
    }

    fn look_every_day(&self, settings: &Shared<Settings>) {
        self.forget_old_file();
        // Tests say with an empty address that nobody may ask.
        if std::env::var_os("SWOOMO_UPDATE_FROM").is_some_and(|f| f.is_empty()) {
            return;
        }
        loop {
            let may = {
                let s = lock(settings);
                s.setup_seen && s.look_for_versions
            };
            let due = {
                let s = lock(&self.state);
                s.known.is_time_to_look(seconds_now()) && s.loading.is_none() && s.tried.is_none_or(|t| t.elapsed() > AGAIN)
            };
            if may && due {
                // Nobody asked for it, so nobody hears that there is no network.
                let _ = self.ask();
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    }

    /// Somebody may have put another file in its place by hand since the last update.
    fn forget_old_file(&self) {
        let ready = lock(&self.state).known.ready.clone();
        let Some(r) = ready.filter(|r| r.version != mine()) else { return };
        let there = newest_app().map(|a| Command::new(a).arg("--version").stdin(Stdio::null()).output());
        let said = there.and_then(Result::ok).map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        if !said.is_some_and(|s| s.trim().ends_with(&format!(" {}", r.version))) {
            let _ = Versions::change(|v| v.ready = None);
        }
    }

    /// Asks for the newest version and waits for the answer.
    fn ask(&self) -> Result<(), String> {
        {
            let mut s = lock(&self.state);
            (s.looking, s.tried) = (true, Some(Instant::now()));
        }
        let said = Command::new(program("swoomo")).args(["update", "--look"]).stdin(Stdio::null()).output();
        let r = match said {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => Err(last_line(&String::from_utf8_lossy(&o.stderr))),
            Err(e) => Err(e.to_string()),
        };
        let mut s = lock(&self.state);
        s.looking = false;
        if r.is_ok() {
            (s.known, s.wrong) = (Versions::load(), None);
        }
        drop(s);
        self.ctx.request_repaint();
        r
    }

    fn look_now(&self) {
        let me = self.clone();
        lock(&self.state).looking = true;
        std::thread::spawn(move || {
            let wrong = me.ask().err();
            lock(&me.state).wrong = wrong;
            me.ctx.request_repaint();
        });
    }

    fn change(&self, f: impl FnOnce(&mut Versions)) {
        let changed = Versions::change(f);
        let mut s = lock(&self.state);
        match changed {
            Ok(v) => s.known = v,
            Err(e) => s.failed = Some(format!("{e:#}")),
        }
    }

    pub fn step(&self) -> Step {
        let s = lock(&self.state);
        if let Some(l) = &s.loading {
            return Step::Loading(l.version.clone(), l.part, l.all);
        }
        if let Some(f) = &s.failed {
            return Step::Failed(f.clone());
        }
        // An older one is ready after somebody has gone back.
        if let Some(r) = s.known.ready.as_ref().filter(|r| r.version != mine() && own_file().as_ref() == Some(&r.file)) {
            return Step::Ready(r.version.clone());
        }
        s.known.newer(mine()).map_or(Step::Newest, |n| Step::Found(n.clone()))
    }

    /// The same, if a window should show it by itself now.
    pub fn to_say(&self) -> Option<Step> {
        let step = self.step();
        let may = match step {
            Step::Newest => false,
            Step::Found(_) | Step::Ready(_) => lock(&self.state).known.has_waited(seconds_now()),
            Step::Loading(..) | Step::Failed(_) => true,
        };
        may.then_some(step)
    }

    /// Something new waits for an answer.
    pub fn waits(&self) -> bool {
        matches!(self.step(), Step::Found(_) | Step::Ready(_) | Step::Failed(_))
    }

    /// Again tomorrow. Settings › About shows it until then.
    pub fn later(&self) {
        lock(&self.state).failed = None;
        self.change(|v| v.later = seconds_now());
    }

    fn skip(&self, version: &str) {
        self.change(|v| v.skipped = version.to_owned());
    }

    pub fn may_restart(&self, may: bool) {
        self.may_restart.store(may, Relaxed);
    }

    /// Loads it, or opens the page with it where Swoomo is no AppImage.
    pub fn update(&self) {
        lock(&self.state).failed = None;
        if own_file().is_none() {
            return self.open_page();
        }
        if let Err(e) = self.load() {
            lock(&self.state).failed = Some(format!("{e:#}"));
        }
    }

    fn load(&self) -> anyhow::Result<()> {
        let mut s = lock(&self.state);
        if s.loading.is_some() {
            return Ok(());
        }
        let newest = s.known.newest.clone().unwrap_or_default();
        let mut child = Command::new(program("swoomo")).args(["update", "--json"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("cannot start swoomo")?;
        let (out, err) = (child.stdout.take().context("no pipe")?, child.stderr.take().context("no pipe")?);
        s.loading = Some(Loading { version: newest.version, part: 0, all: newest.size, child });
        s.cancelled = false;
        drop(s);
        let me = self.clone();
        std::thread::spawn(move || {
            let mut done = false;
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                done |= v["done"].is_string();
                if let (Some(part), Some(all), Some(l)) = (v["loaded"].as_u64(), v["size"].as_u64(), &mut lock(&me.state).loading) {
                    (l.part, l.all) = (part, all);
                }
                me.ctx.request_repaint();
            }
            let mut said = String::new();
            let _ = BufReader::new(err).read_to_string(&mut said);
            let ended = lock(&me.state).loading.take().is_some_and(|mut l| l.child.wait().is_ok_and(|e| e.success()));
            let mut s = lock(&me.state);
            s.known = Versions::load();
            if !(done && ended || s.cancelled) {
                s.failed = Some(last_line(&said));
            }
            drop(s);
            me.ctx.request_repaint();
        });
        Ok(())
    }

    fn cancel(&self) {
        let mut s = lock(&self.state);
        s.cancelled = true;
        // It tidies up behind itself.
        if let Some(l) = &s.loading {
            let _ = rustix::process::kill_process(rustix::process::Pid::from_child(&l.child), rustix::process::Signal::TERM);
        }
    }

    fn open_page(&self) {
        let page = lock(&self.state).known.page().to_owned();
        if let Err(e) = crate::desktop::open(page.as_ref()) {
            lock(&self.state).failed = Some(format!("{e:#}"));
        }
    }

    fn go_back(&self) {
        let me = self.clone();
        std::thread::spawn(move || {
            let said = Command::new(program("swoomo")).args(["update", "--back"]).stdin(Stdio::null()).output();
            let failed = match said {
                Ok(o) if o.status.success() => None,
                Ok(o) => Some(last_line(&String::from_utf8_lossy(&o.stderr))),
                Err(e) => Some(e.to_string()),
            };
            let mut s = lock(&me.state);
            (s.known, s.failed) = (Versions::load(), failed);
            drop(s);
            me.ctx.request_repaint();
        });
    }

    /// The new version takes over at once. Returns only if that fails.
    pub fn start_again(&self) {
        use std::os::unix::process::CommandExt;
        let Some(app) = newest_app() else { return };
        let mut c = Command::new(app);
        c.args(self.again.unwrap_or_default());
        // They belong to the file that ends here. While one of the open files goes
        // on, the old file would stay mounted.
        for name in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
            c.env_remove(name);
        }
        for fd in std::fs::read_dir("/proc/self/fd").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok()).filter(|n| *n > 2) {
            // SAFETY: a plain C call. A number that is no open file any more is refused.
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        let e = c.exec();
        lock(&self.state).failed = Some(format!("{:#}", anyhow::Error::from(e)));
    }

    /// U9. What the version before is called, if there is one.
    pub fn before(&self) -> Option<String> {
        let own = own_file()?;
        lock(&self.state).known.before(&own).map(|p| p.version.clone())
    }

    /// The card above the bar, and what "What is new" opens in the window with all
    /// projects. Returns true when it should close.
    pub fn card(&self, ui: &mut Ui, step: &Step) -> bool {
        let mut close = false;
        ui.horizontal(|ui| {
            crate::logo::show(ui, 30.0, None);
            ui.add_space(2.0);
            ui.add(Label::new(RichText::new(headline(step)).font(strong(17.0))).wrap());
        });
        self.about(ui, step);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Step::Found(n) = step
                && quiet(ui, w().skip_version).clicked()
            {
                self.skip(&n.version);
                close = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| close |= self.answers(ui, step, true));
        });
        close
    }

    /// What it is about, below its headline.
    fn about(&self, ui: &mut Ui, step: &Step) {
        match step {
            Step::Newest => {}
            Step::Found(n) => {
                ui.add(Label::new(dim((w().you_have)(mine(), &amount(n.size)))).wrap());
                news(ui, n);
            }
            Step::Loading(_, part, all) => {
                ui.add(Label::new(dim((w().got)(&amount(*part), &amount(*all)))).wrap());
                ui.add(egui::ProgressBar::new(*part as f32 / (*all).max(1) as f32).desired_height(8.0).fill(colors().accent));
            }
            Step::Ready(_) => drop(ui.add(Label::new(dim(w().ready_about)).wrap())),
            Step::Failed(why) => drop(ui.add(Label::new(RichText::new(sentence(&reason(why))).size(12.5).color(colors().yellow)).wrap())),
        }
    }

    /// The buttons, the most important one at the right. With `later`, also one to
    /// close it. Returns true when somebody used that.
    fn answers(&self, ui: &mut Ui, step: &Step, later: bool) -> bool {
        match step {
            Step::Newest => {}
            Step::Found(_) => {
                if primary(ui, if own_file().is_some() { w().update } else { w().open_page }).clicked() {
                    self.update();
                }
            }
            Step::Loading(..) => {
                if button(ui, bar().cancel).clicked() {
                    self.cancel();
                }
                return false;
            }
            Step::Ready(_) => {
                if self.again.is_some() && self.may_restart.load(Relaxed) && primary(ui, w().start_again).clicked() {
                    self.start_again();
                }
            }
            Step::Failed(_) => {
                if primary(ui, w().open_page).clicked() {
                    self.open_page();
                }
                if button(ui, w().close).clicked() {
                    self.later();
                    return true;
                }
                return false;
            }
        }
        let closes = later && button(ui, w().later).clicked();
        if closes {
            self.later();
        }
        closes
    }

    /// Settings › About.
    pub fn page(&self, ui: &mut Ui) {
        let step = self.step();
        let (looking, wrong, known) = {
            let s = lock(&self.state);
            (s.looking, s.wrong.clone(), s.known.clone())
        };
        if step == Step::Newest {
            let (mark, name) = if known.newest.is_some() { (Some(colors().green), w().is_newest) } else { (None, w().not_looked) };
            let when = if known.looked == 0 { String::new() } else { (w().looked)(&crate::projects::when_was(known.looked)) };
            let look = crate::settings_window::row_with(ui, mark, name, if looking { w().looking } else { &when }, |ui| ui.add_enabled_ui(!looking, |ui| button(ui, w().look_now).clicked()).inner);
            if look {
                self.look_now();
            }
            if let Some(e) = wrong.filter(|_| !looking) {
                ui.add(Label::new(RichText::new(sentence(&reason(&e))).size(12.0).color(colors().yellow)).wrap());
            }
            return;
        }
        ui.label(RichText::new(headline(&step)).font(medium(12.5)));
        self.about(ui, &step);
        ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.answers(ui, &step, false)));
    }

    /// Below that: the way back.
    pub fn way_back(&self, ui: &mut Ui) -> bool {
        let Some(v) = self.before() else { return false };
        if crate::settings_window::row_with(ui, None, &(w().go_back_to)(&v), w().go_back_about, |ui| button(ui, w().go_back).clicked()) {
            self.go_back();
        }
        true
    }
}

/// What people start: the installed one, or the file.
fn newest_app() -> Option<PathBuf> {
    own_command("swoomo-app").or_else(own_file)
}

/// Programs say what went wrong at the end, in English.
fn last_line(said: &str) -> String {
    let last = said.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or_default();
    last.trim_start_matches("swoomo: ").to_owned()
}

pub fn headline(step: &Step) -> String {
    match step {
        Step::Newest => w().is_newest.into(),
        Step::Found(n) => (w().new_version)(&n.version),
        Step::Loading(v, ..) => (w().getting)(v),
        Step::Ready(v) => (w().ready)(v),
        Step::Failed(_) => w().update_failed.into(),
    }
}

/// What is new, in this language. It comes from outside, so it can have letters that
/// neither we nor this computer have. Then it is in English.
fn readable<'a>(p: &egui::Painter, n: &'a Newest, language: &str) -> Option<&'a Vec<String>> {
    let font = egui::FontId::proportional(12.5);
    let can_be_read = |l: &&Vec<String>| p.fonts_mut(|f| l.iter().all(|t| f.has_glyphs(&font, t)));
    n.news.get(language).filter(can_be_read).or_else(|| n.news.get("en")).filter(|l| !l.is_empty())
}

fn news(ui: &mut Ui, n: &Newest) {
    let Some(lines) = readable(ui.painter(), n, words::code()) else { return };
    let c = colors();
    egui::Frame::new().fill(c.ground).stroke(Stroke::new(1.0, c.line)).corner_radius(10.0).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.label(RichText::new(w().what_is_new).font(medium(12.0)).color(c.dim));
        for text in lines.iter().take(3) {
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(9.0, ui.text_style_height(&egui::TextStyle::Body)), Sense::hover());
                ui.painter().circle_filled(r.center(), 2.0, c.text);
                ui.add(Label::new(RichText::new(text).size(12.5)).wrap());
            });
        }
    });
}

/// Text that can be clicked, for what few people want.
pub fn quiet(ui: &mut Ui, text: &str) -> egui::Response {
    let r = ui.add(egui::Button::new(RichText::new(text).color(colors().dim).font(medium(12.5))).frame(false).min_size(Vec2::new(0.0, 32.0)));
    focus_ring(ui, &r, 6);
    r
}

/// U9. Whether this is a file that somebody has downloaded, and not in the menu yet.
pub fn can_be_added() -> bool {
    swoomo_control::versions::running_file().is_some() && own_command("swoomo-app").is_none()
}

/// Puts it into the menu. What went wrong, if something did, in English.
pub fn add_to_menu() -> Result<(), String> {
    match Command::new(program("swoomo")).arg("install").stdin(Stdio::null()).output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(last_line(&String::from_utf8_lossy(&o.stderr))),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u9_nobody_sees_boxes_instead_of_letters() {
        let news = |chinese: &str| Newest { news: [("en", "One"), ("ru", "Один"), ("zh", chinese)].map(|(l, t)| (l.to_owned(), vec![t.to_owned()])).into(), ..Newest::default() };
        // Here are only our own fonts. They have what Swoomo itself says in Chinese.
        let shown = |chinese: &str, language: &str| crate::theme::measured(|p| readable(p, &news(chinese), language).unwrap()[0].clone());
        assert_eq!(shown("新功能", "zh"), "新功能");
        assert_eq!(shown("龘", "zh"), "One");
        assert_eq!((shown("龘", "ru"), shown("龘", "xx")), ("Один".into(), "One".into()));
    }
}

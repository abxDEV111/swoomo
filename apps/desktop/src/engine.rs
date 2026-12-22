//! Runs a recording from start to end on its own thread. The window only shows
//! the result: Wayland stops drawing covered windows, and a recording must not
//! depend on that.

use crate::desktop::Notifier;
use crate::settings::{Settings, Source};
use crate::tray::Tray;
use anyhow::{Context, bail};
use eframe::egui::{self, ViewportCommand, ViewportId};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use swoomo_capture::x11::Monitor;
use swoomo_control::{Server, Who, default_folder, private_folder, program, read_report, running, send, write_report};
use swoomo_project::Project;

const COUNTDOWN: Duration = Duration::from_secs(3);
/// Until a minimised window has left the picture, with the desktop's animation.
const VANISH: Duration = Duration::from_millis(450);

/// What the window, tray, shortcuts and notifications can ask for.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// Starts with the current settings. The number is an X11 window.
    Record { window: Option<u32>, ask: bool },
    /// Starts, or stops what is running.
    Toggle,
    TogglePause,
    Stop,
    Discard,
    /// Before recording begins, or while an MP4 is saved.
    Cancel,
    SaveMp4,
    OpenFolder(PathBuf),
    Delete,
    Recover(PathBuf),
    IgnoreUnfinished,
    /// Back to the bar.
    Dismiss,
    Show,
    Quit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mp4 {
    None,
    /// From 0.0 to 1.0.
    Working(f32),
    Saved(PathBuf),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub project: PathBuf,
    pub seconds: f64,
    pub note: Option<String>,
    pub mp4: Mp4,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Stage {
    #[default]
    Ready,
    /// The recorder opens the devices. On Wayland the desktop may be asking.
    Opening,
    Countdown(f32),
    Recording {
        paused: bool,
    },
    Saving,
    Done(Done),
}

/// Everything the window needs to draw.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub stage: Stage,
    pub seconds: f64,
    pub microphone: Option<f32>,
    pub system: Option<f32>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    pub unfinished: Vec<PathBuf>,
    /// The timer would be in the picture, so the window is minimised.
    pub hidden: bool,
}

pub type Shared<T> = Arc<Mutex<T>>;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone)]
pub struct Handle {
    pub view: Shared<View>,
    pub settings: Shared<Settings>,
    pub send: Sender<Do>,
}

impl Handle {
    pub fn ask(&self, d: Do) {
        let _ = self.send.send(d);
    }
}

struct Export {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<PathBuf, String>>,
}

struct Engine {
    ctx: egui::Context,
    me: Handle,
    fake: bool,
    child: Option<Child>,
    project: PathBuf,
    /// When the recording begins.
    begin_at: Option<Instant>,
    /// A place on a screen that is not recorded, in screen pixels.
    aside: Option<(i32, i32)>,
    export: Option<Export>,
    tray: Option<Tray>,
    notifier: Option<Notifier>,
    quit: bool,
}

pub struct Start {
    pub fake: bool,
    /// Begin at once, for a shortcut that found no window open.
    pub record: bool,
    /// Show this finished recording.
    pub done: Option<PathBuf>,
}

pub fn start(ctx: &egui::Context, server: Server, start: Start) -> Handle {
    let (tx, rx) = channel();
    let me = Handle { view: Shared::default(), settings: Arc::new(Mutex::new(Settings::load())), send: tx };
    serve(server, me.clone());
    let mut e = Engine {
        ctx: ctx.clone(),
        me: me.clone(),
        fake: start.fake,
        child: None,
        project: PathBuf::new(),
        begin_at: None,
        aside: None,
        export: None,
        tray: None,
        notifier: None,
        quit: false,
    };
    let spawned = std::thread::Builder::new().name("engine".into()).spawn(move || {
        e.tray = Tray::start(e.me.clone());
        e.notifier = Notifier::start(e.me.clone());
        if running(Who::Recorder) {
            // The window was closed or crashed, and the recording went on.
            e.stage(Stage::Recording { paused: false });
        } else if let Some(p) = start.done {
            let seconds = length(&p);
            e.done(p, seconds, None);
        } else if start.record {
            e.handle(Do::Toggle);
        } else if !e.fake {
            let found = default_folder().map(|f| swoomo_project::unfinished(&f)).unwrap_or_default();
            lock(&e.me.view).unfinished = found.iter().map(|p| p.dir().to_owned()).collect();
        }
        e.run(&rx);
    });
    if let Err(e) = spawned {
        lock(&me.view).error = Some(format!("Swoomo cannot start: {e}"));
    }
    me
}

/// Lets a second start of the app, and `swoomo record toggle`, reach this one.
fn serve(server: Server, me: Handle) {
    let _ = std::thread::Builder::new().name("socket".into()).spawn(move || {
        loop {
            let Some(q) = server.next() else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let d = match q.command.as_str() {
                "show" => Some(Do::Show),
                "toggle" => Some(Do::Toggle),
                "pause" => Some(Do::TogglePause),
                _ => None,
            };
            let known = d.is_some();
            d.into_iter().for_each(|d| me.ask(d));
            q.answer(&if known { serde_json::json!({ "ok": true }) } else { serde_json::json!({ "error": "unknown command" }) });
        }
    });
}

fn length(project: &Path) -> f64 {
    Project::open(project).and_then(|p| p.load()).map_or(0.0, |r| r.duration_ns(r.start_ns) as f64 / 1e9)
}

/// The arguments for `swoomo record`.
fn arguments(s: &Settings, window: Option<u32>, ask: bool, x11: bool, fake: bool, name: String) -> anyhow::Result<Vec<String>> {
    let mut a: Vec<String> = vec!["record".into(), "--armed".into(), "--name".into(), name];
    let mut add = |v: &[&str]| a.extend(v.iter().map(|v| (*v).to_owned()));
    if fake {
        add(&["--fake"]);
    } else {
        match (s.source, x11) {
            (Source::Window, true) => {
                let id = window.context("Choose a window first.")?;
                add(&["--window", &id.to_string()]);
            }
            (Source::Window, false) => add(&["--pick-window", "--ask"]),
            (_, true) => {
                if let Some(m) = &s.monitor {
                    add(&["--monitor", m]);
                }
            }
            (_, false) if ask => add(&["--ask"]),
            _ => {}
        }
        if s.source == Source::Area {
            let r = s.area.context("Choose an area first.")?.rect;
            add(&["--area", &format!("{},{},{},{}", r.x, r.y, r.width, r.height)]);
        }
    }
    match &s.microphone_id {
        _ if !s.microphone => {}
        Some(id) => add(&["--mic-name", id]),
        None => add(&["--mic"]),
    }
    if s.system {
        add(&["--system"]);
    }
    Ok(a)
}

/// Whether the timer would show up in the recording.
fn in_picture(source: Source, monitors: usize) -> bool {
    // With several screens on X11, the window moves to another one.
    source != Source::Window && monitors < 2
}

/// The top left of a screen that is not being recorded, slightly inside.
fn aside(all: &[Monitor], recorded: Option<&str>) -> Option<(i32, i32)> {
    let main = all.iter().find(|m| m.primary).or(all.first())?;
    let recorded = all.iter().find(|m| Some(m.name.as_str()) == recorded).unwrap_or(main);
    all.iter().find(|m| m.name != recorded.name).map(|m| (m.area.x + 40, m.area.y + 60))
}

pub fn on_x11() -> bool {
    swoomo_capture::x11::monitors().is_ok()
}

impl Engine {
    fn run(&mut self, inbox: &Receiver<Do>) {
        while !self.quit {
            // Fast enough for a level meter, slow enough to cost nothing.
            let idle = matches!(lock(&self.me.view).stage, Stage::Ready | Stage::Done(_)) && self.export.is_none();
            match inbox.recv_timeout(Duration::from_millis(if idle { 1000 } else { 80 })) {
                Ok(d) => self.handle(d),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.step();
        }
    }

    fn view(&self) -> MutexGuard<'_, View> {
        lock(&self.me.view)
    }

    fn stage(&mut self, s: Stage) {
        self.view().stage = s;
        self.tell();
    }

    /// Updates everything that shows the current stage.
    fn tell(&mut self) {
        let v = self.view().clone();
        if let Some(t) = &self.tray {
            t.update(&v);
        }
        if let Some(n) = &mut self.notifier {
            n.update(&v);
        }
        self.ctx.request_repaint();
    }

    fn handle(&mut self, d: Do) {
        let stage = self.view().stage.clone();
        let result = match (d, &stage) {
            (Do::Record { window, ask }, Stage::Ready | Stage::Done(_)) => self.open(window, ask),
            (Do::Toggle, Stage::Ready | Stage::Done(_)) => {
                let s = lock(&self.me.settings).clone();
                // Which window to record cannot be remembered: they come and go.
                if s.source == Source::Window && on_x11() && !self.fake {
                    self.show();
                    self.view().error = Some("Choose a window, then press Record.".into());
                    self.stage(Stage::Ready);
                    Ok(())
                } else {
                    self.open(None, false)
                }
            }
            (Do::Toggle | Do::Stop, Stage::Recording { .. }) => self.stop("stop"),
            (Do::Discard, Stage::Recording { .. }) => self.stop("discard"),
            (Do::TogglePause, Stage::Recording { paused }) => {
                send(Who::Recorder, if *paused { "resume" } else { "pause" }).map(drop)
            }
            (Do::Cancel | Do::Toggle, Stage::Opening | Stage::Countdown(_)) => {
                self.abandon();
                Ok(())
            }
            (Do::Cancel, Stage::Done(_)) => {
                if let Some(e) = &self.export {
                    e.cancel.store(true, Relaxed);
                }
                Ok(())
            }
            (Do::SaveMp4, Stage::Done(d)) => self.save_mp4(d),
            (Do::Delete, Stage::Done(d)) => delete(&d.project).map(|()| self.stage(Stage::Ready)),
            (Do::Recover(p), Stage::Ready) => self.recover(&p),
            (Do::IgnoreUnfinished, _) => {
                self.view().unfinished.clear();
                self.tell();
                Ok(())
            }
            (Do::Dismiss, Stage::Done(_)) => {
                self.stage(Stage::Ready);
                Ok(())
            }
            (Do::OpenFolder(p), _) => crate::desktop::open(&p),
            (Do::Show, _) => {
                self.show();
                Ok(())
            }
            (Do::Quit, _) => {
                // A running recording goes on, and shows again at the next start.
                if matches!(stage, Stage::Opening | Stage::Countdown(_)) {
                    self.abandon();
                }
                self.quit = true;
                self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                self.ctx.request_repaint();
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.fail(&format!("{e:#}"));
        }
    }

    fn fail(&mut self, why: &str) {
        self.view().error = Some(sentence(why));
        self.show();
        self.tell();
    }

    /// Starts the recorder and lets it open the devices.
    fn open(&mut self, window: Option<u32>, ask: bool) -> anyhow::Result<()> {
        if running(Who::Recorder) {
            bail!("Swoomo is already recording.");
        }
        let s = lock(&self.me.settings).clone();
        let monitors = swoomo_capture::x11::monitors();
        self.aside = monitors.as_ref().ok().filter(|_| s.source != Source::Window).and_then(|m| aside(m, s.monitor.as_deref()));
        let monitors = monitors.map(|m| m.len());
        let args = arguments(&s, window, ask, monitors.is_ok(), self.fake, name_by_time())?;
        let log = std::fs::File::create(private_folder()?.join("recorder.log"))?;
        // A recorder that cannot even start must not leave the last report behind.
        write_report(None)?;
        let recorder = program("swoomo");
        let child = {
            use std::os::unix::process::CommandExt;
            Command::new(&recorder)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(log)
                // Closing a terminal that started the app must not stop it.
                .process_group(0)
                .spawn()
                .with_context(|| format!("cannot start {}", recorder.display()))?
        };
        self.child = Some(child);
        self.begin_at = None;
        *self.view() = View { stage: Stage::Opening, hidden: in_picture(s.source, monitors.unwrap_or(1)), ..View::default() };
        self.tell();
        Ok(())
    }

    /// Ends a recording that has not begun.
    fn abandon(&mut self) {
        // Asks first, so the recorder removes its empty project.
        if send(Who::Recorder, "discard").is_err()
            && let Some(c) = &mut self.child
        {
            let _ = c.kill();
        }
        self.reap();
        self.begin_at = None;
        self.stage(Stage::Ready);
    }

    fn reap(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.wait();
        }
    }

    fn step(&mut self) {
        let stage = self.view().stage.clone();
        match stage {
            Stage::Opening | Stage::Countdown(_) | Stage::Recording { .. } => match send(Who::Recorder, "status") {
                Ok(v) => self.follow(&stage, &v),
                // Starting up, or gone.
                Err(_) => {
                    let exited = self.child.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None)));
                    if exited {
                        self.reap();
                        self.ended();
                    }
                }
            },
            Stage::Done(_) => self.follow_export(),
            Stage::Ready | Stage::Saving => {}
        }
    }

    fn follow(&mut self, stage: &Stage, s: &Value) {
        if let Some(p) = s["project"].as_str() {
            self.project = p.into();
        }
        {
            let mut v = self.view();
            v.seconds = s["seconds"].as_f64().unwrap_or(0.0);
            v.microphone = s["microphone"].as_f64().map(|l| l as f32);
            v.system = s["system"].as_f64().map(|l| l as f32);
            v.warnings = s["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str()).map(str::to_owned).collect();
        }
        let state = s["state"].as_str().unwrap_or_default();
        match (stage, state) {
            (Stage::Opening, "ready") => {
                let wait = if lock(&self.me.settings).countdown { COUNTDOWN } else { Duration::ZERO };
                self.begin_at = Some(Instant::now() + wait);
                self.stage(Stage::Countdown(wait.as_secs_f32()));
            }
            (Stage::Countdown(_), "ready") => {
                let left = self.begin_at.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now()));
                if left.is_zero() {
                    self.begin();
                } else {
                    self.view().stage = Stage::Countdown(left.as_secs_f32());
                    self.ctx.request_repaint();
                }
            }
            (_, "recording" | "paused") => {
                let new = Stage::Recording { paused: state == "paused" };
                if *stage == new {
                    self.ctx.request_repaint();
                    if let Some(t) = &self.tray {
                        t.update(&self.view().clone());
                    }
                } else {
                    self.stage(new);
                }
            }
            _ => {}
        }
    }

    fn begin(&mut self) {
        if self.view().hidden {
            self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(true));
            self.ctx.request_repaint();
            std::thread::sleep(VANISH);
            // Some window managers cannot minimise. X11 can then hide it.
            if self.ctx.input_for(ViewportId::ROOT, |i| i.viewport().minimized) == Some(false) && on_x11() {
                self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
                self.ctx.request_repaint();
                std::thread::sleep(VANISH);
            }
        }
        if let Some((x, y)) = self.aside.take() {
            let scale = self.ctx.input_for(ViewportId::ROOT, |i| i.viewport().native_pixels_per_point).unwrap_or(1.0);
            let to = egui::pos2(x as f32 / scale, y as f32 / scale);
            self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::OuterPosition(to));
            self.ctx.request_repaint();
            std::thread::sleep(Duration::from_millis(150));
        }
        match send(Who::Recorder, "begin") {
            Ok(_) => self.stage(Stage::Recording { paused: false }),
            Err(e) => self.fail(&format!("{e:#}")),
        }
    }

    fn stop(&mut self, how: &str) -> anyhow::Result<()> {
        self.stage(Stage::Saving);
        // Answers once everything is on the disk. If it is gone, `ended` knows.
        let _ = send(Who::Recorder, how);
        self.reap();
        self.ended();
        Ok(())
    }

    /// The recorder is gone. Finds out why.
    fn ended(&mut self) {
        self.begin_at = None;
        let project = std::mem::take(&mut self.project);
        let Some(r) = read_report() else {
            // Killed or crashed, without a last word.
            if project.join("recording.json").is_file() {
                if let Err(e) = self.recover(&project) {
                    self.fail(&format!("The recorder stopped unexpectedly: {e:#}"));
                }
            } else {
                self.stage(Stage::Ready);
                self.fail("The recorder stopped unexpectedly.");
            }
            return;
        };
        let note = match r.ended.as_str() {
            "source_gone" => Some("The window was closed, so the recording ended.".to_owned()),
            "disk_full" => Some("The disk is nearly full, so the recording ended early.".to_owned()),
            "failed" => r.error.clone(),
            _ => r.warnings.first().cloned(),
        };
        match r.ended.as_str() {
            "discarded" | "cancelled" => {
                self.stage(Stage::Ready);
                self.show();
            }
            _ if r.seconds <= 0.0 => {
                self.stage(Stage::Ready);
                self.fail(&note.unwrap_or_else(|| "Nothing was recorded.".into()));
            }
            _ => self.done(r.project, r.seconds, note),
        }
    }

    fn done(&mut self, project: PathBuf, seconds: f64, note: Option<String>) {
        let was_hidden = std::mem::take(&mut self.view().hidden);
        if was_hidden && !on_x11() {
            // Wayland apps cannot bring a minimised window back. A new process
            // gets a new window, which does appear.
            use std::os::unix::process::CommandExt;
            if let Ok(me) = std::env::current_exe() {
                let _ = Command::new(me).arg("--done").arg(&project).exec();
            }
        }
        self.stage(Stage::Done(Done { project, seconds, note, mp4: Mp4::None }));
        self.show();
    }

    fn show(&self) {
        for c in [ViewportCommand::Visible(true), ViewportCommand::Minimized(false), ViewportCommand::Focus] {
            self.ctx.send_viewport_cmd_to(ViewportId::ROOT, c);
        }
        self.ctx.request_repaint();
    }

    fn recover(&mut self, project: &Path) -> anyhow::Result<()> {
        let o = Command::new(program("swoomo")).arg("recover").arg(project).output().context("cannot start the recovery")?;
        if !o.status.success() {
            bail!("this recording could not be recovered: {}", String::from_utf8_lossy(&o.stderr).trim());
        }
        self.view().unfinished.retain(|p| p != project);
        self.done(project.to_owned(), length(project), Some("This recording was interrupted and has been recovered.".into()));
        Ok(())
    }

    fn save_mp4(&mut self, d: &Done) -> anyhow::Result<()> {
        if self.export.is_some() {
            return Ok(());
        }
        let project = Project::open(&d.project)?;
        let out = free_name(&d.project);
        let (progress, cancel, (tx, result)) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)), channel());
        let (p, c) = (progress.clone(), cancel.clone());
        std::thread::Builder::new().name("export".into()).spawn(move || {
            let r = swoomo_export::export(&project, &out, |v| {
                p.store((v * 1000.0) as u32, Relaxed);
                !c.load(Relaxed)
            });
            let _ = tx.send(r.map(|()| out).map_err(|e| format!("{e:#}")));
        })?;
        self.export = Some(Export { progress, cancel, result });
        self.mp4(Mp4::Working(0.0));
        Ok(())
    }

    fn mp4(&mut self, m: Mp4) {
        if let Stage::Done(d) = &mut self.view().stage {
            d.mp4 = m;
        }
        self.tell();
    }

    fn follow_export(&mut self) {
        let Some(e) = &self.export else { return };
        let now = match e.result.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return self.mp4(Mp4::Working(e.progress.load(Relaxed) as f32 / 1000.0)),
            Ok(Ok(path)) => Mp4::Saved(path),
            Ok(Err(_)) if e.cancel.load(Relaxed) => Mp4::None,
            Ok(Err(why)) => Mp4::Failed(why),
            Err(_) => Mp4::Failed("the export crashed".into()),
        };
        self.export = None;
        self.mp4(now);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(e) = &self.export {
            e.cancel.store(true, Relaxed);
        }
    }
}

/// Error messages are written to follow other words, so they start small.
fn sentence(s: &str) -> String {
    let mut c = s.chars();
    let mut out: String = c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect();
    if !out.ends_with(['.', '!', '?', ')']) {
        out.push('.');
    }
    out
}

/// Removes a recording for good. Refuses anything that is not a project.
fn delete(project: &Path) -> anyhow::Result<()> {
    Project::open(project)?;
    std::fs::remove_dir_all(project).with_context(|| format!("cannot delete {}", project.display()))
}

/// Beside the project, without replacing an earlier video.
fn free_name(project: &Path) -> PathBuf {
    let first = project.with_extension("mp4");
    let stem = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let others = (2..).map(|n| project.with_file_name(format!("{stem} ({n}).mp4")));
    std::iter::once(first).chain(others).find(|p| !p.exists()).unwrap_or_default()
}

/// "Recording 2026-12-22 09.15", in local time.
fn name_by_time() -> String {
    // SAFETY: plain C calls that fill a local value.
    let t = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut t);
        t
    };
    format!("Recording {}-{:02}-{:02} {:02}.{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Area;
    use swoomo_project::Rect;

    fn args(s: &Settings, window: Option<u32>, x11: bool) -> String {
        arguments(s, window, false, x11, false, "N".into()).map_or_else(|e| format!("error: {e}"), |a| a.join(" "))
    }

    #[test]
    fn settings_become_recorder_options() {
        let mut s = Settings { monitor: Some("eDP".into()), ..Settings::default() };
        assert_eq!(args(&s, None, true), "record --armed --name N --monitor eDP --mic --system");
        // Wayland desktops choose the screen themselves.
        assert_eq!(args(&s, None, false), "record --armed --name N --mic --system");
        (s.microphone, s.system) = (false, false);
        s.source = Source::Window;
        assert_eq!(args(&s, Some(7), true), "record --armed --name N --window 7");
        assert_eq!(args(&s, None, false), "record --armed --name N --pick-window --ask");
        assert!(args(&s, None, true).starts_with("error"));
        s.source = Source::Area;
        assert!(args(&s, None, true).starts_with("error"));
        s.area = Some(Area { rect: Rect { x: 1, y: 2, width: 300, height: 400 }, screen: (1920, 1080) });
        (s.microphone, s.microphone_id) = (true, Some("usb mic".into()));
        assert!(args(&s, None, true).ends_with("--monitor eDP --area 1,2,300,400 --mic-name usb mic"));
    }

    #[test]
    fn the_timer_hides_only_when_it_would_be_recorded() {
        assert!(in_picture(Source::Screen, 1) && in_picture(Source::Area, 1));
        assert!(!in_picture(Source::Window, 1));
        let screen = |name: &str, x, primary| Monitor {
            name: name.into(),
            area: swoomo_capture::x11::Area { x, y: 0, width: 1920, height: 1080 },
            primary,
        };
        let two = [screen("A", 0, true), screen("B", 1920, false)];
        assert_eq!(aside(&two, None), Some((1960, 60)));
        assert_eq!(aside(&two, Some("B")), Some((40, 60)));
        assert_eq!(aside(&two[..1], None), None);
    }

    #[test]
    fn errors_read_as_sentences() {
        assert_eq!(sentence("cannot reach the sound server"), "Cannot reach the sound server.");
        assert_eq!(sentence("Choose a window first."), "Choose a window first.");
        assert_eq!(sentence("éteint (os error 13)"), "Éteint (os error 13)");
    }

    #[test]
    fn an_earlier_video_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("Recording 2026-12-22 09.15.swoomo");
        let first = free_name(&p);
        assert_eq!(first.file_name().unwrap(), "Recording 2026-12-22 09.15.mp4");
        std::fs::write(&first, "").unwrap();
        assert_eq!(free_name(&p).file_name().unwrap(), "Recording 2026-12-22 09.15 (2).mp4");
        // Only real projects can be deleted.
        assert!(delete(dir.path()).is_err() && dir.path().exists());
    }
}

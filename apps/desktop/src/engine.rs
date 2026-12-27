//! Runs a recording from start to end on its own thread. The window only shows
//! the result: Wayland stops drawing covered windows, and a recording must not
//! depend on that.

use crate::desktop::{Notifier, this_app};
use crate::settings::{self, NewLook, Settings, Source};
use crate::settings_window::place_name;
use crate::shelf::Shelf;
use crate::shortcuts::{Shortcuts, Taken, Way};
use crate::tray::Tray;
use crate::words::{self, bar as w, numbers, reason, why};
use anyhow::{Context, bail};
use eframe::egui::{self, ViewportCommand, ViewportId};
use serde_json::Value;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use swoomo_capture::x11::{self, Monitor};
use swoomo_control::{Server, Who, missing_folder, private_folder, program, read_report, recordings_folder, recordings_folders, running, send, write_report};
use swoomo_project::{Edit, Project};

/// Until a minimised window has left the picture, with the desktop's animation.
const VANISH: Duration = Duration::from_millis(450);
/// How long the shortcuts stay free without being asked for it again. So they
/// come back even if the window that wanted it has crashed.
const FREE: Duration = Duration::from_secs(3);
/// R17. A video that opens within this time needs no word about waiting.
const AT_ONCE: Duration = Duration::from_millis(400);

/// What the window, tray, shortcuts and notifications can ask for.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// Starts with the current settings. `ask` shows Wayland's picker.
    Record { ask: bool },
    /// Starts, or stops what is running.
    Toggle,
    TogglePause,
    Stop,
    Discard,
    /// Before recording begins, or while an MP4 is saved or a video opens.
    Cancel,
    /// R17. A video of this computer, for the editor.
    OpenVideo(PathBuf),
    SaveMp4,
    OpenFolder(PathBuf),
    /// Opens the editor for this recording.
    Edit(PathBuf),
    /// U8. Opens the window with all projects.
    Projects,
    /// To the trash, if there is one.
    Delete,
    Recover(PathBuf),
    IgnoreUnfinished,
    /// Back to the bar.
    Dismiss,
    Show,
    /// Someone chooses new shortcuts, so the old ones must reach that window.
    FreeKeys,
    /// Takes the shortcuts of the settings, whatever is taken now.
    TakeKeys,
    /// Something in the settings has changed.
    Settings,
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
    /// R17. A video of this computer becomes a project. From 0.0 to 1.0.
    Importing(f32),
    Done(Done),
}

/// Everything the window needs to draw.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub stage: Stage,
    pub seconds: f64,
    pub microphone: Option<f32>,
    pub system: Option<f32>,
    /// Whether the camera works, if one is recorded.
    pub camera: Option<bool>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    pub unfinished: Vec<PathBuf>,
    /// The timer would be in the picture, so the window is minimised.
    pub hidden: bool,
    /// The free part of another screen, for the timer.
    pub aside: Option<x11::Area>,
    /// The whole countdown, in seconds.
    pub countdown: u32,
    /// The editor has opened, and nobody has used the bar since. Then nobody
    /// must be filmed or heard, even if the desktop left the bar on the screen.
    pub away: Option<Instant>,
    /// Something to know, until then.
    pub note: Option<(String, Instant)>,
}

pub type Shared<T> = Arc<Mutex<T>>;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone)]
pub struct Handle {
    pub view: Shared<View>,
    pub settings: Shared<Settings>,
    /// The X11 window to record. Not a setting: windows come and go.
    pub window: Shared<Option<u32>>,
    /// R13. `None` while the shortcuts are free.
    pub keys: Shared<Option<Taken>>,
    /// How often the window was drawn.
    pub drawn: Arc<AtomicU32>,
    pub send: Sender<Do>,
}

impl Handle {
    pub fn ask(&self, d: Do) {
        let _ = self.send.send(d);
    }

    /// Shows what went wrong above the bar.
    pub fn fail(&self, why: &str) {
        lock(&self.view).error = Some(sentence(why));
    }

    /// Shows something above the bar for a while.
    pub fn note(&self, text: String, how_long: Duration) {
        lock(&self.view).note = Some((text, Instant::now() + how_long));
    }
}

/// Something long, on a thread of its own. It ends early if nobody waits for it
/// any more.
pub struct Work<T> {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    pub result: Receiver<Result<T, String>>,
}

impl<T: Send + 'static> Work<T> {
    /// `f` tells its function how far it is, from 0.0 to 1.0, and hears whether to
    /// go on.
    fn start(name: &str, f: impl FnOnce(&mut dyn FnMut(f64) -> bool) -> anyhow::Result<T> + Send + 'static) -> anyhow::Result<Self> {
        let (progress, cancel, (tx, result)) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)), channel());
        let (p, c) = (progress.clone(), cancel.clone());
        std::thread::Builder::new().name(name.into()).spawn(move || {
            let r = f(&mut |v| {
                p.store((v * 1000.0) as u32, Relaxed);
                !c.load(Relaxed)
            });
            let _ = tx.send(r.map_err(|e| why(&e)));
        })?;
        Ok(Self { progress, cancel, result })
    }
}

impl<T> Work<T> {
    pub fn part(&self) -> f32 {
        self.progress.load(Relaxed) as f32 / 1000.0
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }
}

impl<T> Drop for Work<T> {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// R17. A project that was a video before. Its length is in seconds.
pub struct Opened {
    pub project: PathBuf,
    seconds: f64,
    pub note: Option<String>,
}

/// R17. Makes a project from a video of this computer.
pub fn import(file: PathBuf) -> anyhow::Result<Work<Opened>> {
    let folder = recordings_folder()?;
    Work::start("import", move |go_on| {
        let i = swoomo_export::import(&file, &folder, go_on)?;
        Ok(Opened { project: i.project.dir().to_owned(), seconds: i.length as f64 / 1e9, note: i.note.map(reason) })
    })
}

/// R17, R20. Such a project has settings already: no zooms, and its sound as it is.
/// The rest comes from the settings.
pub fn dress_video(project: &Path, look: &NewLook) {
    match Project::open(project).and_then(|p| p.load_edit()) {
        Ok(edit) => dress(project, look, edit),
        Err(e) => eprintln!("the video looks as usual: {e:#}"),
    }
}

/// R20. Gives a new project the look that the settings say.
fn dress(project: &Path, look: &NewLook, mut edit: Edit) {
    let saved = Project::open(project).and_then(|p| {
        let sound = edit.sound;
        // The rest is still right when a look cannot be read.
        if let Err(e) = Shelf::open().dress(look, &mut edit, &p.pictures()) {
            eprintln!("the recording has the usual look: {e:#}");
        }
        // R17. The sound of a video is not a voice in the owner's microphone.
        if p.load()?.import.is_some() {
            edit.sound = sound;
        }
        if edit == Edit::default() { Ok(()) } else { p.save_edit(&edit) }
    });
    if let Err(e) = saved {
        eprintln!("the recording looks as usual: {e:#}");
    }
}

struct Engine {
    began: Instant,
    ctx: egui::Context,
    me: Handle,
    fake: bool,
    child: Option<Child>,
    project: PathBuf,
    /// When the recording begins.
    begin_at: Option<Instant>,
    export: Option<Work<PathBuf>>,
    import: Option<Work<Opened>>,
    tray: Option<Tray>,
    notifier: Option<Notifier>,
    shortcuts: Option<Shortcuts>,
    /// When to take them back.
    free_until: Option<Instant>,
    /// U5. The one of the menu in the top bar.
    language: usize,
    quit: bool,
}

pub struct Start {
    pub fake: bool,
    /// Begin at once, for a shortcut that found no window open.
    pub record: bool,
    /// Show this finished recording.
    pub done: Option<PathBuf>,
    /// What to say about it, or what went wrong.
    pub note: Option<String>,
}

pub fn start(ctx: &egui::Context, server: Server, start: Start) -> Handle {
    let (tx, rx) = channel();
    let me = Handle { view: Shared::default(), settings: Arc::new(Mutex::new(Settings::load())), window: Shared::default(), keys: Shared::default(), drawn: Arc::default(), send: tx };
    serve(server, me.clone());
    follow_settings(ctx.clone(), me.clone());
    let mut e = Engine {
        began: Instant::now(),
        ctx: ctx.clone(),
        me: me.clone(),
        fake: start.fake,
        child: None,
        project: PathBuf::new(),
        begin_at: None,
        export: None,
        import: None,
        tray: None,
        notifier: None,
        shortcuts: None,
        free_until: None,
        language: words::number(),
        quit: false,
    };
    let spawned = std::thread::Builder::new().name("engine".into()).spawn(move || {
        e.tray = Tray::start(e.me.clone());
        e.notifier = Notifier::start(e.me.clone());
        if start.done.is_none() {
            e.view().error = start.note.clone();
        }
        if running(Who::Recorder) {
            // The window was closed or crashed, and the recording went on.
            e.stage(Stage::Recording { paused: false });
        } else if let Some(p) = start.done {
            let seconds = length(&p);
            e.done(p, seconds, start.note);
        } else if start.record {
            e.handle(Do::Toggle);
        } else {
            // This one shows longer: the window has to open first.
            e.tell_folder(Duration::from_secs(9));
            if !e.fake {
                let found = recordings_folders().iter().flat_map(|f| swoomo_project::unfinished(f)).map(|p| p.dir().to_owned()).collect();
                e.view().unfinished = found;
            }
        }
        e.take_keys();
        e.run(&rx);
    });
    if let Err(e) = spawned {
        me.fail(&(w().cannot_start)(&why(&e.into())));
    }
    me
}

/// U3. The settings window can be in the editor, which is another program.
fn follow_settings(ctx: egui::Context, me: Handle) {
    settings::watch(move |_| {
        {
            // Read again under the lock: this window may just be changing them.
            let mut now = lock(&me.settings);
            *now = Settings::load();
            words::follow(now.language);
        }
        me.ask(Do::Settings);
        ctx.request_repaint();
    });
}

/// R13. For a settings window, which can be in another program. Answers how the
/// shortcuts work, once they are free or taken.
fn keys(me: &Handle, command: &str) -> Option<Value> {
    let wait = |taken: bool| {
        let since = Instant::now();
        while lock(&me.keys).is_some() != taken && since.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    match command {
        "keys" => wait(true),
        "free-keys" => {
            me.ask(Do::FreeKeys);
            wait(false);
        }
        "take-keys" => {
            *lock(&me.keys) = None;
            me.ask(Do::TakeKeys);
            wait(true);
        }
        _ => return None,
    }
    Some(serde_json::json!({ "way": lock(&me.keys).as_ref().map(|k| &k.way) }))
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
            let answer = match d {
                Some(d) => {
                    me.ask(d);
                    serde_json::json!({ "ok": true })
                }
                None => keys(&me, &q.command).unwrap_or_else(|| serde_json::json!({ "error": "unknown command" })),
            };
            q.answer(&answer);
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
                let id = window.context(w().window_first)?;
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
            let r = s.area.context(w().area_first)?.rect;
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
    match &s.camera_name {
        _ if !s.camera => {}
        Some(name) => add(&["--camera-name", name]),
        None => add(&["--camera"]),
    }
    // C10. Our own shortcuts would only be in the way.
    if s.keys {
        add(&["--keys", "--without-keys", &s.toggle_key, "--without-keys", &s.pause_key]);
        if s.keys_alone {
            add(&["--keys-alone"]);
        }
    }
    Ok(a)
}

/// Whether the timer would show up in the recording.
fn in_picture(source: Source, monitors: usize) -> bool {
    // With several screens on X11, the window moves to another one.
    source != Source::Window && monitors < 2
}

/// The free part of a screen that is not being recorded.
fn aside(all: &[Monitor], recorded: Option<&str>) -> Option<x11::Area> {
    let main = all.iter().find(|m| m.primary).or(all.first())?;
    let recorded = all.iter().find(|m| Some(m.name.as_str()) == recorded).unwrap_or(main);
    all.iter().find(|m| m.name != recorded.name).map(|m| m.work)
}

pub fn on_x11() -> bool {
    x11::monitors().is_ok()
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
            (Do::Record { ask }, Stage::Ready | Stage::Done(_)) => self.open(ask),
            (Do::Toggle, Stage::Ready | Stage::Done(_)) => {
                let window = lock(&self.me.settings).source == Source::Window;
                if window && lock(&self.me.window).is_none() && on_x11() && !self.fake {
                    self.show();
                    self.view().error = Some(w().window_then_record.into());
                    self.stage(Stage::Ready);
                    Ok(())
                } else {
                    self.open(false)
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
                self.export.as_ref().inspect(|e| e.cancel());
                Ok(())
            }
            (Do::Cancel, Stage::Importing(_)) => {
                self.import.as_ref().inspect(|i| i.cancel());
                Ok(())
            }
            (Do::OpenVideo(p), Stage::Ready | Stage::Done(_)) => self.import(p),
            (Do::SaveMp4, Stage::Done(d)) => self.save_mp4(d),
            (Do::Delete, Stage::Done(d)) => self.throw_away(&d.project),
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
            (Do::Edit(p), _) => crate::editor::open(&p),
            (Do::Projects, _) => crate::projects::open(),
            (Do::Show, _) => {
                self.show();
                Ok(())
            }
            (Do::FreeKeys, _) => {
                self.shortcuts = None;
                *lock(&self.me.keys) = None;
                self.free_until = Some(Instant::now() + FREE);
                Ok(())
            }
            (Do::TakeKeys, _) => {
                self.take_keys();
                Ok(())
            }
            (Do::Settings, _) => {
                let new = std::mem::replace(&mut self.language, words::number()) != self.language;
                if new {
                    self.tell();
                }
                let (toggle, pause) = self.wanted_keys();
                // What went wrong with them was said in the other language.
                let old = |k: &Taken| (&k.toggle, &k.pause) != (&toggle, &pause) || new && matches!(k.way, Way::Failed(_));
                if lock(&self.me.keys).as_ref().is_some_and(old) {
                    self.take_keys();
                }
                Ok(())
            }
            (Do::Quit, _) => {
                // A running recording goes on, and shows again at the next start.
                if matches!(stage, Stage::Opening | Stage::Countdown(_)) {
                    self.abandon();
                }
                // Half a video would stay on the disk for ever.
                if let Some(i) = self.import.take() {
                    i.cancel();
                    let _ = i.result.recv_timeout(Duration::from_secs(3));
                    self.stage(Stage::Ready);
                }
                self.quit = true;
                self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                self.ctx.request_repaint();
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.fail(&why(&e));
        }
    }

    fn wanted_keys(&self) -> (String, String) {
        let s = lock(&self.me.settings);
        (s.toggle_key.clone(), s.pause_key.clone())
    }

    /// R13.
    fn take_keys(&mut self) {
        // Frees the old ones first.
        (self.shortcuts, self.free_until) = (None, None);
        let (toggle, pause) = {
            // Another program may have changed them just now.
            let mut s = lock(&self.me.settings);
            *s = Settings::load();
            (s.toggle_key.clone(), s.pause_key.clone())
        };
        let s = Shortcuts::start(&self.me, &toggle, &pause);
        *lock(&self.me.keys) = Some(Taken { toggle, pause, way: s.way.clone() });
        self.shortcuts = Some(s);
        self.ctx.request_repaint();
    }

    /// U3. Where recordings go while the chosen folder is not there.
    fn tell_folder(&self, how_long: Duration) {
        if let (Some(_), Ok(usual)) = (missing_folder(), recordings_folder()) {
            self.me.note((w().folder_gone)(&place_name(&usual)), how_long);
        }
    }

    fn fail(&mut self, why: &str) {
        self.me.fail(why);
        self.show();
        self.tell();
    }

    /// Starts the recorder and lets it open the devices.
    fn open(&mut self, ask: bool) -> anyhow::Result<()> {
        if running(Who::Recorder) {
            bail!(w().already_recording);
        }
        let s = lock(&self.me.settings).clone();
        let monitors = x11::monitors();
        let aside = monitors.as_ref().ok().filter(|_| s.source != Source::Window).and_then(|m| aside(m, s.monitor.as_deref()));
        let monitors = monitors.map(|m| m.len());
        let args = arguments(&s, *lock(&self.me.window), ask, monitors.is_ok(), self.fake, name_by_time())?;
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
                .with_context(|| (w().cannot_run)(&recorder.display().to_string()))?
        };
        self.child = Some(child);
        self.begin_at = None;
        *self.view() = View { stage: Stage::Opening, hidden: in_picture(s.source, monitors.unwrap_or(1)), aside, countdown: s.countdown, ..View::default() };
        self.tell_folder(Duration::from_secs(6));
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
        if self.free_until.is_some_and(|t| Instant::now() > t) {
            self.take_keys();
        }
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
            Stage::Importing(_) => self.follow_import(),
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
            v.camera = s["camera"].as_bool();
            v.warnings = s["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str()).map(short).collect();
        }
        let state = s["state"].as_str().unwrap_or_default();
        match (stage, state) {
            (Stage::Opening, "ready") => {
                let wait = Duration::from_secs(self.view().countdown.into());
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
        if self.view().aside.is_some() {
            // The window has moved to the other screen by itself.
            std::thread::sleep(Duration::from_millis(150));
        }
        match send(Who::Recorder, "begin") {
            Ok(_) => self.stage(Stage::Recording { paused: false }),
            Err(e) => self.fail(&why(&e)),
        }
    }

    fn stop(&mut self, how: &str) -> anyhow::Result<()> {
        self.stage(Stage::Saving);
        // Answers once everything is on the disk. If it is gone, `ended` knows.
        let _ = send(Who::Recorder, how);
        self.reap();
        // After a restart, the recorder is not a known child. Its report is
        // there once nobody listens at its socket.
        let since = Instant::now();
        while running(Who::Recorder) && since.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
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
                    self.fail(&(w().recorder_gone_why)(&why(&e)));
                }
            } else {
                self.stage(Stage::Ready);
                crate::report::remember("the recorder is gone");
                self.fail(w().recorder_gone);
            }
            return;
        };
        let end = match r.ended.as_str() {
            "source_gone" => Some(w().window_closed.into()),
            "disk_full" => Some(w().disk_full.into()),
            "failed" => r.error.as_deref().map(reason),
            _ => None,
        };
        let all: Vec<String> = end.iter().map(|e| sentence(e)).chain(r.warnings.iter().map(|w| short(w))).collect();
        let note = Some(all.join("\n")).filter(|n| !n.is_empty());
        match r.ended.as_str() {
            "discarded" | "cancelled" => {}
            _ if r.seconds <= 0.0 => {}
            _ => self.prepare(&r.project),
        }
        match r.ended.as_str() {
            "discarded" | "cancelled" => {
                self.stage(Stage::Ready);
                self.show();
            }
            _ if r.seconds <= 0.0 => {
                self.stage(Stage::Ready);
                self.fail(&note.unwrap_or_else(|| w().nothing_recorded.into()));
            }
            _ if note.is_none() => self.edit(r.project, r.seconds),
            _ => self.done(r.project, r.seconds, note),
        }
    }

    /// Z1, R20. How a new recording looks at first: with automatic zooms or
    /// without, and with the look that the settings say.
    fn prepare(&self, project: &Path) {
        if project.join("project.json").exists() {
            return;
        }
        let (auto_zoom, look) = {
            let s = lock(&self.me.settings);
            (s.auto_zoom, s.new_look.clone())
        };
        dress(project, &look, Edit { auto_zoom, ..Edit::default() });
    }

    /// R17. Makes a project from a video of this computer, and opens it in the
    /// editor.
    fn import(&mut self, file: PathBuf) -> anyhow::Result<()> {
        let work = import(file)?;
        self.view().error = None;
        self.tell_folder(Duration::from_secs(6));
        // Mostly it is done before anyone could read what the bar says.
        match work.result.recv_timeout(AT_ONCE) {
            Err(RecvTimeoutError::Timeout) => {
                self.stage(Stage::Importing(work.part()));
                self.import = Some(work);
            }
            r => self.imported(r.ok(), false),
        }
        Ok(())
    }

    fn follow_import(&mut self) {
        let Some(i) = &self.import else { return self.stage(Stage::Ready) };
        match i.result.try_recv() {
            Err(TryRecvError::Empty) => {
                let part = i.part();
                self.view().stage = Stage::Importing(part);
                self.ctx.request_repaint();
            }
            r => {
                let cancelled = i.is_cancelled();
                self.import = None;
                self.imported(r.ok(), cancelled);
            }
        }
    }

    /// `None` if the import has crashed.
    fn imported(&mut self, r: Option<Result<Opened, String>>, cancelled: bool) {
        let why = match r {
            Some(Ok(o)) if cancelled => {
                let _ = delete(&o.project);
                None
            }
            Some(Ok(o)) => {
                let look = lock(&self.me.settings).new_look.clone();
                dress_video(&o.project, &look);
                return match o.note {
                    None => self.edit(o.project, o.seconds),
                    note => self.done(o.project, o.seconds, note),
                };
            }
            Some(Err(_)) if cancelled => None,
            Some(Err(why)) => Some(why),
            None => Some(reason("a thread crashed while opening the video")),
        };
        self.stage(Stage::Ready);
        if let Some(why) = why {
            self.fail(&why);
        }
    }

    /// Everything went well: the editor takes over, and the bar makes room.
    fn edit(&mut self, project: PathBuf, seconds: f64) {
        if let Err(e) = crate::editor::open(&project) {
            return self.done(project, seconds, Some(why(&e)));
        }
        {
            let mut v = self.view();
            (v.hidden, v.away) = (false, Some(Instant::now()));
        }
        self.stage(Stage::Ready);
        for c in [ViewportCommand::Visible(true), ViewportCommand::Minimized(true)] {
            self.ctx.send_viewport_cmd_to(ViewportId::ROOT, c);
        }
        self.ctx.request_repaint();
    }

    fn done(&mut self, project: PathBuf, seconds: f64, note: Option<String>) {
        let was_hidden = std::mem::take(&mut self.view().hidden);
        if !on_x11() && (was_hidden || self.is_unseen()) {
            self.restart(Some(&project), note.as_deref());
        }
        self.stage(Stage::Done(Done { project, seconds, note: note.map(|n| sentence(&n)), mp4: Mp4::None }));
        self.show();
    }

    /// Wayland does not say that a window is minimised or covered. It only
    /// stops drawing it.
    fn is_unseen(&self) -> bool {
        let before = self.me.drawn.load(Relaxed);
        // A new window may take a moment, or open behind another one. Without
        // this, the app could restart for ever.
        if before == 0 || self.began.elapsed() < Duration::from_secs(3) {
            return false;
        }
        self.ctx.request_repaint();
        std::thread::sleep(Duration::from_millis(400));
        self.me.drawn.load(Relaxed) == before
    }

    /// Wayland apps cannot bring a minimised window back. A new process gets a
    /// new window, which does appear. Returns only if that fails.
    fn restart(&self, done: Option<&Path>, note: Option<&str>) {
        use std::os::unix::process::CommandExt;
        let options = [("--done", done.map(Path::as_os_str)), ("--note", note.map(OsStr::new))];
        let options = options.into_iter().filter_map(|(name, v)| Some([OsStr::new(name), v?])).flatten();
        let _ = this_app().args(self.fake.then_some("--fake")).args(options).exec();
    }

    fn show(&mut self) {
        let (stage, error, away) = {
            let mut v = self.view();
            (v.stage.clone(), v.error.clone(), v.away.take().is_some())
        };
        let again = match &stage {
            Stage::Ready | Stage::Recording { .. } => Some((None, error.as_deref())),
            // A restart would end an export.
            Stage::Done(d) if self.export.is_none() => Some((Some(d.project.as_path()), d.note.as_deref())),
            _ => None,
        };
        if let Some((done, note)) = again.filter(|_| !on_x11() && (away || self.is_unseen())) {
            self.restart(done, note);
        }
        for c in [ViewportCommand::Visible(true), ViewportCommand::Minimized(false), ViewportCommand::Focus] {
            self.ctx.send_viewport_cmd_to(ViewportId::ROOT, c);
        }
        self.ctx.request_repaint();
    }

    fn recover(&mut self, project: &Path) -> anyhow::Result<()> {
        let o = Command::new(program("swoomo")).arg("recover").arg(project).output().context(w().no_recovery)?;
        if !o.status.success() {
            let said = String::from_utf8_lossy(&o.stderr);
            bail!((w().not_recovered)(&reason(said.trim().trim_start_matches("swoomo: "))));
        }
        self.view().unfinished.retain(|p| p != project);
        self.prepare(project);
        self.done(project.to_owned(), length(project), Some(w().recovered.into()));
        Ok(())
    }

    fn save_mp4(&mut self, d: &Done) -> anyhow::Result<()> {
        if self.export.is_some() {
            return Ok(());
        }
        let project = Project::open(&d.project)?;
        let edit = project.load_edit()?;
        let out = free_name(&d.project, "mp4");
        self.export = Some(Work::start("export", move |go_on| {
            // U8. Nobody may move it meanwhile.
            let _hold = swoomo_export::hold(project.dir());
            swoomo_export::export(&project, &edit, &swoomo_export::Settings::default(), &out, go_on)?;
            Ok(out)
        })?);
        self.mp4(Mp4::Working(0.0));
        Ok(())
    }

    /// U8. The window with all projects can bring it back, or the desktop.
    fn throw_away(&mut self, project: &Path) -> anyhow::Result<()> {
        let name = swoomo_export::name_of(project);
        match crate::manage::throw_away(project) {
            Ok(None) => delete(project)?,
            Ok(Some(_)) => self.me.note((words::projects().in_trash)(&name), Duration::from_secs(5)),
            Err(no) => {
                self.fail(&crate::manage::why_not(&no, &name, ""));
                return Ok(());
            }
        }
        self.stage(Stage::Ready);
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
            Err(TryRecvError::Empty) => return self.mp4(Mp4::Working(e.part())),
            Ok(Ok(path)) => Mp4::Saved(path),
            Ok(Err(_)) if e.is_cancelled() => Mp4::None,
            Ok(Err(why)) => Mp4::Failed(why),
            Err(_) => Mp4::Failed(w().export_crashed.into()),
        };
        self.export = None;
        self.mp4(now);
    }
}

/// Error messages are written to follow other words, so they start small. And "~"
/// is easier to read than the path of the home folder.
pub fn sentence(s: &str) -> String {
    let mut c = s.chars();
    let mut out: String = c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect();
    if let Some(home) = std::env::var("HOME").ok().filter(|h| h.len() > 1) {
        out = out.replace(&home, "~");
    }
    if !out.ends_with(['.', '!', '?', ')', '。', '！', '？', '）']) {
        out += numbers().full_stop;
    }
    out
}

/// What happened and why, but not what lies behind that: there is room for one
/// line. The recorder says it in English.
fn short(s: &str) -> String {
    sentence(&reason(s.match_indices(": ").nth(1).map_or(s, |(n, _)| &s[..n])))
}

/// Removes a recording for good. Refuses anything that is not a project.
pub fn delete(project: &Path) -> anyhow::Result<()> {
    let opened = Project::open(project)?;
    // E21. The small copy shows the same as the recording.
    if let Ok(cache) = swoomo_control::cache_folder() {
        swoomo_export::forget(&opened, &cache);
    }
    std::fs::remove_dir_all(project).with_context(|| (w().cannot_delete)(&project.display().to_string()))
}

/// Beside the project, without replacing an earlier video. `kind` is "mp4" or "gif".
pub fn free_name(project: &Path, kind: &str) -> PathBuf {
    let first = project.with_extension(kind);
    let stem = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let others = (2..).map(|n| project.with_file_name(format!("{stem} ({n}).{kind}")));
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
    (w().new_name)(&format!("{}-{:02}-{:02} {:02}.{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min))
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
        s.camera = true;
        assert!(args(&s, None, true).ends_with("--mic-name usb mic --camera"));
        s.camera_name = Some("HD Webcam".into());
        assert!(args(&s, None, true).ends_with("--mic-name usb mic --camera-name HD Webcam"));
        s.camera = false;
        s.keys_alone = true;
        assert!(args(&s, None, true).ends_with("--mic-name usb mic"), "C10: off as a whole");
        s.keys = true;
        assert!(args(&s, None, true).ends_with("--keys --without-keys Ctrl+Alt+R --without-keys Ctrl+Alt+P --keys-alone"));
    }

    #[test]
    fn the_timer_hides_only_when_it_would_be_recorded() {
        assert!(in_picture(Source::Screen, 1) && in_picture(Source::Area, 1));
        assert!(!in_picture(Source::Window, 1));
        let screen = |name: &str, x, primary| Monitor {
            name: name.into(),
            area: x11::Area { x, y: 0, width: 1920, height: 1080 },
            work: x11::Area { x, y: 0, width: 1920, height: 1040 },
            primary,
        };
        let two = [screen("A", 0, true), screen("B", 1920, false)];
        assert_eq!(aside(&two, None), Some(two[1].work));
        assert_eq!(aside(&two, Some("B")), Some(two[0].work));
        assert_eq!(aside(&two[..1], None), None);
    }

    #[test]
    fn errors_read_as_sentences() {
        assert_eq!(sentence("cannot reach the sound server"), "Cannot reach the sound server.");
        assert_eq!(sentence("Choose a window first."), "Choose a window first.");
        assert_eq!(sentence("éteint"), "Éteint.");
        assert_eq!(sentence("没有权限"), "没有权限.");
        assert_eq!(sentence("无法打开（错误 5）"), "无法打开（错误 5）");
        let home = std::env::var("HOME").unwrap();
        assert_eq!(sentence(&format!("cannot open {home}/a.b")), "Cannot open ~/a.b.");
        assert_eq!(short("recording without microphone: no sound server found: refused (os error 111)"), "Recording without microphone: no sound server found.");
        assert_eq!(short("only 900 MB of disk space left"), "Only 900 MB of disk space left.");
    }

    #[test]
    fn an_earlier_video_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("Recording 2026-12-22 09.15.swoomo");
        let first = free_name(&p, "mp4");
        assert_eq!(first.file_name().unwrap(), "Recording 2026-12-22 09.15.mp4");
        std::fs::write(&first, "").unwrap();
        assert_eq!(free_name(&p, "mp4").file_name().unwrap(), "Recording 2026-12-22 09.15 (2).mp4");
        // X2. A GIF does not get in the way of a video.
        assert_eq!(free_name(&p, "gif").file_name().unwrap(), "Recording 2026-12-22 09.15.gif");
        // Only real projects can be deleted.
        assert!(delete(dir.path()).is_err() && dir.path().exists());
    }
}

//! Turns captured pictures, cursor, clicks, shortcuts and sound into a project
//! folder.
//!
//! `Recorder::arm` opens everything, so slow devices are ready when the
//! countdown ends. `begin` starts the first section. Every pause, size change
//! and encoder change ends one section and starts the next.

mod camera;
mod disk;
mod recover;
mod sound;
mod video;
mod writer;

pub use recover::recover;
pub use sound::Sound;
pub use swoomo_camera::Choice as Camera;

use anyhow::{Context, anyhow, ensure};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use swoomo_audio::ClockReading;
use swoomo_capture::{CaptureBackend, Captured, End, now_ns};
use swoomo_project::{Backend, ClickSource, CursorSource, Project, Recording, Source, Track};

pub struct Options {
    /// Folder that holds all projects.
    pub parent: PathBuf,
    pub name: String,
    pub capture: Box<dyn CaptureBackend>,
    pub backend: Backend,
    pub source: Source,
    pub microphone: Option<Sound>,
    pub system: Option<Sound>,
    /// R5.
    pub camera: Option<Camera>,
    /// C10. None saves no shortcuts.
    pub keys: Option<Keys>,
    /// Below this many free bytes the recording is saved and stopped.
    pub min_free: u64,
    /// A new section starts before a file gets larger than this.
    pub max_file: u64,
}

/// C10. Which pressed keys to save.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keys {
    /// Also the few that write nothing, such as Esc and F5, without Ctrl.
    pub alone: bool,
    /// Not these, such as "Ctrl+Alt+R": the ones that control Swoomo.
    pub without: Vec<String>,
}

pub const DEFAULT_MIN_FREE: u64 = 500_000_000;
/// Many USB sticks (FAT32) hold no file over 4 GB.
pub const DEFAULT_MAX_FILE: u64 = 3_900_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Devices are open, nothing is saved yet.
    Armed,
    Recording,
    Paused,
    Finished,
}

/// Something the user should know. The recording goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// The track could not start, and why.
    NoSound(Track, String),
    /// The track stopped delivering, for example an unplugged microphone.
    SoundStopped(Track),
    /// The camera could not start, and why.
    NoCamera(String),
    /// The camera stopped in the middle, and why.
    CameraStopped(String),
    NoClicks,
    /// C1. The desktop cannot say where the pointer is, so it is a part of the picture.
    NoPointer,
    /// C10. Nobody has allowed it on this desktop.
    NoKeys,
    LowDisk { free: u64 },
}

/// Why a recording ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    Stopped,
    SourceGone,
    DiskFull,
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct Status {
    pub state: State,
    /// Length of the result so far, without pauses.
    pub recorded_ns: i64,
    pub pictures: u64,
    /// Pictures lost because the computer was too slow.
    pub dropped: u64,
    /// Loudest recent sound, from 0.0 to 1.0. `None` without that track.
    pub microphone: Option<f32>,
    pub system: Option<f32>,
    /// Whether the camera works. `None` if nobody asked for one.
    pub camera: Option<bool>,
    pub warnings: Vec<Warning>,
    pub ended: Option<Ended>,
}

enum Msg {
    Captured(Captured),
    Begin(i64),
    Pause(i64),
    Clock(Track, ClockReading),
    Warn(Warning),
    End(Ended, i64),
}

pub struct Recorder {
    project: Project,
    status: Arc<Mutex<Status>>,
    to_writer: Sender<Msg>,
    stop: Arc<AtomicBool>,
    writer: Option<JoinHandle<()>>,
    others: Vec<JoinHandle<()>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Recorder {
    /// Creates the project and opens the screen, sound and camera.
    pub fn arm(o: Options) -> anyhow::Result<Self> {
        let project = Project::create(&o.parent, &o.name)?;
        let armed = Self::arm_in(project.clone(), o);
        if armed.is_err() {
            // Only this new, still empty folder.
            let _ = std::fs::remove_dir_all(project.dir());
        }
        armed
    }

    fn arm_in(project: Project, o: Options) -> anyhow::Result<Self> {
        let free = disk::free_bytes(project.dir());
        ensure!(free >= o.min_free, "there is not enough free disk space to record ({} MB left)", free / 1_000_000);
        let mut capture = o.capture;
        let mut recording = Recording::new(o.backend, o.source, now_ns());
        let has_pointer = capture.has_pointer();
        if !has_pointer {
            recording.cursor = CursorSource::InPicture;
        }
        // Without a pointer, nobody knows where a click was.
        let has_clicks = has_pointer && capture.has_clicks();
        recording.clicks = match (has_clicks, o.backend) {
            (false, _) => ClickSource::None,
            (true, Backend::Portal) => ClickSource::Helper,
            (true, _) => ClickSource::X11,
        };
        recording.keys = o.keys.as_ref().is_some_and(|k| capture.hear_keys(k.alone));
        let no_keys = o.keys.is_some() && !recording.keys;
        let without = o.keys.map(|k| k.without).unwrap_or_default();
        project.save(&recording)?;

        let status = Arc::new(Mutex::new(Status {
            state: State::Armed,
            recorded_ns: 0,
            pictures: 0,
            dropped: 0,
            microphone: None,
            system: None,
            camera: None,
            warnings: [(!has_pointer).then_some(Warning::NoPointer), (has_pointer && !has_clicks).then_some(Warning::NoClicks), no_keys.then_some(Warning::NoKeys)].into_iter().flatten().collect(),
            ended: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (to_writer, inbox) = channel();

        // Beside the sound, because both take a moment.
        let camera = o.camera.map(|c| camera::Filmed::start(c, to_writer.clone()));
        let mut tracks = vec![];
        for (track, sound) in [(Track::Microphone, o.microphone), (Track::System, o.system)] {
            let Some(sound) = sound else { continue };
            // A recording without sound is better than no recording.
            match sound::Recorded::start(track, &sound) {
                Ok(t) => tracks.push(Arc::new(t)),
                Err(e) => lock(&status).warnings.push(Warning::NoSound(track, format!("{e:#}"))),
            }
        }

        let camera = camera.map(|c| c.and_then(camera::Starting::finish));
        lock(&status).camera = camera.as_ref().map(Result::is_ok);
        let camera = match camera.transpose() {
            Ok(c) => c,
            Err(e) => {
                lock(&status).warnings.push(Warning::NoCamera(format!("{e:#}")));
                None
            }
        };

        let limits = (o.min_free, o.max_file);
        let writer = writer::Writer::new(project.clone(), recording, tracks.clone(), camera, status.clone(), limits, without)?;
        let (writer_stop, name) = (stop.clone(), |n: &str| std::thread::Builder::new().name(n.into()));
        let writer = name("writer").spawn(move || {
            writer.run(&inbox);
            writer_stop.store(true, Relaxed);
        })?;

        let mut others = vec![];
        let (tx, s) = (to_writer.clone(), stop.clone());
        others.push(name("capture").spawn(move || {
            let end = capture.run(&mut |c| drop(tx.send(Msg::Captured(c))), &s);
            let why = match end {
                Ok(End::Stopped) => return,
                Ok(End::SourceGone) => Ended::SourceGone,
                Err(e) => Ended::Failed(format!("{e:#}")),
            };
            let _ = tx.send(Msg::End(why, now_ns()));
        })?);
        if !tracks.is_empty() {
            let (tx, s, st) = (to_writer.clone(), stop.clone(), status.clone());
            others.push(name("sound clock").spawn(move || sound::watch(&tracks, &tx, &st, &s))?);
        }
        Ok(Self { project, status, to_writer, stop, writer: Some(writer), others })
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Starts recording, or goes on after a pause.
    pub fn begin(&self) {
        let _ = self.to_writer.send(Msg::Begin(now_ns()));
    }

    pub fn pause(&self) {
        let _ = self.to_writer.send(Msg::Pause(now_ns()));
    }

    pub fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    /// Saves everything and closes the devices.
    pub fn stop(mut self) -> anyhow::Result<Status> {
        self.finish()?;
        Ok(self.status())
    }

    fn finish(&mut self) -> anyhow::Result<()> {
        let Some(writer) = self.writer.take() else { return Ok(()) };
        let _ = self.to_writer.send(Msg::End(Ended::Stopped, now_ns()));
        writer.join().map_err(|_| anyhow!("the recorder crashed")).context("the recording may be incomplete")?;
        self.stop.store(true, Relaxed);
        for t in self.others.drain(..) {
            let _ = t.join();
        }
        Ok(())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

//! E6, E21. What the editor makes while nobody waits for it: the small copy of
//! the recording, and the waves of its sounds.

use crate::engine::lock;
use eframe::egui;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use swoomo_control::Who;
use swoomo_export::{LIMIT, Movie, Small, Wave};
use swoomo_project::Track;

#[derive(Default)]
struct State {
    /// The white line's moment in the recording. The copy begins there.
    near: AtomicI64,
    /// Something more important needs the computer.
    wait: AtomicBool,
    quit: AtomicBool,
    /// The copy is on its way.
    making: AtomicBool,
    small: Mutex<Option<Arc<Small>>>,
    waves: Mutex<[Option<Arc<Wave>>; 2]>,
}

pub struct Background(Arc<State>);

impl Background {
    /// `copy` is whether the user wants the small copy. The waves come anyway.
    pub fn start(movie: Arc<Movie>, copy: bool, ctx: egui::Context) -> Self {
        let state = Arc::new(State::default());
        let s = state.clone();
        let _ = std::thread::Builder::new().name("small copy".into()).spawn(move || work(&movie, copy, &s, &ctx));
        Self(state)
    }

    /// Where the white line is, and whether the work has to wait.
    pub fn tell(&self, near: i64, wait: bool) {
        self.0.near.store(near, Relaxed);
        self.0.wait.store(wait, Relaxed);
    }

    /// The copy as soon as it can be used, also while it is not complete.
    pub fn small(&self) -> Option<Arc<Small>> {
        lock(&self.0.small).clone()
    }

    /// How much of the copy is there, from 0.0 to 1.0. None if nobody has to know.
    pub fn progress(&self) -> Option<f32> {
        let making = self.0.making.load(Relaxed);
        self.small().filter(|_| making).map(|s| s.done()).filter(|d| *d < 1.0)
    }

    /// Of the microphone as it was recorded, and of the computer's sound.
    pub fn waves(&self) -> [Option<Arc<Wave>>; 2] {
        lock(&self.0.waves).clone()
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        self.0.quit.store(true, Relaxed);
    }
}

/// This thread, and those that it starts, get the processor only when others
/// leave some of it.
pub fn be_nice(by: i32) {
    // SAFETY: a plain C call. On Linux, 0 is the thread that calls.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, by) };
}

/// A recording must never lose pictures to work that can wait.
#[derive(Default)]
pub struct Recorder(Cell<Option<(bool, Instant)>>);

impl Recorder {
    /// Whether something is being recorded. It looks once a second.
    pub fn runs(&self) -> bool {
        match self.0.get() {
            Some((runs, at)) if at.elapsed() < Duration::from_secs(1) => runs,
            _ => {
                let runs = swoomo_control::running(Who::Recorder);
                self.0.set(Some((runs, Instant::now())));
                runs
            }
        }
    }
}

fn work(movie: &Movie, copy: bool, s: &State, ctx: &egui::Context) {
    be_nice(19);
    let cache = swoomo_control::cache_folder().ok();
    let small = match Small::open(movie, cache.as_deref()) {
        Ok(v) => Arc::new(v),
        Err(e) => return eprintln!("there will be no small copy: {e:#}"),
    };
    s.making.store(copy, Relaxed);
    *lock(&s.small) = Some(small.clone());
    ctx.request_repaint();
    let recorder = Recorder::default();
    let go_on = || loop {
        if s.quit.load(Relaxed) {
            return false;
        }
        if !s.wait.load(Relaxed) && !recorder.runs() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // The waves are quick to make, and the timeline looks empty without them.
    for (i, track) in [Track::Microphone, Track::System].into_iter().enumerate() {
        match Wave::open(movie, small.dir(), track, go_on) {
            Ok(w) => lock(&s.waves)[i] = w.map(Arc::new),
            Err(e) => eprintln!("a sound has no wave: {e:#}"),
        }
        ctx.request_repaint();
    }
    if copy {
        small.make(movie, || s.near.load(Relaxed), go_on);
        s.making.store(false, Relaxed);
        ctx.request_repaint();
    }
    if copy && std::env::var_os("SWOOMO_STATS").is_some() && !s.quit.load(Relaxed) {
        println!("small copy: {:.0} % is there", small.done() * 100.0);
    }
    if let Some(c) = cache {
        swoomo_export::clean(&c, LIMIT, small.dir());
    }
}

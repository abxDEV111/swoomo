//! A1, A2. A thread that takes the noise out of the microphone, finds out whether
//! anybody speaks, and makes the waves of the cleaned voice. What someone waits
//! for comes first. The rest follows, so that the other modes can be heard at
//! once. Until then, the microphone sounds as it was recorded.

use super::background::{Recorder, be_nice};
use crate::engine::lock;
use crate::words::why;
use anyhow::Context;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use swoomo_export::{FREE, Movie, Quieter, Spoken, Wave, folder};
use swoomo_project::{Edit, Track, Voice};

const MODES: [Voice; 3] = [Voice::Clean, Voice::Podcast, Voice::Loud];

#[derive(Default)]
struct State {
    /// The mode that is wanted. It is `Off` if someone only has to find out
    /// whether anybody speaks, or when, and None if there is nothing to do.
    wish: Mutex<Option<Voice>>,
    bell: Condvar,
    quit: AtomicBool,
    /// How much of the noise is out, while that is going on.
    part: Mutex<Option<f32>>,
    spoken: Mutex<Option<Arc<Spoken>>>,
    waves: Mutex<[Option<Arc<Wave>>; 3]>,
    /// Why it does not work. Another wish is another try.
    error: Mutex<Option<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Job {
    /// Take out the noise.
    Clean,
    /// Find out how loud each moment has to be in this mode.
    Listen(Voice),
    Wave(Voice),
}

impl State {
    /// What is missing, the most important first.
    fn missing(&self, wish: Voice) -> Option<Job> {
        let Some(spoken) = lock(&self.spoken).clone() else { return Some(Job::Clean) };
        if !spoken.speaks() {
            return None;
        }
        let waves = lock(&self.waves);
        MODES.iter().filter(|m| **m == wish).chain(&MODES).find_map(|m| {
            let wave = &waves[MODES.iter().position(|v| v == m)?];
            if !spoken.is_ready(*m) { Some(Job::Listen(*m)) } else { wave.is_none().then_some(Job::Wave(*m)) }
        })
    }

    /// Waits for the next thing to do. None at the end.
    fn next(&self) -> Option<(Voice, Job)> {
        let mut wish = lock(&self.wish);
        while !self.quit.load(Relaxed) {
            if let Some(v) = wish.filter(|_| lock(&self.error).is_none())
                && let Some(job) = self.missing(v)
            {
                return Some((v, job));
            }
            wish = self.bell.wait(wish).unwrap_or_else(|e| e.into_inner());
        }
        None
    }

    /// The thread looks again whether there is something to do.
    fn wake(&self, change: impl FnOnce(&mut Option<Voice>)) {
        change(&mut lock(&self.wish));
        self.bell.notify_all();
    }
}

pub struct Hearing(Arc<State>);

impl Hearing {
    /// Nothing happens until `tell` says what is wanted.
    pub fn start(movie: Arc<Movie>, ctx: egui::Context) -> Self {
        let state = Arc::new(State::default());
        if movie.has_sound(Track::Microphone) {
            let s = state.clone();
            let _ = std::thread::Builder::new().name("voice".into()).spawn(move || work(&movie, &s, &ctx));
        }
        Self(state)
    }

    /// What these settings need.
    pub fn tell(&self, edit: &Edit) {
        let sound = edit.sound;
        let wish = Some(sound.voice).filter(|v| !edit.rows.microphone.hidden && (*v != Voice::Off || !sound.heard || Quieter::is_wanted(edit)));
        if *lock(&self.0.wish) != wish {
            *lock(&self.0.error) = None;
            self.0.wake(|w| *w = wish);
        }
    }

    /// Whether anybody speaks. None until that is known.
    pub fn speaks(&self) -> Option<bool> {
        lock(&self.0.spoken).as_ref().map(|s| s.speaks())
    }

    /// The cleaned microphone, as soon as this mode can be heard.
    pub fn ready(&self, voice: Voice) -> Option<Arc<Spoken>> {
        lock(&self.0.spoken).clone().filter(|s| s.is_ready(voice))
    }

    /// If someone has deleted the files, they are made again.
    pub fn look(&self) {
        if self.ready(Voice::Off).is_some_and(|s| !s.is_there()) {
            self.0.wake(|_| *lock(&self.0.spoken) = None);
        }
    }

    /// The microphone as this mode makes it.
    pub fn wave(&self, voice: Voice) -> Option<Arc<Wave>> {
        lock(&self.0.waves)[MODES.iter().position(|m| *m == voice)?].clone()
    }

    /// From 0.0 to 1.0, while the noise is being taken out.
    pub fn progress(&self) -> Option<f32> {
        *lock(&self.0.part)
    }

    pub fn error(&self) -> Option<String> {
        lock(&self.0.error).clone()
    }
}

impl Drop for Hearing {
    fn drop(&mut self) {
        self.0.quit.store(true, Relaxed);
        self.0.wake(|_| {});
    }
}

fn work(movie: &Movie, s: &State, ctx: &egui::Context) {
    be_nice(19);
    let recorder = Recorder::default();
    while let Some((wish, job)) = s.next() {
        // What nobody wants any more has to wait, and so has everything while
        // something is recorded.
        let wanted = || !s.quit.load(Relaxed) && *lock(&s.wish) == Some(wish);
        let go_on = || {
            while wanted() && recorder.runs() {
                std::thread::sleep(Duration::from_millis(100));
            }
            wanted()
        };
        let done = match job {
            Job::Clean => clean(movie, s, ctx, &go_on),
            Job::Listen(v) => s.spoken().map_or(Ok(true), |t| t.listen(v, &go_on)).map(drop),
            Job::Wave(v) => s.spoken().map_or(Ok(None), |t| Wave::of_voice(movie, &t, v, go_on)).map(|w| {
                if let (Some(w), Some(n)) = (w, MODES.iter().position(|m| *m == v)) {
                    lock(&s.waves)[n] = Some(Arc::new(w));
                }
            }),
        };
        *lock(&s.part) = None;
        if let Err(e) = done {
            // Somebody may just have deleted the files.
            if s.spoken().is_some_and(|t| !t.is_there()) {
                *lock(&s.spoken) = None;
            } else {
                eprintln!("the voice stays as it is: {e:#}");
                *lock(&s.error) = Some(why(&e));
            }
        }
        ctx.request_repaint();
    }
}

impl State {
    fn spoken(&self) -> Option<Arc<Spoken>> {
        lock(&self.spoken).clone()
    }
}

fn clean(movie: &Movie, s: &State, ctx: &egui::Context, go_on: &dyn Fn() -> bool) -> anyhow::Result<()> {
    let cache = swoomo_control::cache_folder()?;
    let dir = folder(movie, &cache).with_context(|| format!("cannot write in {}", cache.display()))?;
    // Half of the computer stays free for what someone sees and hears.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).max(1);
    let new = Spoken::make(movie, &dir, FREE, threads, &mut |part| {
        *lock(&s.part) = Some(part);
        ctx.request_repaint();
        go_on()
    })?;
    if let Some(new) = new {
        *lock(&s.spoken) = Some(Arc::new(new));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::{Row, Sound};

    #[test]
    fn a2_only_what_is_needed_is_made() {
        let h = Hearing(Arc::default());
        let mut edit = Edit::default();
        let wish = |e: &Edit| {
            h.tell(e);
            *lock(&h.0.wish)
        };
        // New recordings: is there a voice, and if so, without noise.
        assert_eq!(wish(&edit), Some(Voice::Clean));
        assert_eq!(h.0.next(), Some((Voice::Clean, Job::Clean)));
        edit.sound.voice = Voice::Off;
        assert_eq!(wish(&edit), Some(Voice::Off));
        edit.sound.heard = true;
        assert_eq!(wish(&edit), None);
        edit.sound = Sound { voice: Voice::Loud, ..edit.sound };
        *lock(&h.0.error) = Some("no room".into());
        assert_eq!((wish(&edit), h.error()), (Some(Voice::Loud), None), "another wish is another try");
        // A3. The music gets quieter while someone speaks, whatever the mode.
        edit.sound = Sound { voice: Voice::Off, ..edit.sound };
        edit.music = Some(swoomo_project::Music { quieter: false, ..Default::default() });
        assert_eq!(wish(&edit), None);
        edit.music = Some(swoomo_project::Music::default());
        assert_eq!(wish(&edit), Some(Voice::Off));
        // Nobody hears a muted microphone.
        edit.rows.microphone = Row { hidden: true, locked: false };
        assert_eq!(wish(&edit), None);
        // The end wakes up a thread that waits.
        let s = h.0.clone();
        let waits = std::thread::spawn(move || s.next());
        drop(h);
        assert_eq!(waits.join().unwrap(), None);
    }
}

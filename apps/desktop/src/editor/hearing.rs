//! A3, A8. A thread that listens to the microphone and to voices that were recorded
//! afterwards. It makes the waves of those voices, and finds out when somebody speaks,
//! if the music has to get quieter then. It never changes a sound.

use super::background::{Recorder, be_nice};
use crate::engine::lock;
use eframe::egui;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use swoomo_export::{Movie, Quieter, Talk, Talks, Wave};
use swoomo_project::{Edit, Track};

/// Which voice it is: the recorded one, or the name of the file of another one.
type Whose = Option<String>;

/// What is wanted.
#[derive(Debug, Clone, Default, PartialEq)]
struct Wish {
    /// When somebody speaks. That is only for the music.
    talk: bool,
    recorded: bool,
    takes: Vec<String>,
}

/// What is known about one voice.
#[derive(Default)]
struct Found {
    /// A8. `Background` makes that of the microphone.
    wave: Option<Arc<Wave>>,
    talk: Option<Arc<Talk>>,
    /// Its file cannot be read. Perhaps it has been deleted.
    gone: bool,
}

#[derive(Default)]
struct State {
    wish: Mutex<Wish>,
    bell: Condvar,
    quit: AtomicBool,
    /// The recording has a microphone.
    there: bool,
    found: Mutex<BTreeMap<Whose, Found>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Job {
    Wave,
    Talk,
}

impl State {
    /// What is missing, the most important first.
    fn missing(&self, wish: &Wish) -> Option<(Whose, Job)> {
        let mut found = lock(&self.found);
        let takes = || wish.takes.iter().cloned().map(|t| (Some(t), Job::Wave));
        let own = (wish.recorded && self.there).then_some(None);
        let talks = own.into_iter().chain(wish.takes.iter().cloned().map(Some)).map(|w| (w, Job::Talk)).filter(|_| wish.talk);
        takes().chain(talks).find(|(whose, job)| {
            let f = found.entry(whose.clone()).or_default();
            !f.gone && match job {
                Job::Wave => f.wave.is_none(),
                Job::Talk => f.talk.is_none(),
            }
        })
    }

    /// Waits for the next thing to do. None at the end.
    fn next(&self) -> Option<(Whose, Job)> {
        let mut wish = lock(&self.wish);
        while !self.quit.load(Relaxed) {
            if let Some(next) = self.missing(&wish) {
                return Some(next);
            }
            wish = self.bell.wait(wish).unwrap_or_else(|e| e.into_inner());
        }
        None
    }

    /// The thread looks again whether there is something to do.
    fn wake(&self, change: impl FnOnce(&mut Wish)) {
        change(&mut lock(&self.wish));
        self.bell.notify_all();
    }

    /// Whether someone still waits for this.
    fn wants(&self, whose: &Whose, job: Job) -> bool {
        let now = lock(&self.wish);
        whose.as_ref().map_or(now.recorded, |file| now.takes.contains(file)) && (job == Job::Wave || now.talk)
    }

    fn note(&self, whose: &Whose, change: impl FnOnce(&mut Found)) {
        change(lock(&self.found).entry(whose.clone()).or_default());
    }
}

pub struct Hearing(Arc<State>);

impl Hearing {
    /// Nothing happens until `tell` says what is wanted.
    pub fn start(movie: Arc<Movie>, ctx: egui::Context) -> Self {
        let state = Arc::new(State { there: movie.has_sound(Track::Microphone), ..State::default() });
        let s = state.clone();
        let _ = std::thread::Builder::new().name("voice".into()).spawn(move || work(&movie, &s, &ctx));
        Self(state)
    }

    /// What these settings need.
    pub fn tell(&self, edit: &Edit) {
        let wish = Wish { talk: Quieter::is_wanted(edit), recorded: edit.sound.recorded, takes: edit.takes.iter().map(|t| t.file.clone()).collect() };
        if *lock(&self.0.wish) != wish {
            self.0.wake(|w| *w = wish);
        }
    }

    /// Everybody whose voice is known already.
    pub fn talks(&self) -> Talks {
        let mut all = Talks::default();
        for (whose, f) in &*lock(&self.0.found) {
            if let Some(t) = f.talk.clone() {
                match whose {
                    None => all.recorded = Some(t),
                    Some(file) => drop(all.takes.insert(file.clone(), t)),
                }
            }
        }
        all
    }

    /// A8. How loud a voice is that was recorded afterwards.
    pub fn take_wave(&self, file: &str) -> Option<Arc<Wave>> {
        lock(&self.0.found).get(&Some(file.to_owned()))?.wave.clone()
    }

    /// A8. Nobody can read this file.
    pub fn is_gone(&self, file: &str) -> bool {
        lock(&self.0.found).get(&Some(file.to_owned())).is_some_and(|f| f.gone)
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
    while let Some((whose, job)) = s.next() {
        // What nobody wants any more has to wait, and so has everything while
        // something is recorded.
        let wanted = || !s.quit.load(Relaxed) && s.wants(&whose, job);
        let go_on = || {
            while wanted() && recorder.runs() {
                std::thread::sleep(Duration::from_millis(100));
            }
            wanted()
        };
        let done = match (job, &whose) {
            (Job::Wave, file) => Wave::of_take(movie, file.as_deref().unwrap_or_default(), go_on).map(|w| s.note(&whose, |f| f.wave = w.map(Arc::new))),
            (Job::Talk, None) => Talk::of_recording(movie, go_on).map(|t| s.note(&whose, |f| f.talk = t.map(Arc::new))),
            (Job::Talk, Some(file)) => Talk::of_take(movie, file, go_on).map(|t| s.note(&whose, |f| f.talk = t.map(Arc::new))),
        };
        if let Err(e) = done {
            eprintln!("a voice cannot be read: {e:#}");
            s.note(&whose, |f| f.gone = true);
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::{Cuts, Music, Row, Take};

    #[test]
    fn a3_a8_only_what_is_needed_is_made() {
        const S: i64 = 1_000_000_000;
        let h = Hearing(Arc::new(State { there: true, ..State::default() }));
        let cuts = Cuts::new(&[], 20 * S);
        let mut edit = Edit::default();
        let next = |e: &Edit| {
            h.tell(e);
            h.0.missing(&lock(&h.0.wish).clone())
        };
        assert_eq!(next(&edit), None, "without music, nobody has to know who speaks");
        edit.music = Some(Music { quieter: false, ..Music::default() });
        assert_eq!(next(&edit), None);
        edit.music = Some(Music::default());
        assert_eq!(next(&edit), Some((None, Job::Talk)));
        // Nobody hears a muted microphone.
        edit.rows.microphone = Row { hidden: true, locked: false };
        assert_eq!(next(&edit), None);
        edit.rows.microphone.hidden = false;

        // One wants to see a new voice at once.
        edit.add_take(Take::new("7.wav".into(), &(2 * S..4 * S), &cuts), &cuts);
        let mine = || Some("7.wav".to_owned());
        assert_eq!(next(&edit), Some((mine(), Job::Wave)));
        // One that is missing does not hold up the others.
        h.0.note(&mine(), |f| f.gone = true);
        edit.add_take(Take::new("8.wav".into(), &(8 * S..9 * S), &cuts), &cuts);
        assert_eq!(next(&edit), Some((Some("8.wav".into()), Job::Wave)));
        assert!(h.is_gone("7.wav") && !h.is_gone("8.wav"));
        edit.takes.remove(0);
        edit.sound.recorded = false;
        h.tell(&edit);
        assert!(h.0.wants(&Some("8.wav".into()), Job::Talk) && !h.0.wants(&mine(), Job::Wave) && !h.0.wants(&None, Job::Talk));
        // The end wakes up a thread that waits.
        h.0.note(&Some("8.wav".into()), |f| f.gone = true);
        let s = h.0.clone();
        let waits = std::thread::spawn(move || s.next());
        drop(h);
        assert_eq!(waits.join().unwrap(), None);
    }
}

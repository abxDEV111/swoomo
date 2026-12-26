//! Plays the recording's sound, and tells which moment is heard. The preview
//! follows that clock, so sound and picture stay together. While it plays, one
//! can change how it sounds, and it goes on without a break.

use crate::engine::lock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use swoomo_audio::{Audio, Playing, RATE, now_ns};
use swoomo_export::{Mixer, Movie, Sounds, Switch};
use swoomo_project::Cuts;

/// Speakers that sleep need a moment. After this, the picture goes on alone.
const WAIT: i64 = 2_000_000_000;

#[derive(Default)]
struct Clock {
    /// Counts the starts, so that a late answer cannot move a newer one.
    number: u64,
    playing: bool,
    /// The moment at which it began, or stands.
    at: i64,
    /// When `at` was heard. None until the speakers are awake.
    since: Option<i64>,
}

impl Clock {
    fn now(&self) -> i64 {
        match self.since {
            Some(s) if self.playing => self.at + (now_ns() - s).max(0),
            _ => self.at,
        }
    }
}

/// A8. Tells somebody else which moment of the video is heard when.
#[derive(Clone)]
pub struct Watch(Arc<Mutex<Clock>>);

impl Watch {
    /// The moment of the video at this moment. None while it does not play.
    pub fn at(&self, t: i64) -> Option<i64> {
        let c = lock(&self.0);
        c.since.filter(|_| c.playing).map(|s| c.at + t - s)
    }
}

enum Order {
    Play(u64, i64, Arc<Cuts>, Sounds),
    /// Other sounds, from where it is now.
    Change(Sounds),
    Stop,
}

pub struct Transport {
    clock: Arc<Mutex<Clock>>,
    send: Sender<Order>,
    /// What is heard since the last start.
    sounds: Mutex<Option<Sounds>>,
}

impl Transport {
    pub fn new(movie: Arc<Movie>) -> Self {
        let clock: Arc<Mutex<Clock>> = Arc::default();
        let (send, inbox) = channel();
        let c = clock.clone();
        let _ = std::thread::Builder::new().name("sound".into()).spawn(move || run(&movie, &c, &inbox));
        Self { clock, send, sounds: Mutex::default() }
    }

    /// The moment to show, in nanoseconds of the video.
    pub fn now(&self) -> i64 {
        lock(&self.clock).now()
    }

    pub fn watch(&self) -> Watch {
        Watch(self.clock.clone())
    }

    /// A8. When this moment of the video is heard. None while it does not play.
    pub fn when(&self, t: i64) -> Option<i64> {
        let c = lock(&self.clock);
        c.since.filter(|_| c.playing).map(|s| s + t - c.at)
    }

    pub fn playing(&self) -> bool {
        lock(&self.clock).playing
    }

    /// `cuts` and `sounds` say what is heard. Times are those of the video.
    pub fn play(&self, from: i64, cuts: &Arc<Cuts>, sounds: Sounds) {
        *lock(&self.sounds) = Some(sounds.clone());
        let mut c = lock(&self.clock);
        *c = Clock { number: c.number + 1, playing: true, at: from, since: None };
        let _ = self.send.send(Order::Play(c.number, from, cuts.clone(), sounds));
    }

    /// A1. The same video sounds like this from now on. The cuts must still be
    /// the same.
    pub fn hear(&self, sounds: Sounds) {
        let mut now = lock(&self.sounds);
        if now.as_ref().is_none_or(|n| !n.follow(&sounds)) {
            let _ = self.send.send(Order::Change(sounds.clone()));
            *now = Some(sounds);
        }
    }

    pub fn pause(&self) {
        let at = self.now();
        self.stop(at);
    }

    /// Stands still at this moment.
    pub fn stop(&self, at: i64) {
        let mut c = lock(&self.clock);
        if c.playing {
            let _ = self.send.send(Order::Stop);
        }
        *c = Clock { number: c.number + 1, playing: false, at, since: None };
    }
}

/// C9. Plays something short beside everything else, instead of the one before.
pub fn once(samples: Vec<i16>) {
    static NEWEST: AtomicU32 = AtomicU32::new(0);
    let mine = NEWEST.fetch_add(1, Relaxed) + 1;
    std::thread::spawn(move || {
        let play = || -> anyhow::Result<()> {
            let audio = Audio::connect()?;
            let (long, mut at) = (samples.len() as i64 / 2, 0);
            let playing = audio.play(move |out| {
                let n = out.len().min(samples.len() - at);
                out[..n].copy_from_slice(&samples[at..at + n]);
                at += n;
                n
            })?;
            // Until the last sample has been heard. Speakers that sleep need time.
            let mut end = now_ns() + WAIT;
            while now_ns() < end && NEWEST.load(Relaxed) == mine {
                if let Some(r) = playing.clock()? {
                    end = end.min(r.t + (long - r.sample as i64).max(0) * 1_000_000_000 / i64::from(RATE) + 50_000_000);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(())
        };
        if let Err(e) = play() {
            eprintln!("a click cannot be heard: {e:#}");
        }
    });
}

/// What is being played.
struct Now {
    /// The number of its start, and when that was.
    number: u64,
    begun: i64,
    playing: Playing,
    switch: Switch,
}

fn start(movie: &Movie, audio: &mut Option<Audio>, cuts: &Cuts, sounds: &Sounds, from: i64) -> anyhow::Result<Option<(Playing, Switch)>> {
    let Some(mut mixer) = Mixer::open(movie, cuts, sounds, from)? else { return Ok(None) };
    let switch = mixer.switch();
    let a = match audio.take() {
        Some(a) => a,
        None => Audio::connect()?,
    };
    // Kept only if it works: the sound server may have been restarted.
    let p = a.play(move |out| mixer.read(out).unwrap_or(0))?;
    *audio = Some(a);
    Ok(Some((p, switch)))
}

fn run(movie: &Movie, clock: &Mutex<Clock>, inbox: &Receiver<Order>) {
    let mut audio = None;
    let mut cuts = Arc::new(Cuts::new(&[], 0));
    let mut now: Option<Now> = None;
    let mut begin = |number: u64, from: i64, cuts: &Cuts, sounds: &Sounds| {
        let begun = now_ns();
        let sound = start(movie, &mut audio, cuts, sounds, from).or_else(|_| start(movie, &mut audio, cuts, sounds, from));
        let now = sound.ok().flatten().map(|(playing, switch)| Now { number, begun, playing, switch });
        if now.is_none() {
            follow(clock, number, now_ns());
        }
        now
    };
    loop {
        let order = match &now {
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(n) => {
                let waiting = lock(clock).since.is_none() && lock(clock).number == n.number;
                inbox.recv_timeout(Duration::from_millis(if waiting { 10 } else { 300 }))
            }
        };
        match order {
            Ok(Order::Play(number, from, c, sounds)) => {
                drop(now.take());
                cuts = c;
                now = begin(number, from, &cuts, &sounds);
            }
            Ok(Order::Change(sounds)) => match &now {
                // If that fails, one hears what one heard before.
                Some(n) => drop(n.switch.to(movie, &sounds)),
                // Until now there was nothing to hear, so nothing plays yet.
                None => {
                    let (number, from) = {
                        let mut c = lock(clock);
                        if !c.playing {
                            continue;
                        }
                        (c.at, c.since) = (c.now(), None);
                        (c.number, c.at)
                    };
                    now = begin(number, from, &cuts, &sounds);
                }
            },
            Ok(Order::Stop) => now = None,
            Err(RecvTimeoutError::Timeout) => {
                let Some(n) = &now else { continue };
                match n.playing.clock() {
                    Ok(Some(r)) => follow(clock, n.number, r.t - (r.sample as i128 * 1_000_000_000 / i128::from(RATE)) as i64),
                    _ if now_ns() - n.begun > WAIT => {
                        let mut c = lock(clock);
                        if c.number == n.number && c.since.is_none() {
                            c.since = Some(now_ns());
                        }
                    }
                    _ => {}
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Moves the clock to a new reading: gently, unless it is far off.
fn follow(clock: &Mutex<Clock>, number: u64, since: i64) {
    let mut c = lock(clock);
    if c.number == number {
        c.since = Some(match c.since {
            Some(old) if (since - old).abs() < 40_000_000 => old + (since - old) / 4,
            _ => since,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_follows_the_sound() {
        let t = now_ns();
        let c = Mutex::new(Clock { number: 3, playing: true, at: 5_000_000_000, since: None });
        // Stands still until the first sound is heard.
        assert_eq!(lock(&c).now(), 5_000_000_000);
        follow(&c, 2, t);
        assert_eq!(lock(&c).since, None, "an answer about an earlier start");
        follow(&c, 3, t);
        follow(&c, 3, t + 8_000_000);
        assert_eq!(lock(&c).since, Some(t + 2_000_000));
        follow(&c, 3, t - 900_000_000);
        assert_eq!(lock(&c).since, Some(t - 900_000_000));
        assert!(lock(&c).now() >= 5_900_000_000);
        let watch = Watch(Arc::new(c));
        assert_eq!(watch.at(t - 900_000_000), Some(5_000_000_000));
        let c = &watch.0;
        lock(c).playing = false;
        assert_eq!(lock(c).now(), 5_000_000_000);
        assert_eq!(watch.at(t), None);
    }
}

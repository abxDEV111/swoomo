//! Plays the recording's sound, and tells which moment is heard. The preview
//! follows that clock, so sound and picture stay together.

use crate::engine::lock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use swoomo_audio::{Audio, Playing, RATE, now_ns};
use swoomo_export::{Mixer, Movie};
use swoomo_project::{Cuts, Rows};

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

enum Order {
    Play(u64, i64, Arc<Cuts>, Rows),
    Stop,
}

pub struct Transport {
    clock: Arc<Mutex<Clock>>,
    send: Sender<Order>,
}

impl Transport {
    pub fn new(movie: Arc<Movie>) -> Self {
        let clock: Arc<Mutex<Clock>> = Arc::default();
        let (send, inbox) = channel();
        let c = clock.clone();
        let _ = std::thread::Builder::new().name("sound".into()).spawn(move || run(&movie, &c, &inbox));
        Self { clock, send }
    }

    /// The moment to show, in nanoseconds of the video.
    pub fn now(&self) -> i64 {
        lock(&self.clock).now()
    }

    pub fn playing(&self) -> bool {
        lock(&self.clock).playing
    }

    /// `cuts` and `rows` say what is heard. Times are those of the video.
    pub fn play(&self, from: i64, cuts: &Arc<Cuts>, rows: Rows) {
        let mut c = lock(&self.clock);
        *c = Clock { number: c.number + 1, playing: true, at: from, since: None };
        let _ = self.send.send(Order::Play(c.number, from, cuts.clone(), rows));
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

fn start(movie: &Movie, audio: &mut Option<Audio>, cuts: &Cuts, rows: &Rows, from: i64) -> anyhow::Result<Option<Playing>> {
    let Some(mut mixer) = Mixer::open(movie, cuts, rows, from)? else { return Ok(None) };
    let a = match audio.take() {
        Some(a) => a,
        None => Audio::connect()?,
    };
    // Kept only if it works: the sound server may have been restarted.
    let p = a.play(move |out| mixer.read(out).unwrap_or(0))?;
    *audio = Some(a);
    Ok(Some(p))
}

fn run(movie: &Movie, clock: &Mutex<Clock>, inbox: &Receiver<Order>) {
    let mut audio = None;
    let mut now: Option<(u64, i64, Playing)> = None;
    loop {
        let order = match &now {
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some((n, ..)) => {
                let waiting = lock(clock).since.is_none() && lock(clock).number == *n;
                inbox.recv_timeout(Duration::from_millis(if waiting { 10 } else { 300 }))
            }
        };
        match order {
            Ok(Order::Play(n, from, cuts, rows)) => {
                drop(now.take());
                let begun = now_ns();
                let sound = start(movie, &mut audio, &cuts, &rows, from).or_else(|_| start(movie, &mut audio, &cuts, &rows, from));
                now = sound.ok().flatten().map(|p| (n, begun, p));
                if now.is_none() {
                    follow(clock, n, now_ns());
                }
            }
            Ok(Order::Stop) => now = None,
            Err(RecvTimeoutError::Timeout) => {
                let Some((n, begun, p)) = &now else { continue };
                match p.clock() {
                    Ok(Some(r)) => follow(clock, *n, r.t - (r.sample as i128 * 1_000_000_000 / i128::from(RATE)) as i64),
                    _ if now_ns() - begun > WAIT => {
                        let mut c = lock(clock);
                        if c.number == *n && c.since.is_none() {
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
        lock(&c).playing = false;
        assert_eq!(lock(&c).now(), 5_000_000_000);
    }
}

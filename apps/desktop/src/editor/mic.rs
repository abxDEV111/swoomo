//! A8. The microphone while somebody speaks in the editor. A thread listens as long
//! as the page for it is open. What is spoken goes to the disk at once, so nothing
//! is lost in memory, and what is left after a crash is deleted the next time.
//!
//! The microphone has a clock of its own, and so has the video. About ten times a
//! second, the thread notes which sample is heard at which moment of the video.
//! `save_take` lays the voice under the video with these readings.

use super::play::Watch;
use crate::bar::step;
use crate::engine::{Shared, lock};
use crate::words::why;
use anyhow::Context;
use eframe::egui;
use std::fs;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use swoomo_audio::{Audio, ClockReading, Fake, Input, Live, RATE, WavWriter, fake_voice};
use swoomo_export::save_take;

/// Samples for each value of the wave: 10 ms.
const EACH: u64 = 480;
/// The same in nanoseconds.
pub const STEP: i64 = 10_000_000;
/// Many microphones pop as loud as possible when they wake up.
const WAKING: Duration = Duration::from_millis(600);
/// A microphone is never silent for this long.
const DEAF: Duration = Duration::from_secs(3);
/// So long the last words may take to arrive.
const LATE: Duration = Duration::from_secs(1);

/// What the page shows.
#[derive(Default)]
pub struct Seen {
    /// From 0.0 to 1.0. It falls slowly, so short sounds can be seen.
    pub level: f32,
    /// When the last sound arrived.
    heard: Option<Instant>,
    /// Why there is none.
    pub error: Option<String>,
    /// How loud each 10 ms are that were recorded, from 0 to 255, and at which moment
    /// of the video they begin.
    pub wave: Vec<u8>,
    pub first: Option<i64>,
    /// The name of the new file.
    done: Option<Result<String, String>>,
}

enum Order {
    Sound(Vec<i16>),
    /// From now on, everything goes into a file in this folder.
    Begin(PathBuf, Watch),
    /// It is over at `at`, which is `video` there. Only this part is wanted.
    End { at: i64, video: i64, part: Range<i64> },
    /// Nobody wants it.
    Throw,
}

pub struct Mic {
    send: Sender<Order>,
    seen: Shared<Seen>,
    since: Instant,
}

impl Mic {
    /// `id` is what the sound server calls it. None is the one of the desktop.
    pub fn start(id: Option<String>, ctx: egui::Context) -> Self {
        let (send, inbox) = channel();
        let seen = Shared::<Seen>::default();
        let (from, s) = (send.clone(), Arc::downgrade(&seen));
        let _ = std::thread::Builder::new().name("microphone".into()).spawn(move || {
            if let Err(e) = run(id, from, &inbox, &s, &ctx)
                && let Some(s) = s.upgrade()
            {
                eprintln!("the microphone does not work: {e:#}");
                lock(&s).error = Some(why(&e));
                ctx.request_repaint();
            }
        });
        Self { send, seen, since: Instant::now() }
    }

    pub fn seen<T>(&self, look: impl FnOnce(&Seen) -> T) -> T {
        look(&lock(&self.seen))
    }

    /// It can be heard now.
    pub fn is_awake(&self) -> bool {
        lock(&self.seen).heard.is_some_and(|t| t.elapsed() < Duration::from_millis(500))
    }

    /// Nothing has come for a long time. Perhaps it was unplugged, or the sound server
    /// has started again.
    pub fn is_deaf(&self) -> bool {
        lock(&self.seen).heard.unwrap_or(self.since).elapsed() > DEAF
    }

    pub fn begin(&self, folder: PathBuf, watch: Watch) {
        {
            let mut s = lock(&self.seen);
            (s.wave, s.first, s.done) = (vec![], None, None);
        }
        let _ = self.send.send(Order::Begin(folder, watch));
    }

    pub fn end(&self, at: i64, video: i64, part: Range<i64>) {
        let _ = self.send.send(Order::End { at, video, part });
    }

    pub fn throw(&self) {
        let _ = self.send.send(Order::Throw);
    }

    /// The name of the new file, once, as soon as it is there.
    pub fn done(&self) -> Option<Result<String, String>> {
        lock(&self.seen).done.take()
    }
}

/// What is being recorded. Its file goes with it.
struct Raw {
    folder: PathBuf,
    path: PathBuf,
    /// None once it is closed.
    file: Option<WavWriter>,
    watch: Watch,
    /// The number of its first sample.
    first: u64,
    /// The loudest sample since the last value of the wave, and how many there were.
    loud: (u16, u64),
    /// Moments of the video, and which sample is heard there.
    readings: Vec<(i64, u64)>,
    end: Option<(i64, i64, Range<i64>, Instant)>,
}

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Raw {
    fn new(folder: PathBuf, watch: Watch, first: u64) -> anyhow::Result<Self> {
        fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
        let mut n = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_millis());
        let path = loop {
            // `clear_takes` knows these names.
            let path = folder.join(format!("{n}.part"));
            if !path.exists() {
                break path;
            }
            n += 1;
        };
        Ok(Self { file: Some(WavWriter::create(&path, 1, RATE)?), folder, path, watch, first, loud: (0, 0), readings: vec![], end: None })
    }

    fn write(&mut self, block: &[i16], wave: &mut Vec<u8>) -> anyhow::Result<()> {
        for v in block {
            self.loud = (self.loud.0.max(v.unsigned_abs()), self.loud.1 + 1);
            if self.loud.1 == EACH {
                wave.push((self.loud.0 >> 7).min(255) as u8);
                self.loud = (0, 0);
            }
        }
        self.file.as_mut().map_or(Ok(()), |f| f.write(block))
    }

    /// Notes which moment of the video this is. Returns that of the first sample.
    fn read(&mut self, c: ClockReading) -> Option<i64> {
        let video = self.watch.at(c.t)?;
        self.readings.push((video, c.sample));
        Some(video - (c.sample as i64 - self.first as i64) * 1_000_000_000 / i64::from(RATE))
    }

    /// Whether the last wanted sample is there.
    fn is_whole(&self, received: u64, clock: Option<ClockReading>) -> bool {
        self.end.as_ref().is_some_and(|(at, _, _, late)| {
            let there = clock.is_some_and(|c| received as i64 >= c.sample as i64 + (at - c.t).max(0) / 1000 * i64::from(RATE) / 1_000_000);
            there || Instant::now() > *late
        })
    }

    fn save(mut self, clock: Option<ClockReading>) -> anyhow::Result<String> {
        let (at, video, part, _) = self.end.take().context("nothing was recorded")?;
        // It was so short that nobody has looked at the clock.
        if let Some(c) = clock.filter(|_| self.readings.is_empty()) {
            self.readings.push((video - (at - c.t), c.sample));
        }
        self.file.take().context("nothing was recorded")?.finish()?;
        let readings: Vec<(f64, f64)> = self.readings.iter().map(|(v, s)| ((v - part.start) as f64 / 1e9, *s as f64 - self.first as f64)).collect();
        save_take(&self.path, &readings, part.end - part.start, &self.folder)
    }
}

fn run(id: Option<String>, send: Sender<Order>, inbox: &Receiver<Order>, seen: &Weak<Mutex<Seen>>, ctx: &egui::Context) -> anyhow::Result<()> {
    let write = move |b: &[i16]| drop(send.send(Order::Sound(b.to_vec())));
    let live = match fake_voice() {
        Some(v) => Live::Fake(Fake::start(0, Some(v.as_ref()), write)?),
        None => Live::Real(Audio::connect()?.record(&Input::Microphone(id), write)?),
    };
    let (mut received, mut clock, mut asked) = (0u64, None, None::<Instant>);
    let mut woke = None;
    let mut raw: Option<Raw> = None;
    loop {
        let order = match inbox.recv_timeout(Duration::from_millis(20)) {
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            order => order.ok(),
        };
        // The page is closed.
        let Some(seen) = seen.upgrade() else { return Ok(()) };
        let mut failed = None;
        match order {
            Some(Order::Sound(b)) => {
                let waking = woke.get_or_insert_with(Instant::now).elapsed() < WAKING;
                let peak = if waking { 0 } else { b.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0) };
                let mut s = lock(&seen);
                let now = (f32::from(peak) / 32768.0).max(s.level * 0.92);
                if step(now) != step(s.level) || s.heard.is_none() {
                    ctx.request_repaint_after(Duration::from_millis(30));
                }
                (s.level, s.heard) = (now, Some(Instant::now()));
                failed = raw.as_mut().and_then(|r| r.write(&b, &mut s.wave).err());
                received += b.len() as u64;
            }
            Some(Order::Begin(folder, watch)) => match Raw::new(folder, watch, received) {
                Ok(r) => raw = Some(r),
                Err(e) => failed = Some(e),
            },
            Some(Order::End { at, video, part }) => {
                if let Some(r) = &mut raw {
                    r.end = Some((at, video, part, Instant::now() + LATE));
                }
            }
            Some(Order::Throw) => raw = None,
            None => {}
        }
        if asked.is_none_or(|t| t.elapsed() >= Duration::from_millis(100)) {
            asked = Some(Instant::now());
            // Without an answer, the next one will do.
            if let Ok(Some(c)) = live.clock() {
                clock = Some(c);
                if let Some(first) = raw.as_mut().and_then(|r| r.read(c)) {
                    lock(&seen).first = Some(first);
                }
            }
        }
        let done = match failed {
            Some(e) => {
                raw = None;
                Some(Err(e))
            }
            None => raw.take_if(|r| r.is_whole(received, clock)).map(|r| r.save(clock)),
        };
        if let Some(done) = done {
            lock(&seen).done = Some(done.map_err(|e| {
                eprintln!("the voice is lost: {e:#}");
                why(&e)
            }));
            ctx.request_repaint();
        }
    }
}

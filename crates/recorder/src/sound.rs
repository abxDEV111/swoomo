use crate::disk::{LateFile, Later};
use crate::{Msg, Status, Warning, lock};
use anyhow::ensure;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use swoomo_audio::{Audio, ClockReading, Input, RATE, Stream, WavReader, WavWriter};
use swoomo_capture::now_ns;
use swoomo_project::Track;

#[derive(Debug, Clone)]
pub enum Sound {
    Input(Input),
    /// A tone for tests, whose clock runs fast by this many parts per million. With
    /// SWOOMO_FAKE_VOICE=FILE, the microphone says what is in this file, again and
    /// again.
    Fake { fast_ppm: i64 },
}

/// Kept in memory, because desktop sound arrives before it is heard: the start
/// of a section may already have passed by.
const RECENT: usize = RATE as usize;

/// One sound track, running from arming to the end. Each section gets a file
/// with exactly the sound heard during it.
pub struct Recorded {
    pub track: Track,
    pub channels: u8,
    live: Live,
    shared: Arc<Mutex<Shared>>,
}

enum Live {
    Real(Stream),
    Fake(Fake),
}

#[derive(Default)]
struct Shared {
    /// Samples received since arming, per channel.
    received: u64,
    recent: VecDeque<i16>,
    clock: Option<ClockReading>,
    /// Usually one. Two while the last sound of a section is still arriving.
    files: Vec<Part>,
}

struct Part {
    file: LateFile<WavWriter>,
    from: u64,
    to: Option<u64>,
    written: u64,
}

impl Part {
    /// Writes the wanted part of a block that starts at sample `at`.
    fn take(&mut self, block: &[i16], at: u64, channels: usize) {
        let end = at + (block.len() / channels) as u64;
        let from = (self.from + self.written).clamp(at, end);
        let to = self.to.unwrap_or(end).clamp(from, end);
        self.written += to - from;
        let wanted = block[(from - at) as usize * channels..(to - at) as usize * channels].to_vec();
        self.file.run(wanted.len() * 2, move |f| f.write(&wanted));
    }

    fn done(&self) -> bool {
        self.to.is_some_and(|to| self.from + self.written >= to)
    }
}

impl Shared {
    fn take(&mut self, block: &[i16], channels: u8) {
        let channels = usize::from(channels);
        self.files.iter_mut().for_each(|p| p.take(block, self.received, channels));
        self.finish(false);
        self.recent.extend(block);
        let extra = self.recent.len().saturating_sub(RECENT * channels);
        self.recent.drain(..extra);
        self.received += (block.len() / channels) as u64;
    }

    /// Closes files that have all their sound, or every file.
    fn finish(&mut self, all: bool) {
        for p in self.files.extract_if(.., |p| all || p.done()) {
            p.file.finish(WavWriter::finish);
        }
    }

    /// The sample heard at `t`. Without a clock reading, the next to arrive.
    fn sample_at(&self, t: i64) -> u64 {
        self.clock.map_or(self.received, |c| {
            let samples = ((t - c.t) as i128 * i128::from(RATE) + 500_000_000).div_euclid(1_000_000_000);
            (c.sample as i128 + samples).max(0) as u64
        })
    }
}

impl Recorded {
    pub fn start(track: Track, sound: &Sound) -> anyhow::Result<Self> {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let s = shared.clone();
        let (live, channels) = match sound {
            Sound::Input(input) => {
                let channels = if matches!(input, Input::System) { 2 } else { 1 };
                // One connection per track, so one cannot hold up the other.
                let stream = Audio::connect()?.record(input, move |b| lock(&s).take(b, channels))?;
                debug_assert_eq!(stream.channels, channels);
                (Live::Real(stream), channels)
            }
            Sound::Fake { fast_ppm } => {
                let voice = std::env::var_os("SWOOMO_FAKE_VOICE").filter(|v| track == Track::Microphone && !v.is_empty());
                let voice = voice.map(|v| read(v.as_ref())).transpose()?;
                (Live::Fake(Fake::start(*fast_ppm, voice, move |b| lock(&s).take(b, 1))?), 1)
            }
        };
        Ok(Self { track, channels, live, shared })
    }

    /// Starts a new file with the sound heard at `t`.
    pub fn open(&self, later: &Later, path: PathBuf, t: i64) {
        let channels = self.channels;
        let file = later.create(move || WavWriter::create(&path, channels, RATE), WavWriter::sync_handle);
        let mut s = lock(&self.shared);
        let kept = (s.recent.len() / usize::from(self.channels)) as u64;
        let oldest = s.received - kept;
        let mut part = Part { file, from: s.sample_at(t).max(oldest), to: None, written: 0 };
        let recent: Vec<i16> = s.recent.iter().copied().collect();
        part.take(&recent, oldest, usize::from(self.channels));
        s.files.push(part);
    }

    /// Ends the open file with the sound heard at `t`. That sound may still be
    /// on its way, so the file closes a little later.
    pub fn close(&self, t: i64) {
        let mut s = lock(&self.shared);
        let to = s.sample_at(t);
        if let Some(p) = s.files.last_mut() {
            let length = to.saturating_sub(p.from);
            p.to = Some(p.from + length);
            // Desktop sound arrives early, so there may be too much already.
            if p.written > length {
                p.written = length;
                p.file.run(0, move |f| f.truncate(length));
            }
        }
        s.finish(false);
    }

    /// Waits a moment for the last sound, then closes whatever is open.
    pub fn close_all(&self) {
        for _ in 0..50 {
            if lock(&self.shared).files.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        lock(&self.shared).finish(true);
    }

    /// Position of a sample inside the open file.
    pub fn in_file(&self, sample: u64) -> Option<i64> {
        lock(&self.shared).files.last().map(|p| sample as i64 - p.from as i64)
    }

    fn level(&self) -> f32 {
        match &self.live {
            Live::Real(s) => s.level(),
            Live::Fake(_) => 0.5,
        }
    }

    fn clock(&self) -> anyhow::Result<Option<ClockReading>> {
        match &self.live {
            Live::Real(s) => s.clock(),
            Live::Fake(f) => Ok(Some(f.clock())),
        }
    }
}

/// Reads levels and clocks until the recording stops.
pub fn watch(tracks: &[Arc<Recorded>], out: &Sender<Msg>, status: &Mutex<Status>, stop: &AtomicBool) {
    // Samples received, and rounds without any new ones.
    let mut seen: Vec<(u64, u32)> = vec![(0, 0); tracks.len()];
    let mut round = 0u32;
    while !stop.load(Relaxed) {
        for (t, (last, quiet)) in tracks.iter().zip(&mut seen) {
            // Often at first, so even a very short recording has readings.
            if (round < 30 || round.is_multiple_of(10))
                && let Ok(Some(c)) = t.clock()
            {
                lock(&t.shared).clock = Some(c);
                let _ = out.send(Msg::Clock(t.track, c));
            }
            let level = t.level();
            {
                let mut s = lock(status);
                *(if t.track == Track::Microphone { &mut s.microphone } else { &mut s.system }) = Some(level);
            }
            let received = lock(&t.shared).received;
            *quiet = if received == *last { *quiet + 1 } else { 0 };
            *last = received;
            // Sleeping speakers need up to two seconds to start.
            if *quiet == 40 {
                let _ = out.send(Msg::Warn(Warning::SoundStopped(t.track)));
            }
        }
        round += 1;
        std::thread::sleep(Duration::from_millis(100));
    }
}

struct Fake {
    start: i64,
    rate: f64,
    stop: Arc<AtomicBool>,
}

/// All of a file with one channel.
fn read(path: &Path) -> anyhow::Result<Vec<i16>> {
    let mut file = WavReader::open(path)?;
    ensure!(file.channels == 1 && file.samples > 0, "a made-up voice needs one channel");
    let mut all = vec![0; file.samples as usize];
    let n = file.read(&mut all)?;
    all.truncate(n);
    Ok(all)
}

impl Fake {
    fn start(fast_ppm: i64, voice: Option<Vec<i16>>, mut write: impl FnMut(&[i16]) + Send + 'static) -> anyhow::Result<Self> {
        let (start, rate) = (now_ns(), f64::from(RATE) * (1.0 + fast_ppm as f64 / 1e6));
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        std::thread::Builder::new().name("fake sound".into()).spawn(move || {
            let mut sent = 0u64;
            while !s.load(Relaxed) {
                let due = ((now_ns() - start) as f64 / 1e9 * rate) as u64;
                let block: Vec<i16> = match &voice {
                    Some(v) => (sent..due).map(|n| v[n as usize % v.len()]).collect(),
                    // Every sample tells its own number, so tests see gaps.
                    None => (sent..due).map(|n| (n % 30_000) as i16).collect(),
                };
                sent = due;
                write(&block);
                std::thread::sleep(Duration::from_millis(10));
            }
        })?;
        Ok(Self { start, rate, stop })
    }

    fn clock(&self) -> ClockReading {
        let t = now_ns();
        ClockReading { t, sample: ((t - self.start) as f64 / 1e9 * self.rate) as u64 }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_audio::WavReader;

    /// Sample n has the value n.
    fn block(from: u64, len: u64) -> Vec<i16> {
        (from..from + len).map(|v| v as i16).collect()
    }

    #[test]
    fn files_hold_exactly_the_sound_of_their_section() {
        let dir = tempfile::tempdir().unwrap();
        // Sample 1000 was heard at second 10, 200 samples before it arrives
        // for a microphone (late), or after it for desktop sound (early).
        let sec = |samples: i64| 10_000_000_000 + samples * 1_000_000_000 / i64::from(RATE);
        let shared = Arc::new(Mutex::new(Shared::default()));
        let live = Live::Fake(Fake::start(0, None, |_| {}).unwrap());
        let r = Recorded { track: Track::System, channels: 1, live, shared: shared.clone() };
        lock(&shared).clock = Some(ClockReading { t: sec(0), sample: 1000 });
        let feed = |from, len| lock(&shared).take(&block(from, len), 1);
        let mut disk = crate::disk::Disk::new(swoomo_project::Project::create(dir.path(), "Test").unwrap()).unwrap();
        let read = |name: &str| {
            let mut r = WavReader::open(&dir.path().join(name)).unwrap();
            let mut v = vec![0; r.samples as usize];
            r.read(&mut v).unwrap();
            v
        };
        feed(0, 700);
        feed(700, 700);
        // The start is already in memory, the end still on its way.
        r.open(&disk.later, dir.path().join("a"), sec(-400));
        assert_eq!(r.in_file(1000), Some(400));
        r.close(sec(900));
        // The next section starts where the first ends.
        r.open(&disk.later, dir.path().join("b"), sec(900));
        for i in 0..4 {
            feed(1400 + i * 300, 300);
        }
        r.close(sec(1500));
        r.close_all();
        disk.finish().unwrap();
        assert!(read("a") == block(600, 1300), "a: {} samples", read("a").len());
        assert!(read("b") == block(1900, 600), "b: {} samples", read("b").len());
    }
}

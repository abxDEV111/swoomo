//! A microphone, or a made-up one for tests. Both can be used in the same way.
//!
//! With SWOOMO_FAKE_VOICE=FILE, the made-up one says what is in this file, again and
//! again. Without a file, nobody speaks.

use crate::{ClockReading, RATE, Stream, WavReader, now_ns};
use anyhow::ensure;
use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Duration;

pub enum Live {
    Real(Stream),
    Fake(Fake),
}

impl Live {
    /// Loudest sample since the last call, from 0.0 to 1.0.
    pub fn level(&self) -> f32 {
        match self {
            Self::Real(s) => s.level(),
            Self::Fake(f) => f.shared.peak.swap(0, Relaxed) as f32 / 32768.0,
        }
    }

    /// See `Stream::clock`.
    pub fn clock(&self) -> anyhow::Result<Option<ClockReading>> {
        match self {
            Self::Real(s) => s.clock(),
            Self::Fake(f) => Ok(Some(f.clock())),
        }
    }
}

/// What SWOOMO_FAKE_VOICE says. None if a real microphone is meant.
pub fn fake_voice() -> Option<OsString> {
    std::env::var_os("SWOOMO_FAKE_VOICE")
}

/// Sound that nobody makes. Dropping it stops it.
pub struct Fake {
    start: i64,
    rate: f64,
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    peak: AtomicU32,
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
    /// Its clock runs fast by this many parts per million. Without a `voice`, or if
    /// that is empty, every sample tells its own number, so tests see gaps.
    pub fn start(fast_ppm: i64, voice: Option<&Path>, mut write: impl FnMut(&[i16]) + Send + 'static) -> anyhow::Result<Self> {
        let voice = voice.filter(|v| !v.as_os_str().is_empty()).map(read).transpose()?;
        let (start, rate) = (now_ns(), f64::from(RATE) * (1.0 + fast_ppm as f64 / 1e6));
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        std::thread::Builder::new().name("fake sound".into()).spawn(move || {
            let mut sent = 0u64;
            while !s.stop.load(Relaxed) {
                let due = ((now_ns() - start) as f64 / 1e9 * rate) as u64;
                let block: Vec<i16> = match &voice {
                    Some(v) => (sent..due).map(|n| v[n as usize % v.len()]).collect(),
                    None => (sent..due).map(|n| (n % 30_000) as i16).collect(),
                };
                sent = due;
                s.peak.fetch_max(block.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0).into(), Relaxed);
                write(&block);
                std::thread::sleep(Duration::from_millis(10));
            }
        })?;
        Ok(Self { start, rate, shared })
    }

    pub fn clock(&self) -> ClockReading {
        let t = now_ns();
        ClockReading { t, sample: ((t - self.start) as f64 / 1e9 * self.rate) as u64 }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
    }
}

//! Records the microphone (R6) and desktop sound (R7).
//!
//! Speaks the PulseAudio protocol directly, so no sound library is needed.
//! PipeWire systems offer the same protocol through `pipewire-pulse`.
//!
//! Samples are 16-bit, interleaved, 48 kHz. Each stream also reports clock
//! readings: which sample was heard at which `CLOCK_MONOTONIC` time. Sound
//! cards drift from that clock, and export uses the readings to correct it.

mod wav;

pub use wav::{WavReader, WavWriter, repair_wav};

use anyhow::{Context, anyhow};
use pulseaudio::{Client, RecordStream, protocol};
use std::ffi::{CStr, CString};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub const RATE: u32 = 48_000;

/// A slower answer could be off by half of this, which is too much for sync.
const MAX_ROUND_TRIP_NS: i64 = 10_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// What the sound server calls it.
    pub id: String,
    /// What the user reads.
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// `None` follows the desktop's default microphone.
    Microphone(Option<String>),
    /// Everything the default output plays.
    System,
}

/// Sample `sample` was heard at `t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockReading {
    pub t: i64,
    pub sample: u64,
}

pub struct Audio {
    client: Client,
}

impl Audio {
    /// Fails when no PulseAudio-compatible server runs.
    pub fn connect() -> anyhow::Result<Self> {
        let path = pulseaudio::socket_path_from_env().context("no sound server found")?;
        // Without a cookie, send zeros as PulseAudio's own library does. The
        // server refuses any other length, even if it needs no cookie.
        let cookie = pulseaudio::cookie_path_from_env().and_then(|p| std::fs::read(p).ok()).filter(|c| c.len() == 256);
        let client = UnixStream::connect(path)
            .map_err(anyhow::Error::from)
            .and_then(|s| Ok(Client::new_unix(c"Swoomo", s, Some(cookie.unwrap_or_else(|| vec![0; 256])))?))
            .map_err(|e| anyhow!("no sound server found: {e}"))?;
        Ok(Self { client })
    }

    /// Microphones only: outputs show up as sources too, and are left out.
    pub fn microphones(&self) -> anyhow::Result<Vec<Device>> {
        let default = pollster::block_on(self.client.server_info())?.default_source_name;
        let sources = pollster::block_on(self.client.list_sources())?;
        Ok(sources
            .into_iter()
            .filter(|s| s.monitor_of_sink_index.is_none())
            .map(|s| Device {
                is_default: Some(&s.name) == default.as_ref(),
                name: text(s.description.as_deref().unwrap_or(&s.name)),
                id: text(&s.name),
            })
            .collect())
    }

    /// Starts recording. `write` gets each block of samples on the sound
    /// thread, so it must return quickly.
    ///
    /// Speakers that were asleep take up to two seconds to deliver the first
    /// block, so start this before the countdown ends.
    pub fn record(&self, input: &Input, mut write: impl FnMut(&[i16]) + Send + 'static) -> anyhow::Result<Stream> {
        let (name, channels) = match input {
            Input::Microphone(Some(id)) => (CString::new(id.as_str())?, 1),
            Input::Microphone(None) => (protocol::DEFAULT_SOURCE.to_owned(), 1),
            Input::System => {
                let sink = pollster::block_on(self.client.server_info())?
                    .default_sink_name
                    .context("there is no sound output to record")?;
                let sink = pollster::block_on(self.client.sink_info_by_name(sink))?;
                (sink.monitor_source_name.context("the sound output cannot be recorded")?, 2)
            }
        };
        let map = if channels == 1 { protocol::ChannelMap::mono() } else { protocol::ChannelMap::stereo() };
        let frame = channels as u32 * 2;
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        let mut block: Vec<i16> = vec![];
        let sink = move |bytes: &[u8]| {
            block.clear();
            block.extend(bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)));
            let peak = block.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
            s.peak.fetch_max(peak.into(), Ordering::Relaxed);
            s.samples.fetch_add((block.len() / channels as usize) as u64, Ordering::Relaxed);
            write(&block);
        };
        let params = protocol::RecordStreamParams {
            sample_spec: protocol::SampleSpec { format: protocol::SampleFormat::S16Le, channels, sample_rate: RATE },
            channel_map: map,
            source_name: Some(name),
            buffer_attr: protocol::stream::BufferAttr {
                // 20 ms blocks: small enough for level meters, cheap to handle.
                fragment_size: RATE / 50 * frame,
                ..Default::default()
            },
            flags: protocol::stream::StreamFlags { adjust_latency: true, ..Default::default() },
            ..Default::default()
        };
        let stream = pollster::block_on(self.client.create_record_stream(params, sink)).context("cannot record this sound source")?;
        Ok(Stream { stream, shared, frame, channels })
    }
}

#[derive(Default)]
struct Shared {
    peak: AtomicU32,
    samples: AtomicU64,
}

/// A running recording. Dropping it stops the sound.
pub struct Stream {
    stream: RecordStream,
    shared: Arc<Shared>,
    frame: u32,
    pub channels: u8,
}

impl Stream {
    /// Loudest sample since the last call, from 0.0 to 1.0.
    pub fn level(&self) -> f32 {
        self.shared.peak.swap(0, Ordering::Relaxed) as f32 / 32768.0
    }

    /// Samples received so far, per channel.
    pub fn samples(&self) -> u64 {
        self.shared.samples.load(Ordering::Relaxed)
    }

    /// Asks the server which sample is being heard now. Takes one round trip.
    /// `None` when the answer came too late to be exact: ask again later.
    pub fn clock(&self) -> anyhow::Result<Option<ClockReading>> {
        let before = now_ns();
        let info = pollster::block_on(self.stream.timing_info())?;
        let trip = now_ns() - before;
        if trip > MAX_ROUND_TRIP_NS || info.write_offset <= 0 {
            return Ok(None);
        }
        // The newest sample left the microphone `source_usec` ago. Desktop
        // sound is tapped before the speakers play it, `sink_usec` ahead.
        let delay_us = info.sink_usec as i64 - info.source_usec as i64;
        let t = before + trip / 2 + delay_us * 1000;
        Ok(Some(ClockReading { t, sample: info.write_offset as u64 / u64::from(self.frame) }))
    }
}

fn now_ns() -> i64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}

fn text(s: &CStr) -> String {
    s.to_string_lossy().into_owned()
}

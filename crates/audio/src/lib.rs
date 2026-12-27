//! Records the microphone (R6) and desktop sound (R7), and plays the editor's
//! preview.
//!
//! Speaks the PulseAudio protocol directly, so no sound library is needed.
//! PipeWire systems offer the same protocol through `pipewire-pulse`.
//!
//! Samples are 16-bit, interleaved, 48 kHz. Each stream also reports clock
//! readings: which sample was heard at which `CLOCK_MONOTONIC` time. Sound
//! cards drift from that clock, and export uses the readings to correct it.

mod live;
mod wav;

pub use live::{Fake, Live, fake_voice};
pub use wav::{WavReader, WavWriter, repair_wav};

use anyhow::{Context, anyhow};
use pulseaudio::{AsPlaybackSource, Client, PlaybackStream, RecordStream, protocol};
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

/// R7. Why a recording of the computer's sound would be silent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Silent {
    /// The speakers are muted or at 0%, and what is recorded with them.
    Muted,
    /// There are no speakers. Programs may not play anything then.
    NoSpeakers,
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

    /// U10. Which server it is, such as "pulseaudio 15.99". Not whose, and not where.
    pub fn server(&self) -> anyhow::Result<String> {
        let s = pollster::block_on(self.client.server_info())?;
        let all = [s.server_name, s.server_version].map(|t| t.map(|t| text(&t)).unwrap_or_default());
        Ok(all.join(" ").trim().to_owned())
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

    /// The server's name for a sound source, and how many channels to record.
    fn source(&self, input: &Input) -> anyhow::Result<(CString, u8)> {
        Ok(match input {
            Input::Microphone(Some(id)) => (CString::new(id.as_str())?, 1),
            Input::Microphone(None) => (protocol::DEFAULT_SOURCE.to_owned(), 1),
            Input::System => (self.output()?.0.monitor_source_name.context("the sound output cannot be recorded")?, 2),
        })
    }

    /// The default output, and whether PipeWire runs it.
    fn output(&self) -> anyhow::Result<(protocol::SinkInfo, bool)> {
        let server = pollster::block_on(self.client.server_info())?;
        let sink = server.default_sink_name.context("there is no sound output to record")?;
        let is_pipewire = server.server_name.is_some_and(|n| text(&n).contains("PipeWire"));
        Ok((pollster::block_on(self.client.sink_info_by_name(sink))?, is_pipewire))
    }

    /// Whether the computer's sound would be recorded as silence. PulseAudio
    /// mutes what is recorded together with the speakers. With PipeWire that
    /// only happens where an output says so, and real ones do not.
    pub fn silent(&self) -> anyhow::Result<Option<Silent>> {
        let (sink, is_pipewire) = self.output()?;
        let follows = !is_pipewire || sink.props.get_bytes(c"monitor.channel-volumes").is_some_and(|v| v.starts_with(b"true"));
        let is_off = sink.muted || sink.cvolume.channels().iter().all(|v| *v == protocol::Volume::MUTED);
        // Both servers call their stand-in like this.
        let nobody_hears = sink.name.to_bytes() == b"auto_null";
        Ok(if nobody_hears { Some(Silent::NoSpeakers) } else { (follows && is_off).then_some(Silent::Muted) })
    }

    /// Follows how loud a sound is, for a level meter. About 12 times a second,
    /// `heard` gets the loudest sample since the last time, from 0.0 to 1.0.
    /// The server finds it, so hardly anything is sent.
    pub fn listen(&self, input: &Input, mut heard: impl FnMut(f32) + Send + 'static) -> anyhow::Result<Listening> {
        // Two of the server's 25 peaks a second make one of ours.
        let mut first = None;
        let sink = move |bytes: &[u8]| {
            for b in bytes.as_chunks::<2>().0 {
                let peak = i16::from_le_bytes(*b).unsigned_abs();
                match first.take() {
                    Some(f) => heard(f32::from(peak.max(f)) / 32768.0),
                    None => first = Some(peak),
                }
            }
        };
        let params = protocol::RecordStreamParams {
            sample_spec: protocol::SampleSpec { format: protocol::SampleFormat::S16Le, channels: 1, sample_rate: 25 },
            channel_map: protocol::ChannelMap::mono(),
            source_name: Some(self.source(input)?.0),
            buffer_attr: protocol::stream::BufferAttr { fragment_size: 4, ..Default::default() },
            flags: protocol::stream::StreamFlags {
                peak_detect: true,
                adjust_latency: true,
                // Silent speakers may fall asleep.
                no_inhibit_auto_suspend: *input == Input::System,
                ..Default::default()
            },
            ..Default::default()
        };
        let stream = pollster::block_on(self.client.create_record_stream(params, sink)).context("cannot listen to this sound source")?;
        Ok(Listening(stream))
    }

    /// Starts recording. `write` gets each block of samples on the sound
    /// thread, so it must return quickly.
    ///
    /// Speakers that were asleep take up to two seconds to deliver the first
    /// block, so start this before the countdown ends.
    pub fn record(&self, input: &Input, mut write: impl FnMut(&[i16]) + Send + 'static) -> anyhow::Result<Stream> {
        let (name, channels) = self.source(input)?;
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

    /// Plays stereo sound. `fill` writes the next samples on the sound thread
    /// and returns how many. The sound ends when it returns 0.
    pub fn play(&self, mut fill: impl FnMut(&mut [i16]) -> usize + Send + 'static) -> anyhow::Result<Playing> {
        let mut block: Vec<i16> = vec![];
        let source = move |bytes: &mut [u8]| {
            // Whole stereo samples only, and not too many at once: other
            // answers from the server wait meanwhile.
            block.resize((bytes.len() / 4 * 2).min(RATE as usize / 25 * 2), 0);
            let n = fill(&mut block);
            for (b, v) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(&block[..n]) {
                *b = v.to_le_bytes();
            }
            n * 2
        };
        let bytes = |ms: u32| RATE / 1000 * ms * 4;
        let params = protocol::PlaybackStreamParams {
            sample_spec: protocol::SampleSpec { format: protocol::SampleFormat::S16Le, channels: 2, sample_rate: RATE },
            channel_map: protocol::ChannelMap::stereo(),
            sink_name: Some(protocol::DEFAULT_SINK.to_owned()),
            buffer_attr: protocol::stream::BufferAttr { target_length: bytes(120), pre_buffering: bytes(60), minimum_request_length: bytes(20), ..Default::default() },
            flags: protocol::stream::StreamFlags { adjust_latency: true, ..Default::default() },
            ..Default::default()
        };
        let stream = pollster::block_on(self.client.create_playback_stream(params, source.as_playback_source())).context("cannot play sound")?;
        Ok(Playing(stream))
    }
}

/// A level meter's ear. Dropping it stops listening.
pub struct Listening(#[expect(dead_code, reason = "only its end matters")] RecordStream);

/// Sound on its way to the speakers. Dropping it stops the sound at once.
pub struct Playing(PlaybackStream);

impl Playing {
    /// Which sample leaves the speakers now. None while they wake up, or when
    /// the answer came too late to be exact.
    pub fn clock(&self) -> anyhow::Result<Option<ClockReading>> {
        let before = now_ns();
        let info = pollster::block_on(self.0.timing_info())?;
        let trip = now_ns() - before;
        let heard = info.read_offset / 4 - info.sink_usec as i64 * i64::from(RATE) / 1_000_000;
        let known = info.playing && trip <= MAX_ROUND_TRIP_NS && heard > 0;
        Ok(known.then(|| ClockReading { t: before + trip / 2, sample: heard as u64 }))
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

/// `CLOCK_MONOTONIC`, as in every recording.
pub fn now_ns() -> i64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}

fn text(s: &CStr) -> String {
    s.to_string_lossy().into_owned()
}

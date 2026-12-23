//! Checks that sound and picture stay together in a finished video.
//!
//!   sync-check play [seconds]    a window that flashes on every beep
//!   sync-check compare FILE.mp4  how far beeps and flashes are apart
//!
//! `play` makes sound: a short beep every 2 seconds. It asks the sound server
//! when each beep is really heard, and flashes at that moment. With
//! `SYNC_FULL=1`, the window fills the screen.

mod compare;

use anyhow::{Context, anyhow};
use pulseaudio::{AsPlaybackSource, Client, PlaybackStream, protocol};
use spike_common::now_ns;
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

const RATE: i64 = 48_000;
const EVERY: i64 = 2 * RATE;
const BEEP: i64 = RATE / 10;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["play"] => play(60),
        ["play", s] => play(s.parse()?),
        ["compare", file] => compare::compare(file.as_ref()),
        _ => Err(anyhow!("usage: sync-check play [seconds] | compare FILE.mp4")),
    }
}

struct Beeper {
    stream: PlaybackStream,
    /// When sample 0 was heard, by each of the last readings.
    zero: VecDeque<i64>,
}

impl Beeper {
    fn start() -> anyhow::Result<Self> {
        let client = Client::from_env(c"Swoomo sync check").map_err(|e| anyhow!("no sound server: {e}"))?;
        let mut n = 0i64;
        let source = move |buf: &mut [u8]| {
            for s in buf.as_chunks_mut::<2>().0 {
                let at = n % EVERY;
                let v = if at < BEEP { (at as f64 * 1000.0 * std::f64::consts::TAU / RATE as f64).cos() * 6000.0 } else { 0.0 };
                *s = (v as i16).to_le_bytes();
                n += 1;
            }
            buf.len() / 2 * 2
        };
        let params = protocol::PlaybackStreamParams {
            sample_spec: protocol::SampleSpec { format: protocol::SampleFormat::S16Le, channels: 1, sample_rate: RATE as u32 },
            channel_map: protocol::ChannelMap::mono(),
            cvolume: Some(protocol::ChannelVolume::norm(1)),
            sink_name: Some(protocol::DEFAULT_SINK.to_owned()),
            buffer_attr: protocol::stream::BufferAttr { target_length: (RATE / 5 * 2) as u32, ..Default::default() },
            flags: protocol::stream::StreamFlags { adjust_latency: true, ..Default::default() },
            ..Default::default()
        };
        let stream = pollster::block_on(client.create_playback_stream(params, source.as_playback_source())).context("cannot play sound")?;
        Ok(Self { stream, zero: VecDeque::new() })
    }

    fn measure(&mut self) -> anyhow::Result<()> {
        let before = now_ns();
        let i = pollster::block_on(self.stream.timing_info())?;
        let after = now_ns();
        if after - before > 5_000_000 || i.read_offset <= 0 {
            return Ok(());
        }
        let heard = i.read_offset / 2 * 1_000_000_000 / RATE - i.sink_usec as i64 * 1000;
        self.zero.push_back((before + after) / 2 - heard);
        if self.zero.len() > 25 {
            self.zero.pop_front();
        }
        Ok(())
    }

    /// When the first beep after `t` is heard.
    fn next(&self, t: i64) -> Option<i64> {
        let mut z: Vec<i64> = self.zero.iter().copied().collect();
        z.sort_unstable();
        let zero = *z.get(z.len() / 2).filter(|_| z.len() >= 10)?;
        let every = EVERY * 1_000_000_000 / RATE;
        Some(zero + ((t - zero).div_euclid(every) + 1) * every)
    }
}

type Surface = softbuffer::Surface<Rc<Window>, Rc<Window>>;

struct App {
    window: Option<(Rc<Window>, Surface)>,
    beeper: Beeper,
    end: i64,
    flash_until: i64,
    due: Option<i64>,
    measured: i64,
    late: Vec<i64>,
}

impl App {
    fn draw(&mut self) -> anyhow::Result<()> {
        let Some((window, surface)) = &mut self.window else { return Ok(()) };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return Ok(()) };
        let err = |e: softbuffer::SoftBufferError| anyhow!("{e}");
        surface.resize(w, h).map_err(err)?;
        let mut buf = surface.buffer_mut().map_err(err)?;
        buf.fill(if now_ns() < self.flash_until { 0x00ff_ffff } else { 0 });
        buf.present().map_err(err)
    }

    fn step(&mut self) -> anyhow::Result<i64> {
        let now = now_ns();
        if self.due.is_some_and(|d| now >= d) {
            let due = self.due.take().unwrap_or(now);
            self.flash_until = now + BEEP * 1_000_000_000 / RATE;
            self.draw()?;
            self.late.push(now_ns() - due);
        } else if self.flash_until != 0 && now >= self.flash_until {
            self.flash_until = 0;
            self.draw()?;
        }
        // Not just before a beep: asking takes a moment.
        if now - self.measured > 200_000_000 && self.due.is_none_or(|d| d - now > 20_000_000) {
            self.beeper.measure()?;
            self.measured = now;
            self.due = self.beeper.next(now_ns() + 1_000_000);
            if let (Some(due), Some(file)) = (self.due, std::env::var_os("SYNC_FLASH")) {
                // In one step, because the camera reads it all the time.
                let part = std::path::PathBuf::from(&file).with_extension("part");
                std::fs::write(&part, format!("{due} {}", due + BEEP * 1_000_000_000 / RATE))?;
                std::fs::rename(&part, &file)?;
            }
        }
        let mut wake = self.measured + 200_000_000;
        wake = wake.min(self.due.unwrap_or(i64::MAX));
        if self.flash_until != 0 {
            wake = wake.min(self.flash_until);
        }
        Ok(wake.max(now + 200_000))
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let full = std::env::var_os("SYNC_FULL").map(|_| winit::window::Fullscreen::Borderless(None));
        let attributes = Window::default_attributes().with_title("Swoomo sync check").with_inner_size(LogicalSize::new(960, 540)).with_fullscreen(full);
        let made = || -> anyhow::Result<_> {
            let w = Rc::new(el.create_window(attributes)?);
            let c = softbuffer::Context::new(w.clone()).map_err(|e| anyhow!("{e}"))?;
            let s = softbuffer::Surface::new(&c, w.clone()).map_err(|e| anyhow!("{e}"))?;
            Ok((w, s))
        };
        match made() {
            Ok(v) => self.window = Some(v),
            Err(e) => {
                eprintln!("{e:#}");
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => {
                let _ = self.draw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if now_ns() > self.end {
            return el.exit();
        }
        match self.step() {
            Ok(wake) => {
                let wait = Duration::from_nanos((wake - now_ns()).max(0) as u64);
                el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + wait));
            }
            Err(e) => {
                eprintln!("{e:#}");
                el.exit();
            }
        }
    }
}

fn play(seconds: i64) -> anyhow::Result<()> {
    let mut app = App {
        window: None,
        beeper: Beeper::start()?,
        end: now_ns() + seconds * 1_000_000_000,
        flash_until: 0,
        due: None,
        measured: 0,
        late: vec![],
    };
    EventLoop::new()?.run_app(&mut app)?;
    let mut l = app.late;
    l.sort_unstable();
    if let (Some(m), Some(max)) = (l.get(l.len() / 2), l.last()) {
        println!("{} flashes, drawn {:.1} ms after the beep (median), at most {:.1} ms", l.len(), *m as f64 / 1e6, *max as f64 / 1e6);
    }
    Ok(())
}

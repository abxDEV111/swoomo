use crate::disk::{Disk, Job};
use crate::sound::Recorded;
use crate::video::{JpegPool, Spare, Video};
use crate::{Ended, Msg, State, Status, Warning, lock};
use std::collections::HashMap;
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use swoomo_audio::ClockReading;
use swoomo_cursors::{Shape, Themes};
use swoomo_capture::{Captured, CursorImage, Frame, now_ns};
use swoomo_project::{Event, EventWriter, Project, Recording, Section, Track};

/// Everything is on the disk at least this often.
const SYNC_NS: i64 = 1_500_000_000;
/// H.264 cannot keep up when pictures wait this long and encoding is slow too:
/// two slow pictures in a row, or one very slow one.
const LATE_NS: i64 = 50_000_000;
const SLOW_NS: i64 = 15_000_000;
const VERY_SLOW_NS: i64 = 40_000_000;
/// First stay on JPEG before trying H.264 again. Short, because a start can look
/// like overload while the processor speeds up. Four times longer after each failure.
const JPEG_STAY_NS: i64 = 2_000_000_000;
const JPEG_STAY_MAX_NS: i64 = 160_000_000_000;

#[derive(Clone, Copy, PartialEq)]
enum Pointer {
    Unknown,
    Hidden,
    At { x: f32, y: f32, serial: u64 },
}

pub struct Writer {
    project: Project,
    recording: Recording,
    events: EventWriter,
    tracks: Vec<Arc<Recorded>>,
    status: Arc<Mutex<Status>>,
    disk: Disk,
    min_free: u64,

    /// Set between `begin` and the next pause, also before the first picture.
    running_since: Option<i64>,
    video: Option<Video>,
    jpeg: Option<JpegPool>,
    use_jpeg: bool,
    /// Time taken by the last two pictures.
    took: [i64; 2],
    /// Made ahead of time, because starting an encoder takes a moment.
    spare: Option<Spare>,
    jpeg_until: i64,
    jpeg_stay: i64,
    /// Repeated when a section starts, because unchanged pictures are not sent.
    last: Option<Frame>,
    pointer: Pointer,
    /// Cursor image numbers, by backend serial and by content.
    serials: HashMap<u64, u32>,
    images: HashMap<u64, u32>,
    /// Pointer pictures, whose shapes are looked up at the end.
    pictures: Vec<(u32, CursorImage)>,
    clocks: HashMap<bool, ClockReading>,
    unsaved: bool,
    /// Complete files that still have to reach the disk.
    closed: Vec<File>,
    synced: i64,
    /// Length of all finished sections.
    done_ns: i64,
}

fn find_shapes(pictures: &[(u32, CursorImage)]) -> HashMap<u32, Shape> {
    let themes = Themes::load(&pictures.iter().map(|(_, p)| (p.width, p.height)).collect());
    pictures.iter().filter_map(|(id, p)| Some((*id, themes.shape(p.width, p.height, &p.rgba)?))).collect()
}

impl Writer {
    pub fn new(
        project: Project,
        recording: Recording,
        tracks: Vec<Arc<Recorded>>,
        status: Arc<Mutex<Status>>,
        min_free: u64,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            events: project.event_writer()?,
            disk: Disk::new(project.clone())?,
            project,
            recording,
            tracks,
            status,
            min_free,
            running_since: None,
            video: None,
            jpeg: None,
            use_jpeg: false,
            took: [0; 2],
            spare: None,
            jpeg_until: 0,
            jpeg_stay: JPEG_STAY_NS,
            last: None,
            pointer: Pointer::Unknown,
            serials: HashMap::new(),
            images: HashMap::new(),
            pictures: vec![],
            clocks: HashMap::new(),
            unsaved: false,
            closed: vec![],
            synced: now_ns(),
            done_ns: 0,
        })
    }

    pub fn run(mut self, inbox: &Receiver<Msg>) {
        let (why, at) = loop {
            let msg = match inbox.recv_timeout(Duration::from_millis(50)) {
                Ok(Msg::End(why, at)) => break (why, at),
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break (Ended::Stopped, now_ns()),
            };
            let done = msg.map_or(Ok(()), |m| self.handle(m)).and_then(|()| self.housekeeping());
            match done {
                Ok(true) => {}
                Ok(false) => break (Ended::DiskFull, now_ns()),
                Err(e) => break (Ended::Failed(format!("{e:#}")), now_ns()),
            }
        };
        let saved = self.finish(at);
        let mut s = lock(&self.status);
        s.state = State::Finished;
        s.recorded_ns = self.done_ns;
        // The first problem explains more than one it caused.
        s.ended = Some(match (why, saved) {
            (Ended::Stopped | Ended::SourceGone, Err(e)) => Ended::Failed(format!("{e:#}")),
            (why, _) => why,
        });
    }

    fn handle(&mut self, m: Msg) -> anyhow::Result<()> {
        match m {
            Msg::Begin(t) if self.running_since.is_none() => {
                self.running_since = Some(t);
                lock(&self.status).state = State::Recording;
                if let Some(f) = self.last.clone() {
                    self.start_section(&f.at(t), t)?;
                }
            }
            Msg::Pause(t) if self.running_since.is_some() => {
                self.running_since = None;
                self.end_section(t)?;
                lock(&self.status).state = State::Paused;
            }
            Msg::Captured(c) => self.captured(c)?,
            Msg::Clock(track, reading) => {
                self.clocks.insert(track == Track::Microphone, reading);
                self.write_clock(track, reading)?;
            }
            Msg::Warn(w) => lock(&self.status).warnings.push(w),
            Msg::Begin(_) | Msg::Pause(_) | Msg::End(..) => {}
        }
        Ok(())
    }

    fn captured(&mut self, c: Captured) -> anyhow::Result<()> {
        let section_start = self.video.as_ref().map(|v| v.start);
        let in_section = |t: i64| section_start.is_some_and(|s| t >= s);
        match c {
            Captured::Frame(f) => {
                if self.running_since.is_some() {
                    self.frame(f.clone())?;
                } else if self.spare.as_ref().is_none_or(|s| !s.fits(&f)) {
                    self.spare = Some(Spare::new(&f)?);
                }
                self.last = Some(f);
            }
            Captured::Dropped { .. } => {
                if self.running_since.is_some() {
                    lock(&self.status).dropped += 1;
                    self.overloaded();
                }
            }
            Captured::Cursor { t, x, y, serial } => {
                self.pointer = Pointer::At { x, y, serial };
                if in_section(t) {
                    self.write_pointer(t)?;
                }
            }
            Captured::CursorHidden { t } => {
                self.pointer = Pointer::Hidden;
                if in_section(t) {
                    self.write_pointer(t)?;
                }
            }
            Captured::CursorImage(i) => self.cursor_image(&i)?,
            Captured::Click { t, button } => {
                if in_section(t) {
                    self.events.write(&Event::Click { t, button })?;
                }
            }
        }
        Ok(())
    }

    fn frame(&mut self, f: Frame) -> anyhow::Result<()> {
        let now = now_ns();
        let begun = self.running_since.unwrap_or(f.t);
        if let Some((size, jpeg, start)) = self.video.as_ref().map(|v| ((v.width, v.height), v.is_jpeg(), v.start)) {
            let slow = self.took.iter().all(|t| *t > SLOW_NS) || self.took[1] > VERY_SLOW_NS;
            if !jpeg && now - f.t > LATE_NS && slow {
                self.overloaded();
            } else if jpeg && now >= self.jpeg_until {
                self.use_jpeg = false;
            }
            if size != (f.width, f.height) || jpeg != self.use_jpeg {
                let t = f.t.max(start + 1);
                self.end_section(t)?;
                return self.start_section(&f, t);
            }
        }
        match &mut self.video {
            Some(v) => {
                v.add(f)?;
                self.took = [self.took[1], now_ns() - now];
                lock(&self.status).pictures += 1;
                Ok(())
            }
            None => self.start_section(&f, f.t.max(begun)),
        }
    }

    fn overloaded(&mut self) {
        if !self.use_jpeg {
            self.use_jpeg = true;
            self.jpeg_until = now_ns() + self.jpeg_stay;
            self.jpeg_stay = (self.jpeg_stay * 4).min(JPEG_STAY_MAX_NS);
        }
    }

    fn start_section(&mut self, first: &Frame, t: i64) -> anyhow::Result<()> {
        let n = self.recording.sections.len() + 1;
        let screen = format!("screen-{n:04}.mkv");
        let pool = match (self.use_jpeg, self.jpeg.take()) {
            (false, _) => None,
            (true, Some(p)) => Some(p),
            (true, None) => Some(JpegPool::new()?),
        };
        let mut section = Section {
            start_ns: t,
            end_ns: None,
            width: first.width,
            height: first.height,
            screen: screen.clone(),
            microphone: None,
            system: None,
        };
        // Sound first: the encoder takes a moment to start.
        for track in &self.tracks {
            let (name, slot) = match track.track {
                Track::Microphone => (format!("mic-{n:04}.wav"), &mut section.microphone),
                Track::System => (format!("system-{n:04}.wav"), &mut section.system),
            };
            track.open(&self.project.media(&name)?, t)?;
            *slot = Some(name);
        }
        self.took = [0; 2];
        let mut video = Video::new(self.project.media(&screen)?, t, first, pool, self.spare.take())?;
        video.add(first.clone())?;
        self.video = Some(video);
        self.recording.sections.push(section);
        lock(&self.status).pictures += 1;
        self.write_pointer(t)?;
        for track in [Track::Microphone, Track::System] {
            if let Some(c) = self.clocks.get(&(track == Track::Microphone)).copied() {
                self.write_clock(track, c)?;
            }
        }
        self.unsaved = true;
        self.synced = 0; // write the new section's name to the disk now
        Ok(())
    }

    fn end_section(&mut self, t: i64) -> anyhow::Result<()> {
        let Some(video) = self.video.take() else { return Ok(()) };
        let t = t.max(video.start + 1);
        if let Some(s) = self.recording.sections.last_mut() {
            s.end_ns = Some(t);
        }
        self.done_ns += t - video.start;
        self.unsaved = true;
        for track in &self.tracks {
            track.close(t);
        }
        // Never wait for the disk here: after heavy content that took 1.7 s,
        // and the next section lost all pictures meanwhile.
        let (file, pool) = video.finish(t)?;
        self.closed.extend(file);
        if pool.is_some() {
            self.jpeg = pool;
        }
        Ok(())
    }

    fn write_pointer(&mut self, t: i64) -> anyhow::Result<()> {
        match self.pointer {
            Pointer::At { x, y, serial } => {
                let image = self.serials.get(&serial).copied().unwrap_or(0);
                self.events.write(&Event::Cursor { t, x, y, image })
            }
            Pointer::Hidden => self.events.write(&Event::CursorHidden { t }),
            Pointer::Unknown => Ok(()),
        }
    }

    fn write_clock(&mut self, track: Track, c: ClockReading) -> anyhow::Result<()> {
        let sample = self.tracks.iter().find(|t| t.track == track).and_then(|t| t.in_file(c.sample));
        if let (Some(sample), Some(_)) = (sample, &self.video) {
            let section = self.recording.sections.len() as u32 - 1;
            self.events.write(&Event::Clock { t: c.t, track, section, sample })?;
        }
        Ok(())
    }

    /// Saves each different cursor once, however often apps set it again.
    fn cursor_image(&mut self, i: &CursorImage) -> anyhow::Result<()> {
        let mut h = DefaultHasher::new();
        (i.width, i.height, i.hot_x, i.hot_y, &i.rgba).hash(&mut h);
        let next = self.images.len() as u32 + 1;
        let id = *self.images.entry(h.finish()).or_insert(next);
        self.serials.insert(i.serial, id);
        if id == next {
            self.pictures.push((id, i.clone()));
            let mut png = vec![];
            let mut e = png::Encoder::new(&mut png, i.width, i.height);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header()?.write_image_data(&i.rgba)?;
            std::fs::write(self.project.cursor_image(id), png)?;
            let (hot_x, hot_y) = (i.hot_x, i.hot_y);
            self.events.write(&Event::CursorImage { image: id, width: i.width, height: i.height, hot_x, hot_y })?;
        }
        Ok(())
    }

    /// Returns false when the disk is full.
    fn housekeeping(&mut self) -> anyhow::Result<bool> {
        let now = now_ns();
        if let Some(v) = &mut self.video {
            v.collect(false)?;
            lock(&self.status).recorded_ns = self.done_ns + now - v.start;
        }
        if now - self.synced < SYNC_NS || self.disk.busy() {
            return Ok(true);
        }
        self.events.flush()?;
        let mut files = vec![self.events.sync_handle()?];
        files.extend(self.video.as_ref().and_then(Video::sync_handle));
        files.extend(self.tracks.iter().filter_map(|t| t.sync_handle()));
        files.append(&mut self.closed);
        files.extend(self.tracks.iter().flat_map(|t| t.take_closed()));
        let save = std::mem::take(&mut self.unsaved).then(|| self.recording.clone());
        self.disk.submit(Job { files, save });
        self.synced = now;
        for t in &self.tracks {
            if let Some(e) = t.take_error() {
                anyhow::bail!("cannot save sound: {e}");
            }
        }
        let free = self.disk.free();
        let mut s = lock(&self.status);
        let warned = s.warnings.iter().any(|w| matches!(w, Warning::LowDisk { .. }));
        if free < self.min_free.saturating_mul(4) && !warned {
            s.warnings.push(Warning::LowDisk { free });
        }
        Ok(free >= self.min_free)
    }

    fn finish(&mut self, at: i64) -> anyhow::Result<()> {
        let ended = self.end_section(at);
        for t in &self.tracks {
            t.close_all();
        }
        self.closed.extend(self.tracks.iter().flat_map(|t| t.take_closed()));
        // An older save must not land after the last one.
        self.disk.finish();
        let synced = self.closed.drain(..).try_for_each(|f| f.sync_all());
        let events = self.events.sync();
        self.recording.state = swoomo_project::State::Finished;
        // Save even if a track failed: the others are still good.
        self.project.save(&self.recording)?;
        // Now, because the cursor theme may be another one later. Without
        // this, opening the project tries again.
        let _ = self.project.save_shapes(&find_shapes(&self.pictures));
        ended.and(events).and(synced.map_err(Into::into))
    }
}

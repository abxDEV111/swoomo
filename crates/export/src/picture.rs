use crate::Movie;
use crate::foreign::Outside;
use anyhow::{Context, ensure};
use std::time::{Duration, Instant};
use swoomo_media::{Decoder, Frame, FrameAt, Image, JpegDecoder, MkvReader};
use swoomo_project::{Project, Section};
use swoomo_render::FilmOf;

/// Shows one section's picture for any moment.
pub struct SectionVideo {
    file: Source,
    frames: Vec<FrameAt>,
    /// The frame in `picture`.
    shown: Option<usize>,
    picture: Frame,
    /// The true size. H.264 pads odd sizes by one pixel.
    size: (u32, u32),
    /// How long reading one picture takes, as measured lately.
    each: Duration,
}

/// Where the pictures come from.
enum Source {
    Own(Box<(MkvReader, Decoder)>),
    /// R17. A video of another program.
    Outside(Box<Outside>),
}

/// Pictures up to half a frame ahead count as now. Capture times wobble by a
/// few milliseconds, and without this some would show twice and others never.
const AHEAD_NS: i64 = 8_000_000;

impl SectionVideo {
    /// `threads` is how many a video of another program may use.
    pub fn open(movie: &Movie, section: usize, threads: usize) -> anyhow::Result<Self> {
        let s = &movie.spans[section].section;
        let frames = movie.frames(section)?;
        let file = match movie.outside()? {
            Some(video) => Source::Outside(Box::new(Outside::new(video, threads))),
            None => {
                let reader = MkvReader::open(&movie.project.media(&s.screen)?)?;
                let decoder = Decoder::new(reader.codec, &reader.private)?;
                Source::Own(Box::new((reader, decoder)))
            }
        };
        Ok(Self { file, frames, shown: None, picture: Frame::default(), size: (s.width, s.height), each: Duration::ZERO })
    }

    /// The number of the picture shown `t` after the section's start.
    pub fn at(&self, t: i64, stop: i64) -> usize {
        at(&self.frames, t, stop)
    }

    /// When a picture was recorded, after the section's start.
    pub fn time(&self, i: usize) -> Option<i64> {
        self.frames.get(i).map(|f| f.t)
    }

    /// The number of the picture that is read now.
    pub fn shown(&self) -> Option<usize> {
        self.shown
    }

    /// R17. How many pictures a second a video of another program has. None for our
    /// own recordings.
    pub fn film_rate(&self) -> Option<f32> {
        let time = self.frames.last()?.t - self.frames.first()?.t;
        matches!(self.file, Source::Outside(_)).then(|| (self.frames.len() - 1) as f32 * 1e9 / time.max(1) as f32)
    }

    pub fn each(&self) -> Duration {
        self.each
    }

    /// The first picture to read on the way to this one. Each picture builds on
    /// the one before, back to a key frame.
    fn start(&self, want: usize) -> usize {
        let key = key(&self.frames, want);
        self.shown.map(|s| s + 1).filter(|n| *n <= want && key <= *n).unwrap_or(key)
    }

    /// How many pictures have to be read for this one.
    pub fn steps(&self, want: usize) -> usize {
        match &self.file {
            _ if self.shown == Some(want) => 0,
            Source::Own(_) => want + 1 - self.start(want),
            Source::Outside(o) => o.steps(&self.frames, want),
        }
    }

    /// Goes to a picture, but reads only one more after this moment. Returns
    /// whether it arrived.
    pub fn approach(&mut self, want: usize, until: Option<Instant>) -> anyhow::Result<bool> {
        if self.shown == Some(want) {
            return Ok(true);
        }
        let start = self.start(want);
        let there = match &mut self.file {
            Source::Own(file) => {
                let (reader, decoder) = &mut **file;
                if self.shown.map(|s| s + 1) != Some(start) {
                    self.shown = None;
                    reader.jump(&self.frames[start])?;
                }
                for i in start..=want {
                    let begun = Instant::now();
                    // Only true again when this frame came out whole.
                    self.shown = None;
                    let p = reader.next_packet()?.context("the recording is shorter than expected")?;
                    decoder.decode_frame(&p.data, &mut self.picture)?;
                    self.shown = Some(i);
                    self.each = lately(self.each, begun.elapsed());
                    if until.is_some_and(|u| Instant::now() >= u) {
                        break;
                    }
                }
                self.shown == Some(want)
            }
            Source::Outside(o) => {
                // Something has to show, however long the first one takes.
                let until = until.filter(|_| self.shown.is_some());
                let (there, each) = o.approach(&self.frames, want, until, &mut self.picture)?;
                self.each = each.map_or(self.each, |e| lately(self.each, e));
                self.shown = o.shown(&self.frames).or(self.shown);
                there
            }
        };
        let ((w, h), (width, height)) = (self.size, self.picture.size());
        ensure!(w > 0 && h > 0 && w <= width && h <= height, "a picture has the wrong size");
        Ok(there)
    }

    pub fn picture(&self) -> &Frame {
        &self.picture
    }
}

/// The last whole picture up to this one.
pub(crate) fn key(frames: &[FrameAt], want: usize) -> usize {
    frames[..=want].iter().rposition(|f| f.key).unwrap_or(0)
}

/// Follows slowly, so that one late picture does not count much.
fn lately(before: Duration, took: Duration) -> Duration {
    if before.is_zero() { took } else { before * 7 / 8 + took / 8 }
}

/// The number of the picture shown `t` after the start. E1. One that was
/// recorded at `stop` or later was cut out.
pub fn at(frames: &[FrameAt], t: i64, stop: i64) -> usize {
    frames.partition_point(|f| f.t <= t + AHEAD_NS && f.t < stop).max(1) - 1
}

/// Half a picture of a camera with 30 pictures a second.
const NEAR_NS: i64 = 17_000_000;

/// R5. Shows one section's camera picture for any moment. Trouble with it
/// never stops the rest: the picture before stays.
pub struct SectionFilm<'a> {
    open: Option<(MkvReader, JpegDecoder)>,
    frames: &'a [FrameAt],
    /// The frame that is read next, if that is known.
    next: Option<usize>,
    /// The frame in `picture`, and how many rows it is good for.
    shown: Option<(usize, u32)>,
    data: Vec<u8>,
    picture: Image,
}

impl<'a> SectionFilm<'a> {
    pub fn open(project: &Project, s: &Section, frames: &'a [FrameAt]) -> Self {
        let open = || Some((MkvReader::open(&project.media(s.camera.as_ref()?).ok()?).ok()?, JpegDecoder::new().ok()?));
        Self { open: open(), frames, next: None, shown: None, data: vec![], picture: Image::default() }
    }

    /// The picture `t` after the section's start, with at least this many rows
    /// if the camera has them, and whether it is another one than before. Those
    /// from `stop` on were cut out.
    pub fn show(&mut self, t: i64, stop: i64, rows: u32) -> FilmOf<'_> {
        let (reader, decoder) = self.open.as_mut()?;
        // The nearest picture. The last one before would show everything half a
        // picture late, which is 17 ms for most cameras.
        let mut want = self.frames.partition_point(|f| f.t <= t).max(1) - 1;
        let (now, next) = (self.frames.get(want)?.t, self.frames.get(want + 1));
        if next.is_some_and(|n| n.t < stop && n.t - t < (t - now).min(NEAR_NS)) {
            want += 1;
        }
        let old = self.shown;
        if old.is_none_or(|o| o.0 != want) {
            if self.next != Some(want) {
                reader.jump(self.frames.get(want)?).ok()?;
            }
            self.next = None;
            if let Ok(Some(p)) = reader.next_packet() {
                self.data = p.data;
                self.next = Some(want + 1);
            }
        }
        // A box that grows needs more of the same picture.
        let mut new = false;
        if old.is_none_or(|o| o.0 != want || o.1 < rows) {
            new = decoder.decode_camera(&self.data, rows, &mut self.picture).is_ok();
            let all = self.picture.height >= reader.height;
            self.shown = Some((want, if new && all { u32::MAX } else { rows.max(self.picture.height) }));
        }
        let whole = self.picture.width > 0 && self.picture.data.len() == self.picture.width as usize * self.picture.height as usize * 4;
        whole.then_some((&self.picture, new))
    }
}

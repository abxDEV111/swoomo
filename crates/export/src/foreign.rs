//! R17. The pictures of a video that another program made. The project keeps the
//! file as it was, and FFmpeg reads it anew for every jump. That takes a moment,
//! so this reads on wherever it can.

use crate::picture::key;
use std::time::{Duration, Instant};
use swoomo_media::{Foreign, ForeignReader, Frame, FrameAt, Yuv};

/// While it plays, it may fall this many pictures behind. If the computer is too
/// slow, only the first picture after each new start would show.
const BEHIND: usize = 30;
/// Larger steps are jumps, and not somebody who plays it.
const STEP: usize = 5;
/// So long, a new start may take to its first picture.
const PATIENCE: Duration = Duration::from_secs(2);

/// Whether reading on from picture `at` is quicker than a new start, which begins
/// with the whole picture `key`. Measured: a start takes 80 ms, and as long as
/// reading 10 pictures. Those before the right one are only decoded then, which
/// takes a third of the time.
fn reads_on(at: usize, want: usize, key: usize, pixels: usize) -> bool {
    at <= want && want - at <= 10 + 20_000_000 / pixels.max(1) + (want - key) / 3
}

pub(crate) struct Outside {
    video: Foreign,
    /// How many FFmpeg may use.
    threads: usize,
    reader: Option<ForeignReader>,
    /// The picture that the reader gave last, or the one it begins with.
    at: usize,
    begun: Instant,
    /// What was asked for last.
    wanted: usize,
    /// From this whole picture on, up to the next one, there is nothing to read.
    broken: Option<usize>,
}

impl Outside {
    pub fn new(video: Foreign, threads: usize) -> Self {
        Self { video, threads, reader: None, at: 0, begun: Instant::now(), wanted: 0, broken: None }
    }

    fn goes_on(&self, frames: &[FrameAt], want: usize) -> bool {
        let plays = want.abs_diff(self.wanted) <= STEP && (self.at..=self.at + BEHIND).contains(&want);
        self.reader.is_some() && (plays || reads_on(self.at, want, key(frames, want), (self.video.width * self.video.height) as usize))
    }

    /// How many pictures are on the way to this one. A new start counts as many,
    /// also until it brings its first picture: nobody should wait for it.
    pub fn steps(&self, frames: &[FrameAt], want: usize) -> usize {
        let brings = self.reader.as_ref().is_some_and(|r| r.shown().is_some());
        if brings && self.goes_on(frames, want) { want - self.at } else { BEHIND + want - key(frames, want) }
    }

    /// The number of the picture that arrived last. None since a new start.
    pub fn shown(&self, frames: &[FrameAt]) -> Option<usize> {
        self.reader.as_ref().and_then(ForeignReader::shown).map(|_| self.at.min(frames.len() - 1))
    }

    /// Goes on to a picture, until this moment. Returns whether it arrived, and how
    /// long one picture took if that can be told.
    pub fn approach(&mut self, frames: &[FrameAt], want: usize, until: Option<Instant>, out: &mut Frame) -> anyhow::Result<(bool, Option<Duration>)> {
        let first = key(frames, want);
        if !matches!(out, Frame::Yuv(_)) {
            *out = Frame::Yuv(Yuv::default());
        }
        let Frame::Yuv(out) = out else { return Ok((false, None)) };
        let had = !out.data.is_empty();
        if had && self.broken == Some(first) {
            return Ok((true, None));
        }
        let goes_on = self.goes_on(frames, want);
        self.wanted = want;
        if !goes_on {
            // Whoever pulls the white line wants another picture all the time. If
            // each of them ended the start before, none would ever arrive.
            let on_its_way = had && until.is_some() && self.begun.elapsed() < PATIENCE && self.reader.as_ref().is_some_and(|r| r.shown().is_none());
            if on_its_way && self.read(frames, self.at, until, out).is_ok() {
                return Ok((false, None));
            }
            self.begin(frames, want)?;
        }
        let (begun, from) = (Instant::now(), self.at);
        let mut there = self.read(frames, want, until, out);
        if there.is_err() && self.at > first {
            // The file promises more than can be read. The last picture before
            // that is the right one.
            self.begin(frames, first)?;
            there = self.read(frames, want, until, out);
        }
        match there {
            Ok(there) => {
                let read = (self.at - from.min(self.at)) as u32;
                Ok((there, (goes_on && read > 0).then(|| begun.elapsed() / read)))
            }
            // Better the picture before than none.
            Err(e) if had => {
                eprintln!("a part of the video cannot be read: {e:#}");
                self.broken = Some(first);
                Ok((true, None))
            }
            Err(e) => Err(e),
        }
    }

    fn begin(&mut self, frames: &[FrameAt], from: usize) -> anyhow::Result<()> {
        // The old one ends first, so that both do not work at once.
        self.reader = None;
        self.reader = Some(ForeignReader::start(&self.video, frames[from].t, self.threads)?);
        (self.at, self.begun) = (from, Instant::now());
        Ok(())
    }

    fn read(&mut self, frames: &[FrameAt], want: usize, until: Option<Instant>, out: &mut Yuv) -> anyhow::Result<bool> {
        let Some(reader) = &mut self.reader else { return Ok(false) };
        let there = reader.show(frames[want].t, until, out)?;
        if there {
            self.at = want;
        } else if let Some(t) = reader.shown() {
            self.at = frames.partition_point(|f| f.t <= t + 1_000_000).max(1) - 1;
        }
        Ok(there)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r17_a_new_start_only_where_it_is_quicker() {
        let (small, usual, large) = (640 * 360, 1920 * 1080, 3840 * 2160);
        // From, to, the whole picture before it, and how large.
        for (at, want, key, pixels, on) in [
            (100, 101, 0, usual, true),
            (100, 115, 90, usual, true),
            (100, 99, 90, usual, false),
            // One second on, with a whole picture just before: a small one is there
            // sooner without a new start, and a large one is not.
            (100, 130, 120, small, true),
            (100, 130, 120, large, false),
            // Six seconds on, and the only whole picture is the first one.
            (90, 270, 0, usual, false),
            (90, 270, 0, small, true),
            // From one that begins late, all would have to be decoded again.
            (260, 300, 0, usual, true),
        ] {
            assert_eq!(reads_on(at, want, key, pixels), on, "from {at} to {want}, {pixels} pixels");
        }
    }
}

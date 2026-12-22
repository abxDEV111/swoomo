use anyhow::{Context, ensure};
use swoomo_media::{Decoder, Frame, FrameAt, MkvReader};
use swoomo_project::{Project, Section};

/// Shows one section's picture for any moment.
pub struct SectionVideo {
    reader: MkvReader,
    decoder: Decoder,
    frames: Vec<FrameAt>,
    /// The frame in `picture`.
    shown: Option<usize>,
    picture: Frame,
    /// The true size. H.264 pads odd sizes by one pixel.
    size: (u32, u32),
}

/// Pictures up to half a frame ahead count as now. Capture times wobble by a
/// few milliseconds, and without this some would show twice and others never.
const AHEAD_NS: i64 = 8_000_000;

impl SectionVideo {
    pub fn open(project: &Project, s: &Section) -> anyhow::Result<Self> {
        let path = project.media(&s.screen)?;
        let frames = MkvReader::frames(&path)?;
        ensure!(frames.first().is_some_and(|f| f.key), "{} has no pictures", s.screen);
        let reader = MkvReader::open(&path)?;
        let decoder = Decoder::new(reader.codec, &reader.private)?;
        Ok(Self { reader, decoder, frames, shown: None, picture: Frame::default(), size: (s.width, s.height) })
    }

    /// Goes to the picture shown `t` after the section's start, but reads at
    /// most this many on the way. Returns whether the picture is another one
    /// than before, and whether it arrived.
    pub fn approach(&mut self, t: i64, most: usize) -> anyhow::Result<(bool, bool)> {
        let want = self.frames.partition_point(|f| f.t <= t + AHEAD_NS).max(1) - 1;
        if self.shown == Some(want) {
            return Ok((false, true));
        }
        // Each picture builds on the one before, back to a key frame.
        let key = self.frames[..=want].iter().rposition(|f| f.key).unwrap_or(0);
        let next = self.shown.map(|s| s + 1);
        let start = next.filter(|n| *n <= want && key <= *n).unwrap_or(key);
        if next != Some(start) {
            self.shown = None;
            self.reader.jump(&self.frames[start])?;
        }
        let stop = want.min(start.saturating_add(most.max(1) - 1));
        for i in start..=stop {
            // Only true again when this frame came out whole.
            self.shown = None;
            let p = self.reader.next_packet()?.context("the recording is shorter than expected")?;
            self.decoder.decode_frame(&p.data, &mut self.picture)?;
            self.shown = Some(i);
        }
        let ((w, h), (width, height)) = (self.size, self.picture.size());
        ensure!(w > 0 && h > 0 && w <= width && h <= height, "a picture has the wrong size");
        Ok((true, stop == want))
    }

    pub fn picture(&self) -> &Frame {
        &self.picture
    }
}

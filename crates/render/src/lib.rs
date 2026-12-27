//! Draws one moment of a finished video. What stands where is already decided:
//! a `Scene` holds plain numbers.
//!
//! The graphics card draws when there is a usable one, and the processor draws
//! the same picture otherwise. Both use the formulas described here, so the
//! preview and the exported file match on every computer.

mod cpu;
mod film;
mod gpu;
mod notes;
mod taps;

pub use cpu::Cpu;
pub use gpu::{Gpu, cards};

use anyhow::ensure;
use std::ops::Range;
use std::sync::Arc;
use swoomo_media::{Frame, Image};

/// A rectangle with fractions of pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    /// The same middle, with `by` less on every side.
    pub fn shrink(self, by: f32) -> Self {
        let by = by.min(self.width / 2.0 - 0.5).min(self.height / 2.0 - 0.5);
        Self { x: self.x + by, y: self.y + by, width: self.width - 2.0 * by, height: self.height - 2.0 * by }
    }

    fn is_valid(&self) -> bool {
        [self.x, self.y, self.width, self.height].iter().all(|v| v.is_finite()) && self.width > 0.0 && self.height > 0.0
    }
}

/// Red, green and blue from 0.0 to 1.0, as they are stored in a picture.
pub type Rgb = [f32; 3];

/// Everything needed to draw one frame. The canvas has the size of the output,
/// and all positions are canvas pixels unless they say otherwise.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// From the top left corner to the bottom right one.
    pub background: [Rgb; 2],
    /// L1. An opaque picture over these colours. It fills the canvas, and is
    /// sharpest in the output's size.
    pub wall: Option<Arc<NoteImage>>,
    /// The framed recording, with its inset.
    pub card: Area,
    pub corner: f32,
    pub inset: f32,
    pub inset_color: Rgb,
    pub shadow: Shadow,
    /// The part of the recording shown on the card, in recording pixels.
    pub source: Area,
    /// The part of the canvas that fills the output. Smaller means zoomed in.
    pub view: Area,
    /// E10. How dark the recording gets where no light falls, from 0.0 to 1.0.
    pub dim: f32,
    /// At most `MOST_LIGHTS` are drawn.
    pub lights: Vec<Light>,
    /// Z5. Over the recording and its background, below the texts. At most
    /// `MOST_LENSES` are drawn.
    pub lenses: Vec<Lens>,
    /// Around clicks, below the pointer. At most `MOST_RINGS` are drawn.
    pub rings: Vec<Ring>,
    pub cursor: Option<CursorAt>,
    /// E18, E19. Texts and shapes, over the recording and below the clicks.
    pub notes: Vec<NoteAt>,
    /// L6. Above everything but the notes that say so. Zooms do not move it.
    pub camera: Option<CameraAt>,
}

/// The camera's picture and whether it is new since the last call.
pub type FilmOf<'a> = Option<(&'a Image, bool)>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraAt {
    /// Its place in the output, in pixels.
    pub area: Area,
    /// The part of the camera's picture that shows, from 0.0 to 1.0.
    pub source: Area,
    pub corner: f32,
    pub shadow: Shadow,
    pub mirror: bool,
    /// 0.0 to 1.0.
    pub alpha: f32,
}

impl CameraAt {
    /// How many rows of the whole camera picture can be seen at this size.
    pub fn rows(&self) -> u32 {
        (self.area.height / self.source.height.max(0.01)).ceil() as u32
    }
}

/// E18, E19. A finished picture of a text or a shape, and where it goes.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteAt {
    pub image: Arc<NoteImage>,
    /// Its place in the output, in pixels. Zooms are in it already.
    pub area: Area,
    /// 0.0 to 1.0.
    pub alpha: f32,
    /// Over everything else, also over the camera.
    pub above: bool,
    /// It only shows in here: a place in the output, with round corners.
    pub clip: Option<(Area, f32)>,
}

/// Colours are multiplied by alpha.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl NoteImage {
    fn is_whole(&self) -> bool {
        self.width > 0 && self.height > 0 && self.rgba.len() == self.width as usize * self.height as usize * 4
    }

    /// None if it is small enough for a card that takes this many pixels.
    fn at_most(&self, most: u32) -> Option<Self> {
        let mut small = None;
        while let Some(i) = Some(small.as_ref().unwrap_or(self)).filter(|i| i.width.max(i.height) > most) {
            small = Some(i.half());
        }
        small
    }

    /// Half as large, for cards that cannot take more.
    fn half(&self) -> Self {
        let (width, height) = (self.width.div_ceil(2), self.height.div_ceil(2));
        let from = self.rgba.as_chunks::<4>().0;
        let at = |x: u32, y: u32| from[(y.min(self.height - 1) * self.width + x.min(self.width - 1)) as usize];
        let mean = |x: u32, y: u32| {
            let four = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
            std::array::from_fn::<u8, 4, _>(|c| ((four.iter().map(|p| u16::from(p[c])).sum::<u16>() + 2) / 4) as u8)
        };
        let rgba = (0..height).flat_map(|y| (0..width).flat_map(move |x| mean(2 * x, 2 * y))).collect();
        Self { width, height, rgba }
    }
}

pub const MOST_RINGS: usize = 8;
pub const MOST_LIGHTS: usize = 8;
pub const MOST_LENSES: usize = 4;
/// How bright the line at the very edge of a glass is.
const RIM: f32 = 0.55;

/// E10. A part of the recording that stays as bright as it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    pub area: Area,
    pub corner: f32,
    /// Over how many pixels it gets dark, half of them inside.
    pub soft: f32,
    /// How bright it is: 0.0 for as dark as the rest, up to 1.0.
    pub part: f32,
    /// The width of the bright line around it, and how much that shows.
    pub edge: (f32, f32),
}

/// Z5. A round magnifying glass. What lies in its middle stays there, and all
/// around it is larger. It shows the recording without its highlights, and what
/// lies behind the recording.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lens {
    pub x: f32,
    pub y: f32,
    /// To the outer edge.
    pub radius: f32,
    /// How many times larger, 1.0 or more.
    pub level: f32,
    /// The width of the white line, inside of the edge.
    pub line: f32,
    /// The width of a thin grey line at its very edge. Without it, nobody would
    /// see the glass on a white page.
    pub rim: f32,
    pub shadow: Shadow,
    /// 0.0 to 1.0.
    pub alpha: f32,
}

impl Lens {
    /// How far from its middle it changes something.
    fn reach(&self, zoom: f32) -> f32 {
        let shadow = if self.shadow.strength > 0.0 { self.shadow.blur + self.shadow.down.abs() } else { 0.0 };
        self.radius + shadow + 1.0 / zoom
    }

    fn is_valid(&self) -> bool {
        let all = [self.x, self.y, self.radius, self.level, self.line, self.rim, self.shadow.strength, self.shadow.blur, self.shadow.down, self.alpha];
        all.iter().all(|v| v.is_finite()) && self.radius > 0.0 && self.level >= 1.0
    }
}

/// A ring, or a dot when it is twice as wide as its radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ring {
    pub x: f32,
    pub y: f32,
    /// To the outer edge.
    pub radius: f32,
    pub width: f32,
    pub color: Rgb,
    /// 0.0 to 1.0.
    pub alpha: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Shadow {
    /// 0.0 for none, up to 1.0 for black.
    pub strength: f32,
    /// How far it fades out.
    pub blur: f32,
    /// How far it falls below the card.
    pub down: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CursorAt {
    /// Position in the list given to `set_cursors`.
    pub image: usize,
    /// Where the tip points.
    pub x: f32,
    pub y: f32,
    /// Canvas pixels for each pixel of the image.
    pub scale: f32,
    /// 0.0 to 1.0.
    pub alpha: f32,
    /// Z7. The way it moves while this frame is shown, with `x` and `y` in the
    /// middle. It blurs along it.
    pub trail: (f32, f32),
}

/// How often the pointer is drawn along its trail, at most.
const MOST_COPIES: f32 = 32.0;

impl CursorAt {
    /// Copies along the trail, close enough to look like one.
    fn copies(&self, zoom: f32) -> i32 {
        let way = self.trail.0.hypot(self.trail.1) * zoom;
        // Less than a pixel cannot be seen.
        if way < 1.0 { 1 } else { (way / 1.5).ceil().clamp(2.0, MOST_COPIES) as i32 }
    }
}

/// A pointer image. Colours are not multiplied by alpha.
#[derive(Debug, Clone, PartialEq)]
pub struct CursorImage {
    pub width: u32,
    pub height: u32,
    /// The pixel that points.
    pub hot: (f32, f32),
    pub rgba: Vec<u8>,
}

/// The largest picture that can be drawn. Older cards stop at 8192.
pub const LARGEST: u32 = 8192;

/// What a renderer gives back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Four bytes a pixel, as in `Image`.
    Bgrx,
    /// Ready for the video encoder, as in `Yuv`. Needs an even size.
    Yuv,
}

impl Format {
    /// Bytes in a row, and rows.
    fn layout(self, width: u32, height: u32) -> (u32, u32) {
        match self {
            Self::Bgrx => (width * 4, height),
            Self::Yuv => (width, height / 2 * 3),
        }
    }

    fn check(self, width: u32, height: u32, most: u32) -> anyhow::Result<()> {
        ensure!((1..=most).contains(&width) && (1..=most).contains(&height), "this video size is not possible");
        ensure!(self == Self::Bgrx || (width.is_multiple_of(2) && height.is_multiple_of(2)), "a video needs an even size");
        Ok(())
    }
}

/// Draws frames in order. Frames come out later than they go in, because a
/// graphics card works fastest with several on the way.
pub enum Renderer {
    Gpu(Box<Gpu>),
    Cpu(Cpu),
}

impl Renderer {
    /// Uses the graphics card if it works.
    pub fn new(width: u32, height: u32, format: Format, cursors: Arc<Vec<CursorImage>>) -> anyhow::Result<Self> {
        match Gpu::new(width, height, format, cursors.clone()) {
            Ok(g) => Ok(Self::Gpu(Box::new(g))),
            Err(_) => Ok(Self::Cpu(Cpu::new(width, height, format, cursors)?)),
        }
    }

    /// What draws, for people.
    pub fn name(&self) -> String {
        match self {
            Self::Gpu(g) => g.name().to_owned(),
            Self::Cpu(_) => "processor".into(),
        }
    }

    /// Starts one frame. `changed` tells whether the recording's picture is
    /// new since the last call; most are not, and sending it takes time.
    /// The camera only shows if both the scene and `film` have it.
    pub fn draw(&mut self, scene: &Scene, recording: &Frame, changed: bool, film: FilmOf) -> anyhow::Result<()> {
        match self {
            Self::Gpu(g) => g.draw(scene, recording, changed, film),
            Self::Cpu(c) => c.draw(scene, recording, changed, film),
        }
    }

    /// Frames started and not taken yet.
    pub fn waiting(&self) -> usize {
        match self {
            Self::Gpu(g) => g.waiting(),
            Self::Cpu(c) => c.waiting(),
        }
    }

    /// Whether `take` should be called before the next `draw`.
    pub fn is_full(&self) -> bool {
        match self {
            Self::Gpu(g) => g.waiting() >= gpu::DEPTH,
            Self::Cpu(c) => c.waiting() >= 1,
        }
    }

    /// Writes the oldest frame into `out`, waiting for it if needed.
    pub fn take(&mut self, out: &mut Vec<u8>) -> anyhow::Result<()> {
        match self {
            Self::Gpu(g) => g.take(out),
            Self::Cpu(c) => c.take(out),
        }
    }
}

fn check(scene: &Scene, recording: &Frame, cursors: usize) -> anyhow::Result<()> {
    ensure!(scene.card.is_valid() && scene.source.is_valid() && scene.view.is_valid(), "a part of the scene has no size");
    recording.check()?;
    let (width, height) = recording.size();
    ensure!(width <= LARGEST && height <= LARGEST, "the recording is too large");
    ensure!(scene.cursor.is_none_or(|c| c.image < cursors && c.scale > 0.0 && c.trail.0.is_finite() && c.trail.1.is_finite()), "unknown cursor image");
    let fine = |l: &Light| l.area.is_valid() && [l.corner, l.soft, l.part, l.edge.0, l.edge.1].iter().all(|v| v.is_finite());
    ensure!(scene.wall.as_ref().is_none_or(|w| w.is_whole()), "the background has no picture");
    ensure!(scene.dim.is_finite() && scene.lights.iter().all(fine), "a highlight has no place");
    ensure!(scene.lenses.iter().all(Lens::is_valid), "a magnifying glass has no place");
    for n in &scene.notes {
        let i = &n.image;
        let clip = n.clip.is_none_or(|(a, corner)| a.is_valid() && corner.is_finite());
        ensure!(n.area.is_valid() && n.alpha.is_finite() && clip, "a text or a shape has no place");
        ensure!(i.is_whole(), "a text or a shape has no picture");
    }
    if let Some(c) = &scene.camera {
        let inside = c.source.x >= 0.0 && c.source.y >= 0.0 && c.source.x + c.source.width <= 1.001 && c.source.y + c.source.height <= 1.001;
        ensure!(c.area.is_valid() && c.source.is_valid() && inside && c.corner.is_finite() && c.alpha.is_finite(), "the camera has no place");
    }
    Ok(())
}

/// Numbers both ways of drawing share, worked out once per frame.
struct Plan {
    /// Output pixels for each canvas pixel.
    zoom: f32,
    /// The card without its inset.
    picture: Area,
    picture_corner: f32,
    columns: taps::Taps,
    rows: taps::Taps,
    /// From where to where the recording may be read, across and down.
    part: (Range<u32>, Range<u32>),
}

/// The part of the recording along one axis: nothing outside the chosen part may
/// show, not even blended in.
fn part(from: f32, size: f32, whole: u32) -> Range<u32> {
    let first = from.floor().max(0.0) as u32;
    let last = (from + size).ceil().min(whole as f32) as u32;
    first..last.max(first + 1).min(whole)
}

/// Along one axis, for `out` pixels from the canvas position `left` on. The card
/// shows `source` at `at`: both a start and a size.
fn axis(out: u32, left: f64, zoom: f64, at: (f32, f32), source: (f32, f32), part: Range<u32>) -> taps::Taps {
    // Recording pixels for each output pixel, and where the first one lands.
    let step = f64::from(source.1) / (f64::from(at.1) * zoom);
    let start = f64::from(source.0) + (left - f64::from(at.0)) / f64::from(at.1) * f64::from(source.1);
    taps::Taps::new(out, start, step, part)
}

impl Plan {
    fn new(s: &Scene, width: u32, height: u32, recording: (u32, u32)) -> Self {
        let picture = s.card.shrink(s.inset);
        let zoom = width as f32 / s.view.width;
        let (p, from) = (&picture, &s.source);
        let part = (part(from.x, from.width, recording.0), part(from.y, from.height, recording.1));
        let z = f64::from(zoom);
        Self {
            zoom,
            picture,
            picture_corner: (s.corner - s.inset).max(0.0),
            columns: axis(width, f64::from(s.view.x), z, (p.x, p.width), (from.x, from.width), part.0.clone()),
            rows: axis(height, f64::from(s.view.y), z, (p.y, p.height), (from.y, from.height), part.1.clone()),
            part,
        }
    }
}

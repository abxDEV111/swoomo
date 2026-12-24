use crate::Color;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// E18, E19. A text, a shape, a picture or a drawing on the video, for some
/// time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    /// In recording time, so that cuts do not move it to another moment.
    pub start: i64,
    pub end: i64,
    pub kind: NoteKind,
    /// It belongs to the recorded picture and moves with it in zooms, or else it
    /// stays where it is in the video, above everything.
    pub moves: bool,
    /// Its middle, in parts of the recorded picture before any crop, or of the
    /// video. It may lie beside the picture, on the background.
    pub x: f32,
    pub y: f32,
    /// In the same parts. An arrow and a line go from one corner to the other,
    /// so these can be below zero. A text only has a width if its lines break
    /// there. A number has none.
    pub width: f32,
    pub height: f32,
    pub color: Color,
    pub comes: Motion,
    pub goes: Motion,

    // Texts and numbers. Sizes count as pixels in a video of 1080 lines.
    pub words: String,
    pub style: TextStyle,
    /// A font of the computer. Empty is our own.
    pub font: String,
    pub size: f32,
    pub number: u32,

    // Everything that is drawn with lines.
    pub line: f32,
    /// How much an arrow or a line is bent, to one side or the other.
    pub bend: f32,
    /// A box or a circle: how much of the colour is inside.
    pub fill: f32,
    pub corners: f32,
    /// Free drawing: each line from its start to its end, in parts of its place.
    pub strokes: Vec<Vec<(f32, f32)>>,

    /// The name of the picture in the project's folder `pictures`.
    pub file: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    Text,
    Arrow,
    Line,
    Box,
    Circle,
    /// A step: 1, 2, 3 …
    Number,
    Picture,
    Drawing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextStyle {
    /// On a dark box, or a white one if the letters are dark.
    Label,
    /// Only the letters.
    Plain,
    /// On a round field in the chosen colour.
    Accent,
    /// Large and bold.
    Title,
}

/// How something comes in, or goes out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    Fade,
    Slide,
    Pop,
    /// One letter after the other. Only a text can come like this.
    Typed,
    None,
}

impl NoteKind {
    /// It goes from one point to another.
    pub fn is_line(self) -> bool {
        matches!(self, Self::Arrow | Self::Line)
    }
}

impl TextStyle {
    /// The usual colour.
    pub fn color(self) -> Color {
        if self == Self::Accent { Note::ACCENT } else { [255; 3] }
    }
}

impl Default for Note {
    fn default() -> Self {
        Self {
            start: 0,
            end: Self::LENGTH,
            kind: NoteKind::Text,
            moves: true,
            x: 0.5,
            y: 0.5,
            width: 0.0,
            height: 0.0,
            color: [255; 3],
            comes: Motion::Pop,
            goes: Motion::Fade,
            words: String::new(),
            style: TextStyle::Label,
            font: String::new(),
            size: 48.0,
            number: 1,
            line: 8.0,
            bend: 0.0,
            fill: 0.0,
            corners: 14.0,
            strokes: vec![],
            file: String::new(),
        }
    }
}

impl Note {
    pub const ACCENT: Color = [255, 122, 69];
    pub const SIZE: RangeInclusive<f32> = 14.0..=240.0;
    pub const LINE: RangeInclusive<f32> = 2.0..=40.0;
    pub const CORNERS: RangeInclusive<f32> = 0.0..=100.0;
    pub const BEND: RangeInclusive<f32> = -0.5..=0.5;
    /// The shortest one.
    pub const LEAST: i64 = 100_000_000;
    /// A new one.
    pub const LENGTH: i64 = 3_000_000_000;
    /// Smaller than this, it could not be grabbed.
    pub const SMALLEST: f32 = 0.01;
    /// More words than this are a mistake, and would take very long to draw.
    pub const WORDS: usize = 2000;

    /// A new one of a kind, with its usual size and colour. `shape` is the width
    /// by the height of what its place counts in.
    pub fn new(kind: NoteKind, shape: f32) -> Self {
        let new = Self { kind, ..Self::default() };
        let round = |height: f32| (height / shape, height);
        let ((width, height), color) = match kind {
            NoteKind::Text => return new,
            NoteKind::Arrow => ((0.16, -0.12), Self::ACCENT),
            NoteKind::Line => ((0.2, 0.0), Self::ACCENT),
            NoteKind::Box => ((0.25, 0.2), Self::ACCENT),
            NoteKind::Circle => (round(0.25), Self::ACCENT),
            NoteKind::Number => ((0.0, 0.0), Self::ACCENT),
            NoteKind::Picture => (round(0.25), new.color),
            NoteKind::Drawing => ((1.0, 1.0), Self::ACCENT),
        };
        let bend = if kind == NoteKind::Arrow { 0.12 } else { 0.0 };
        Self { width, height, color, bend, ..new }
    }

    /// False when nothing useful is left of it.
    pub(crate) fn repair(&mut self) -> bool {
        let usual = Self::new(self.kind, 16.0 / 9.0);
        if ![self.x, self.y, self.width, self.height].iter().all(|v| v.is_finite()) {
            (self.x, self.y, self.width, self.height) = (usual.x, usual.y, usual.width, usual.height);
        }
        // A part of it may lie outside, but not so far that nobody finds it.
        (self.x, self.y) = (self.x.clamp(-0.5, 1.5), self.y.clamp(-0.5, 1.5));
        let least = match self.kind {
            NoteKind::Arrow | NoteKind::Line => -4.0,
            NoteKind::Text | NoteKind::Number => 0.0,
            _ => Self::SMALLEST,
        };
        (self.width, self.height) = (self.width.clamp(least, 4.0), self.height.clamp(least, 4.0));
        let within = |v: &mut f32, r: RangeInclusive<f32>, usual: f32| *v = if v.is_finite() { v.clamp(*r.start(), *r.end()) } else { usual };
        within(&mut self.size, Self::SIZE, usual.size);
        within(&mut self.line, Self::LINE, usual.line);
        within(&mut self.bend, Self::BEND, usual.bend);
        within(&mut self.fill, 0.0..=1.0, usual.fill);
        within(&mut self.corners, Self::CORNERS, usual.corners);
        if let Some((end, _)) = self.words.char_indices().nth(Self::WORDS) {
            self.words.truncate(end);
        }
        self.number = self.number.min(999);
        if self.goes == Motion::Typed {
            self.goes = Motion::None;
        }
        if self.comes == Motion::Typed && self.kind != NoteKind::Text {
            self.comes = Motion::None;
        }
        for s in &mut self.strokes {
            s.retain(|p| p.0.is_finite() && p.1.is_finite());
            s.iter_mut().for_each(|p| *p = (p.0.clamp(0.0, 1.0), p.1.clamp(0.0, 1.0)));
        }
        self.strokes.retain(|s| !s.is_empty());
        // Someone else's project must not make us read any other file.
        if self.file.contains(['/', '\\', '\0']) || self.file.starts_with('.') {
            self.file.clear();
        }
        let empty = match self.kind {
            NoteKind::Drawing => self.strokes.is_empty(),
            NoteKind::Picture => self.file.is_empty(),
            _ => false,
        };
        !empty && self.start >= 0 && self.start < self.end
    }
}

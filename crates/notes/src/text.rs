//! E18. Sets text in any script, with the fonts of the computer.

use crate::{DARK, Letters, Painter, Scale, WHITE, is_dark, paint, shapes};
use cosmic_text::{Attrs, Buffer, CacheKey, CacheKeyFlags, Command, Family, Metrics, Shaping, SwashContent, Weight, Wrap};
use swoomo_project::{Color, Note, NoteKind, TextStyle};
use tiny_skia::{FillRule, IntSize, Path, PathBuilder, Pixmap, PixmapPaint, Transform};

/// From one line to the next, for each pixel of the size.
const LINE: f32 = 1.24;

pub struct Set {
    glyphs: Vec<Glyph>,
    pub width: f32,
    pub height: f32,
    /// The width of its longest line.
    longest: f32,
    steps: usize,
    lost: bool,
}

struct Glyph {
    key: CacheKey,
    /// Its place on the line, from the middle of the whole text.
    x: f32,
    y: f32,
    /// When it comes while the text is typed.
    step: usize,
}

impl Set {
    pub fn letters(&self) -> Letters {
        Letters { steps: self.steps, lost: self.lost }
    }
}

/// Bold. Fonts for other scripts, such as Chinese, have no steps in between, and
/// a similar one would only be found by luck.
const WEIGHT: Weight = Weight::BOLD;

/// How large the letters are.
fn size(n: &Note) -> f32 {
    if n.style == TextStyle::Title { n.size * 1.6 } else { n.size }
}

/// From the letters to the edge of the box around them: across and down.
pub fn padding(n: &Note) -> (f32, f32) {
    match n.style {
        TextStyle::Label => (n.size * 0.6, n.size * 0.24),
        TextStyle::Accent => (n.size * 0.75, n.size * 0.24),
        TextStyle::Plain | TextStyle::Title => (n.size * 0.12, 0.0),
    }
}

/// Colour of the letters, and of the field behind them.
fn colors(n: &Note) -> (Color, Option<Color>) {
    match n.style {
        TextStyle::Label => (n.color, Some(if is_dark(n.color) { WHITE } else { DARK })),
        TextStyle::Accent => (if is_dark(n.color) || n.color == Note::ACCENT { WHITE } else { DARK }, Some(n.color)),
        TextStyle::Plain | TextStyle::Title => (n.color, None),
    }
}

/// How far the shadow of its letters reaches. Bright letters without a field
/// need one, or nobody could read them on a bright ground.
pub fn shadow(n: &Note) -> f32 {
    let bare = n.kind == NoteKind::Text && matches!(n.style, TextStyle::Plain | TextStyle::Title);
    if bare && !is_dark(n.color) { size(n) * 0.07 } else { 0.0 }
}

impl Painter {
    pub(crate) fn set(&mut self, n: &Note, unit: f32) -> Set {
        let size = size(n);
        // Somebody else's project may use a font that is not here.
        let family = if n.font.is_empty() || !self.has(&n.font) { &self.ours } else { &n.font };
        let mut attrs = Attrs::new().family(Family::Name(family)).weight(WEIGHT).cache_key_flags(CacheKeyFlags::DISABLE_HINTING);
        if n.style == TextStyle::Title {
            attrs = attrs.letter_spacing(-0.015);
        }
        let mut buffer = Buffer::new_empty(Metrics::new(size, size * LINE));
        buffer.set_wrap(Wrap::WordOrGlyph);
        let across = (n.width > 0.0).then(|| (n.width * unit - 2.0 * padding(n).0).max(size));
        buffer.set_size(across, None);
        // Without letters, there is still a line that can be seen and clicked.
        let empty = n.words.trim().is_empty();
        buffer.set_text(if empty { "…" } else { &n.words }, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);

        // Every line has its middle in the middle.
        let ends = |glyphs: &[cosmic_text::LayoutGlyph]| glyphs.iter().fold((f32::MAX, f32::MIN), |(a, b), g| (a.min(g.x), b.max(g.x + g.w)));
        let (mut longest, mut height) = (size * 0.3, 0f32);
        for run in buffer.layout_runs() {
            let (a, b) = ends(run.glyphs);
            longest = longest.max(b - a);
            height = height.max(run.line_top + run.line_height);
        }
        let width = across.map_or(longest, |w| w.max(longest));
        let mut glyphs = vec![];
        let mut order = vec![];
        for run in buffer.layout_runs() {
            let (a, b) = ends(run.glyphs);
            for g in run.glyphs {
                let (key, ..) = CacheKey::new(g.font_id, g.glyph_id, g.font_size, (0.0, 0.0), g.font_weight, g.cache_key_flags);
                order.push((run.line_i, g.start));
                glyphs.push(Glyph {
                    key,
                    x: g.x + g.font_size * g.x_offset - (a + b) / 2.0,
                    y: run.line_y + g.y - g.font_size * g.y_offset - height / 2.0,
                    step: 0,
                });
            }
        }
        // They come as they are read, also from right to left.
        let mut steps = order.clone();
        steps.sort_unstable();
        steps.dedup();
        for (g, o) in glyphs.iter_mut().zip(&order) {
            g.step = steps.partition_point(|s| s < o);
        }
        let lost = glyphs.iter().any(|g| g.key.glyph_id == 0);
        Set { glyphs, width, height, longest, steps: steps.len(), lost }
    }

    pub(crate) fn text(&mut self, to: &mut Pixmap, n: &Note, s: &Scale, at: Transform, letters: Option<usize>) {
        let set = self.set(n, s.unit.0);
        let (ink, field) = colors(n);
        if let Some(color) = field {
            let (x, y) = padding(n);
            let (w, h) = (if s.tight { set.longest } else { set.width } + 2.0 * x, set.height + 2.0 * y);
            let corner = if n.style == TextStyle::Accent { (n.size * LINE + 2.0 * y) / 2.0 } else { n.size * 0.3 };
            if let Some(p) = shapes::round_box(w, h, corner) {
                to.fill_path(&p, &paint(color, 1.0), FillRule::Winding, at, None);
            }
        }
        let far = shadow(n);
        if far > 0.0 {
            // A few faint ones look like a soft one.
            for (down, alpha) in [(0.35, 0.16), (0.6, 0.14), (1.0, 0.1)] {
                self.glyphs(to, &set, DARK, alpha, at.pre_translate(0.0, far * down), letters);
            }
        }
        self.glyphs(to, &set, ink, 1.0, at, letters);
    }

    /// For the digits in a circle, which stand higher than the line they are on.
    /// One line in the size and colour of `n`, with the middle of a large letter at
    /// zero. So all keys beside each other have their letters at one height.
    pub(crate) fn line_of_capitals(&mut self, to: &mut Pixmap, n: &Note, at: Transform) {
        let set = self.set(&Note { words: "H".into(), ..n.clone() }, 0.0);
        let h = set.glyphs.first().and_then(|g| Some((self.outline(g.key)?.bounds(), g.y)));
        let down = h.map_or(0.0, |(b, y)| -(b.top() + b.bottom()) / 2.0 - y);
        let set = self.set(n, 0.0);
        self.glyphs(to, &set, n.color, 1.0, at.pre_translate(0.0, down), None);
    }

    pub(crate) fn letters_in_the_middle(&mut self, to: &mut Pixmap, n: &Note, at: Transform) {
        let set = self.set(n, 0.0);
        let (mut top, mut bottom) = (f32::MAX, f32::MIN);
        for g in &set.glyphs {
            if let Some(b) = self.outline(g.key).map(|p| p.bounds()) {
                (top, bottom) = (top.min(b.top() + g.y), bottom.max(b.bottom() + g.y));
            }
        }
        let down = if top < bottom { -(top + bottom) / 2.0 } else { 0.0 };
        self.glyphs(to, &set, n.color, 1.0, at.pre_translate(0.0, down), None);
    }

    fn outline(&mut self, key: CacheKey) -> Option<Path> {
        let mut b = PathBuilder::new();
        // They count from the line upwards.
        for c in self.glyphs.get_outline_commands(&mut self.fonts, key)? {
            match c {
                Command::MoveTo(p) => b.move_to(p.x, -p.y),
                Command::LineTo(p) => b.line_to(p.x, -p.y),
                Command::QuadTo(c, p) => b.quad_to(c.x, -c.y, p.x, -p.y),
                Command::CurveTo(c, d, p) => b.cubic_to(c.x, -c.y, d.x, -d.y, p.x, -p.y),
                Command::Close => b.close(),
            }
        }
        b.finish()
    }

    /// Whether the letters of this font have colours of their own.
    fn is_colorful(&mut self, key: CacheKey) -> bool {
        if let Some(known) = self.colorful.get(&key.font_id) {
            return *known;
        }
        let small = CacheKey { font_size_bits: 16f32.to_bits(), ..key };
        let Some(image) = self.glyphs.get_image_uncached(&mut self.fonts, small) else { return false };
        if image.data.is_empty() {
            return false; // a space tells nothing
        }
        let color = image.content == SwashContent::Color;
        self.colorful.insert(key.font_id, color);
        color
    }

    fn glyphs(&mut self, to: &mut Pixmap, set: &Set, ink: Color, alpha: f32, at: Transform, letters: Option<usize>) {
        let shown = letters.unwrap_or(usize::MAX);
        let paint = paint(ink, alpha);
        for g in set.glyphs.iter().filter(|g| g.step < shown) {
            if self.is_colorful(g.key) {
                if alpha == 1.0 {
                    self.emoji(to, g, at);
                }
                continue;
            }
            if let Some(p) = self.outline(g.key) {
                to.fill_path(&p, &paint, FillRule::Winding, at.pre_translate(g.x, g.y), None);
            }
        }
    }

    fn emoji(&mut self, to: &mut Pixmap, g: &Glyph, at: Transform) {
        let size = f32::from_bits(g.key.font_size_bits) * at.sx;
        let key = CacheKey { font_size_bits: size.to_bits(), ..g.key };
        let Some(image) = self.glyphs.get_image_uncached(&mut self.fonts, key) else { return };
        let mut data = image.data;
        for p in data.as_chunks_mut::<4>().0 {
            let c = tiny_skia::ColorU8::from_rgba(p[0], p[1], p[2], p[3]).premultiply();
            *p = [c.red(), c.green(), c.blue(), c.alpha()];
        }
        let picture = IntSize::from_wh(image.placement.width, image.placement.height).and_then(|s| Pixmap::from_vec(data, s));
        if let Some(p) = picture {
            let (x, y) = (g.x * at.sx + at.tx, g.y * at.sy + at.ty);
            to.draw_pixmap(x.round() as i32 + image.placement.left, y.round() as i32 - image.placement.top, p.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
    }
}

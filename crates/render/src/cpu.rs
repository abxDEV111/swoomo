//! Drawing without a graphics card. The same formulas are in scene.wgsl.

use crate::film::FilmPlan;
use crate::taps::Taps;
use crate::{Area, CameraAt, CursorImage, FilmOf, Format, LARGEST, Lens, MOST_LENSES, MOST_LIGHTS, MOST_RINGS, NoteImage, Plan, RIM, Scene, axis, check};
use anyhow::Context;
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use swoomo_media::{Frame, Image, Picture, Yuv, bgrx_to_yuv};

pub struct Cpu {
    width: u32,
    height: u32,
    format: Format,
    cursors: Arc<Vec<CursorImage>>,
    /// The recording's picture as BGRx, when it came in another form.
    recording: Image,
    done: VecDeque<Vec<u8>>,
    spare: Vec<Vec<u8>>,
}

/// Shares pieces of work between all threads of the processor. `room` makes
/// the memory each thread works in.
fn share<T: Send, R>(pieces: impl Iterator<Item = T> + Send, room: impl Fn() -> R + Sync, work: impl Fn(&mut R, T) -> anyhow::Result<()> + Sync) -> anyhow::Result<()> {
    let pieces = Mutex::new(pieces);
    let failed = Mutex::new(Ok(()));
    std::thread::scope(|scope| {
        for _ in 0..threads() {
            scope.spawn(|| {
                let mut room = room();
                loop {
                    let next = pieces.lock().unwrap_or_else(PoisonError::into_inner).next();
                    let Some(piece) = next else { break };
                    if let Err(e) = work(&mut room, piece) {
                        *failed.lock().unwrap_or_else(PoisonError::into_inner) = Err(e);
                        break;
                    }
                }
            });
        }
    });
    failed.into_inner().unwrap_or_else(PoisonError::into_inner)
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get()).min(8)
}

/// Rows in one piece of work: an even number, because colours come in pairs of
/// rows. Small pieces, because those with only background finish early.
fn band(height: u32) -> usize {
    (height as usize).div_ceil(threads() * 4).next_multiple_of(2)
}

impl Cpu {
    pub fn new(width: u32, height: u32, format: Format, cursors: Arc<Vec<CursorImage>>) -> anyhow::Result<Self> {
        format.check(width, height, LARGEST)?;
        Ok(Self { width, height, format, cursors, recording: Image::default(), done: VecDeque::new(), spare: vec![] })
    }

    /// Replaces the pointer images.
    pub fn set_cursors(&mut self, cursors: Arc<Vec<CursorImage>>) {
        self.cursors = cursors;
    }

    pub fn waiting(&self) -> usize {
        self.done.len()
    }

    fn convert(&mut self, yuv: &Yuv) -> anyhow::Result<()> {
        let (row, band) = (yuv.width as usize * 4, band(yuv.height));
        (self.recording.width, self.recording.height) = (yuv.width, yuv.height);
        self.recording.data.resize(row * yuv.height as usize, 0);
        share(self.recording.data.chunks_mut(band * row).enumerate(), || (), |_, (i, rows)| {
            yuv.rows_to_bgrx(i * band..i * band + rows.len() / row, rows)
        })
    }

    pub fn draw(&mut self, scene: &Scene, recording: &Frame, changed: bool, film: FilmOf) -> anyhow::Result<()> {
        check(scene, recording, self.cursors.len())?;
        if let Frame::Yuv(yuv) = recording
            && (changed || (self.recording.width, self.recording.height) != recording.size())
        {
            self.convert(yuv)?;
        }
        let picture = match recording {
            Frame::Yuv(_) => &self.recording,
            Frame::Bgrx(p) => p,
        };
        let (width, height) = (self.width as usize, self.height as usize);
        let plan = Plan::new(scene, self.width, self.height, recording.size());
        let lenses = scene.lenses.iter().take(MOST_LENSES).map(|l| LensPlan::new(scene, &plan, l, (self.width, self.height))).collect::<Vec<_>>();
        let film = scene.camera.zip(film).and_then(|(c, (image, _))| Some((c, image, FilmPlan::new(&c, (self.width, self.height), (image.width, image.height))?)));
        let painter = Painter { film: film.as_ref(), lenses: &lenses, s: scene, plan: &plan, recording: picture, width, height, cursors: &self.cursors };
        let paint = |first: usize, out: &mut [u8], lines: &mut Room| {
            for (y, row) in out.chunks_exact_mut(width * 4).enumerate() {
                painter.row(first + y, row, lines);
            }
        };
        let band = band(self.height);
        let mut out = self.spare.pop().unwrap_or_default();
        match self.format {
            Format::Bgrx => {
                out.resize(width * height * 4, 0);
                share(out.chunks_mut(band * width * 4).enumerate(), Room::default, |lines, (i, rows)| {
                    paint(i * band, rows, lines);
                    Ok(())
                })?;
            }
            Format::Yuv => {
                out.resize(Yuv::len(self.width, self.height), 0);
                let (light, color) = out.split_at_mut(width * height);
                let pieces = light.chunks_mut(band * width).zip(color.chunks_mut(band / 2 * width)).enumerate();
                share(pieces, <(Room, Vec<u8>, Vec<u8>)>::default, |(lines, rows, spare), (i, (light, color))| {
                    rows.resize(light.len() * 4, 0);
                    paint(i * band, rows, lines);
                    let p = Picture { data: rows, stride: width * 4, width: width as u32, height: (light.len() / width) as u32 };
                    bgrx_to_yuv(&p, light, color, spare)
                })?;
            }
        }
        self.done.push_back(out);
        Ok(())
    }

    pub fn take(&mut self, out: &mut Vec<u8>) -> anyhow::Result<()> {
        let done = self.done.pop_front().context("no frame was drawn")?;
        self.spare.push(std::mem::replace(out, done));
        Ok(())
    }
}

/// Recording rows already scaled to the output's width. Neighbouring output
/// rows need mostly the same ones.
#[derive(Default)]
struct Lines {
    /// Recording row held by each slot.
    held: Vec<Option<usize>>,
    data: Vec<Vec<[f32; 4]>>,
    sum: Vec<[f32; 4]>,
}

/// What each thread works in: for the recording, the camera and the glasses.
#[derive(Default)]
struct Room {
    screen: Lines,
    film: Lines,
    lenses: [Lines; MOST_LENSES],
}

/// Z5. The output pixels of a magnifying glass, and what they show of the
/// recording.
struct LensPlan {
    x: Range<usize>,
    y: Range<usize>,
    columns: Taps,
    rows: Taps,
}

impl LensPlan {
    fn new(s: &Scene, plan: &Plan, l: &Lens, out: (u32, u32)) -> Self {
        let (zoom, p, from) = (plan.zoom, &plan.picture, &s.source);
        let one = |middle: f32, view: f32, most: u32, at: (f32, f32), source: (f32, f32), part: &Range<u32>| {
            let pixel = |canvas: f32| ((canvas - view) * zoom).clamp(0.0, most as f32);
            let (a, b) = (pixel(middle - l.radius - 1.0 / zoom).floor() as usize, pixel(middle + l.radius + 1.0 / zoom).ceil() as usize);
            let left = f64::from(view) + a as f64 / f64::from(zoom);
            let left = f64::from(middle) + (left - f64::from(middle)) / f64::from(l.level);
            (a..b, axis((b - a) as u32, left, f64::from(zoom) * f64::from(l.level), at, source, part.clone()))
        };
        let (x, columns) = one(l.x, s.view.x, out.0, (p.x, p.width), (from.x, from.width), &plan.part.0);
        let (y, rows) = one(l.y, s.view.y, out.1, (p.y, p.height), (from.y, from.height), &plan.part.1);
        Self { x, y, columns, rows }
    }
}

impl Lines {
    /// Scales one row of a picture into `sum`, from 0 to 255.
    fn scale(&mut self, image: &Image, (across, down): (&Taps, &Taps), y: usize, columns: Range<usize>) {
        let (first, weights) = down.of(y);
        let (slots, width) = (weights.len(), across.first.len());
        if self.held.len() != slots {
            self.held = vec![None; slots];
            self.data = vec![vec![[0.0; 4]; width]; slots];
        }
        self.sum.clear();
        self.sum.resize(width, [0.0; 4]);
        for (i, w) in weights.iter().enumerate() {
            if *w == 0.0 {
                continue;
            }
            let from = first + i;
            let slot = from % slots;
            if self.held[slot] != Some(from) {
                self.held[slot] = Some(from);
                let stride = image.width as usize * 4;
                let row = image.data[from * stride..][..stride].as_chunks::<4>().0;
                for x in columns.clone() {
                    let (first, weights) = across.of(x);
                    let mut sum = [0f32; 4];
                    for (p, w) in row[first..first + weights.len()].iter().zip(weights) {
                        for c in 0..4 {
                            sum[c] += f32::from(p[c]) * w;
                        }
                    }
                    self.data[slot][x] = sum;
                }
            }
            for (s, d) in self.sum[columns.clone()].iter_mut().zip(&self.data[slot][columns.clone()]) {
                for c in 0..4 {
                    s[c] += d[c] * w;
                }
            }
        }
        for s in &mut self.sum[columns] {
            *s = s.map(|v| v.clamp(0.0, 255.0));
        }
    }
}

struct Painter<'a> {
    s: &'a Scene,
    plan: &'a Plan,
    recording: &'a Image,
    width: usize,
    height: usize,
    cursors: &'a [CursorImage],
    film: Option<&'a (CameraAt, &'a Image, FilmPlan)>,
    lenses: &'a [LensPlan],
}

/// Distance to the edge of a rounded rectangle. Negative inside.
fn edge(x: f32, y: f32, r: &Area, corner: f32) -> f32 {
    let (hw, hh) = (r.width * 0.5, r.height * 0.5);
    let (qx, qy) = ((x - r.x - hw).abs() - hw + corner, (y - r.y - hh).abs() - hh + corner);
    let (ox, oy) = (qx.max(0.0), qy.max(0.0));
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - corner
}

fn mix(a: [f32; 3], b: [f32; 3], part: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] * (1.0 - part) + b[i] * part)
}

/// L1. The picture behind the recording, at a part of the canvas.
fn wall_at(w: &NoteImage, x: f32, y: f32) -> [f32; 3] {
    let axis = |part: f32, size: u32| {
        let q = (part * size as f32 - 0.5).clamp(0.0, (size - 1) as f32);
        (q as usize, (q as usize + 1).min(size as usize - 1), q.fract())
    };
    let ((l, r, across), (t, b, down)) = (axis(x, w.width), axis(y, w.height));
    let at = |x: usize, y: usize| {
        let p = &w.rgba[(y * w.width as usize + x) * 4..][..3];
        [f32::from(p[0]) / 255.0, f32::from(p[1]) / 255.0, f32::from(p[2]) / 255.0]
    };
    mix(mix(at(l, t), at(r, t), across), mix(at(l, b), at(r, b), across), down)
}

impl Painter<'_> {
    fn row(&self, y: usize, out: &mut [u8], Room { screen: lines, film, lenses }: &mut Room) {
        let (s, zoom) = (self.s, self.plan.zoom);
        let cy = s.view.y + (y as f32 + 0.5) / zoom;
        let at = |x: usize| s.view.x + (x as f32 + 0.5) / zoom;

        // Output columns that the picture touches, and those it fully covers.
        let r = &self.plan.picture;
        let column = |canvas: f32| ((canvas - s.view.x) * zoom).clamp(-2.0, self.width as f32 + 2.0);
        let touched = (column(r.x).floor() as i32 - 1).clamp(0, self.width as i32) as usize
            ..(column(r.x + r.width).ceil() as i32 + 1).clamp(0, self.width as i32) as usize;
        let inside_y = edge(r.x + r.width / 2.0, cy, r, 0.0);
        let covers = inside_y * zoom < 0.5;
        if covers {
            lines.scale(self.recording, (&self.plan.columns, &self.plan.rows), y.min(self.height - 1), touched.clone());
            self.light(cy, &mut lines.sum, touched.clone());
        }
        // Rows through the round corners start a corner's width further in.
        let near = cy < r.y + self.plan.picture_corner + 1.0 || cy > r.y + r.height - self.plan.picture_corner - 1.0;
        let margin = if near { self.plan.picture_corner + 1.0 / zoom } else { 1.0 / zoom };
        let full = if covers && inside_y * zoom <= -0.5 {
            (column(r.x + margin).ceil() as i32).clamp(0, self.width as i32) as usize..(column(r.x + r.width - margin).floor() as i32).clamp(0, self.width as i32) as usize
        } else {
            0..0
        };

        let mut x = 0;
        while x < self.width {
            if full.contains(&x) {
                for (o, c) in out[x * 4..full.end * 4].as_chunks_mut::<4>().0.iter_mut().zip(&lines.sum[x..full.end]) {
                    *o = [(c[0] + 0.5) as u8, (c[1] + 0.5) as u8, (c[2] + 0.5) as u8, 255];
                }
                x = full.end;
                continue;
            }
            let cx = at(x);
            let mut c = self.behind(cx, cy, zoom);
            let picture = (0.5 - edge(cx, cy, r, self.plan.picture_corner) * zoom).clamp(0.0, 1.0);
            if picture > 0.0 && covers && touched.contains(&x) {
                let [b, g, r, _] = lines.sum[x];
                c = mix(c, [r / 255.0, g / 255.0, b / 255.0], picture);
            }
            let [r, g, b] = c.map(|v| (v * 255.0 + 0.5) as u8);
            out[x * 4..][..4].copy_from_slice(&[b, g, r, 255]);
            x += 1;
        }
        self.glasses(y, out, lenses);
        self.notes(y, out, false);
        self.rings(y, out);
        self.cursor(y, out);
        self.camera(y, out, film);
        self.notes(y, out, true);
    }

    /// Everything behind the recording. One pixel is 1 / zoom wide.
    fn behind(&self, cx: f32, cy: f32, zoom: f32) -> [f32; 3] {
        let s = self.s;
        let canvas = (s.view.width * self.plan.zoom, s.view.height * self.plan.zoom);
        let t = ((cx / canvas.0 + cy / canvas.1) * 0.5).clamp(0.0, 1.0);
        let mut c = match &s.wall {
            Some(w) => wall_at(w, cx / canvas.0, cy / canvas.1),
            None => mix(s.background[0], s.background[1], t),
        };
        if s.shadow.strength > 0.0 {
            let d = edge(cx, cy - s.shadow.down, &s.card, s.corner);
            let v = (0.5 - d / (2.0 * s.shadow.blur)).clamp(0.0, 1.0);
            let keep = 1.0 - s.shadow.strength * v * v * (3.0 - 2.0 * v);
            c = c.map(|v| v * keep);
        }
        let card = (0.5 - edge(cx, cy, &s.card, s.corner) * zoom).clamp(0.0, 1.0);
        mix(c, s.inset_color, card)
    }

    /// Z5. The magnifying glasses over the recording.
    fn glasses(&self, y: usize, out: &mut [u8], lines: &mut [Lines]) {
        let zoom = self.plan.zoom;
        for ((l, plan), lines) in self.s.lenses.iter().zip(self.lenses).zip(lines) {
            let (reach, dy) = (l.reach(zoom), self.canvas(0, y).1 - l.y);
            if dy.abs() > reach {
                continue;
            }
            let covers = plan.y.contains(&y) && !plan.x.is_empty();
            if covers {
                lines.scale(self.recording, (&plan.columns, &plan.rows), y - plan.y.start, 0..plan.x.len());
            }
            for x in self.columns(l.x - reach, l.x + reach) {
                let dx = self.canvas(x, y).0 - l.x;
                let d = (dx * dx + dy * dy).sqrt() - l.radius;
                let below = dy - l.shadow.down;
                let v = (0.5 - ((dx * dx + below * below).sqrt() - l.radius) / (2.0 * l.shadow.blur.max(0.01))).clamp(0.0, 1.0);
                let shade = l.shadow.strength * v * v * (3.0 - 2.0 * v);
                let part = (0.5 - d * zoom).clamp(0.0, 1.0);
                let mut glass = [0.0; 3];
                if part > 0.0 && covers && plan.x.contains(&x) {
                    let (zoom, qx, qy) = (zoom * l.level, l.x + dx / l.level, l.y + dy / l.level);
                    let picture = (0.5 - edge(qx, qy, &self.plan.picture, self.plan.picture_corner) * zoom).clamp(0.0, 1.0);
                    if picture < 1.0 {
                        glass = self.behind(qx, qy, zoom);
                    }
                    let [b, g, r, _] = lines.sum[x - plan.x.start];
                    glass = mix(glass, [r / 255.0, g / 255.0, b / 255.0], picture);
                    if l.line > 0.0 {
                        glass = mix(glass, [1.0; 3], (0.5 + (d + l.line) * self.plan.zoom).clamp(0.0, 1.0));
                    }
                    if l.rim > 0.0 {
                        glass = mix(glass, [RIM; 3], (0.5 + (d + l.rim) * self.plan.zoom).clamp(0.0, 1.0));
                    }
                }
                let keep = 1.0 - (part + (1.0 - part) * shade) * l.alpha;
                for (o, v) in out[x * 4..][..3].iter_mut().zip([glass[2], glass[1], glass[0]]) {
                    *o = (f32::from(*o) * keep + v * 255.0 * part * l.alpha + 0.5) as u8;
                }
            }
        }
    }

    /// E10. Darkens the recording's pixels in one row, except in the lights.
    fn light(&self, cy: f32, row: &mut [[f32; 4]], columns: Range<usize>) {
        let (s, zoom) = (self.s, self.plan.zoom);
        let lights = &s.lights[..s.lights.len().min(MOST_LIGHTS)];
        if lights.is_empty() {
            return;
        }
        for x in columns {
            let cx = s.view.x + (x as f32 + 0.5) / zoom;
            let (mut light, mut glow) = (0f32, 0f32);
            for l in lights {
                let d = edge(cx, cy, &l.area, l.corner);
                let v = (0.5 - d / l.soft.max(1.0 / zoom)).clamp(0.0, 1.0);
                light = light.max(v * v * (3.0 - 2.0 * v) * l.part);
                glow = glow.max((0.5 - (d.abs() - l.edge.0 * 0.5) * zoom).clamp(0.0, 1.0) * l.edge.1);
            }
            let keep = (1.0 - s.dim * (1.0 - light)) * (1.0 - glow);
            row[x] = row[x].map(|v| v * keep + 255.0 * glow);
        }
    }

    /// E18, E19. The same as notes.wgsl.
    fn notes(&self, y: usize, out: &mut [u8], above: bool) {
        let size = (self.width as u32, self.height as u32);
        for n in self.s.notes.iter().filter(|n| n.above == above) {
            let Some((left, top, width, height)) = n.part(size).filter(|p| (p.1..p.1 + p.3).contains(&(y as u32))) else { continue };
            debug_assert!(top + height <= size.1);
            let (i, (clip, corner)) = (&*n.image, n.clip_or_all(size));
            let from = i.rgba.as_chunks::<4>().0;
            // What one output pixel covers of the picture: from, to, and which
            // of its pixels are touched.
            let covers = |at: usize, start: f32, size: f32, whole: u32| {
                let step = whole as f32 / size;
                let (middle, half) = ((at as f32 + 0.5 - start) * step, step.max(1.0) * 0.5);
                let (a, b) = (middle - half, middle + half);
                (a, b, a.floor().max(0.0) as usize..(b.ceil().max(0.0) as usize).min(whole as usize))
            };
            let part = |a: f32, b: f32, at: usize| b.min(at as f32 + 1.0) - a.max(at as f32);
            let (above, below, rows) = covers(y, n.area.y, n.area.height, i.height);
            for x in left as usize..(left + width) as usize {
                let (before, after, columns) = covers(x, n.area.x, n.area.width, i.width);
                let mut sum = [0f32; 4];
                for row in rows.clone() {
                    let down = part(above, below, row);
                    for column in columns.clone() {
                        let part = part(before, after, column) * down;
                        let p = from[row * i.width as usize + column];
                        for c in 0..4 {
                            sum[c] += f32::from(p[c]) * part;
                        }
                    }
                }
                if sum[3] <= 0.0 {
                    continue;
                }
                let inside = (0.5 - edge(x as f32 + 0.5, y as f32 + 0.5, &clip, corner)).clamp(0.0, 1.0);
                let k = n.alpha * inside / ((after - before) * (below - above));
                let keep = 1.0 - sum[3] * k / 255.0;
                for (o, v) in out[x * 4..][..3].iter_mut().zip([sum[2], sum[1], sum[0]]) {
                    *o = (f32::from(*o) * keep + v * k + 0.5) as u8;
                }
            }
        }
    }

    /// L6. The same as camera.wgsl.
    fn camera(&self, y: usize, out: &mut [u8], lines: &mut Lines) {
        let Some((c, image, plan)) = self.film else { return };
        let (cy, blur) = (y as f32 + 0.5, c.shadow.blur.max(0.01));
        let reach = if c.shadow.strength > 0.0 { blur + c.shadow.down.abs() + 2.0 } else { 1.0 };
        if cy < c.area.y - reach || cy > c.area.y + c.area.height + reach {
            return;
        }
        let covers = (plan.y.start as usize..plan.y.end as usize).contains(&y);
        if covers {
            lines.scale(image, (&plan.columns, &plan.rows), y - plan.y.start as usize, 0..plan.columns.first.len());
        }
        let column = |v: f32| v.clamp(0.0, self.width as f32) as usize;
        for x in column((c.area.x - reach).floor())..column((c.area.x + c.area.width + reach).ceil()) {
            let cx = x as f32 + 0.5;
            let s = (0.5 - edge(cx, cy - c.shadow.down, &c.area, c.corner) / (2.0 * blur)).clamp(0.0, 1.0);
            let shade = c.shadow.strength * s * s * (3.0 - 2.0 * s);
            let part = (0.5 - edge(cx, cy, &c.area, c.corner)).clamp(0.0, 1.0);
            let color = if part > 0.0 && covers { lines.sum.get(x.wrapping_sub(plan.x.start as usize)).copied().unwrap_or_default() } else { [0.0; 4] };
            let keep = 1.0 - (part + (1.0 - part) * shade) * c.alpha;
            for (o, v) in out[x * 4..][..3].iter_mut().zip(color) {
                *o = (f32::from(*o) * keep + v * part * c.alpha + 0.5) as u8;
            }
        }
    }

    /// Output columns around a part of the canvas.
    fn columns(&self, from: f32, to: f32) -> Range<usize> {
        let column = |canvas: f32| ((canvas - self.s.view.x) * self.plan.zoom).clamp(-2.0, self.width as f32 + 2.0);
        column(from).floor().max(0.0) as usize..(column(to).ceil().max(0.0) as usize).min(self.width)
    }

    /// The canvas position in the middle of an output pixel.
    fn canvas(&self, x: usize, y: usize) -> (f32, f32) {
        (self.s.view.x + (x as f32 + 0.5) / self.plan.zoom, self.s.view.y + (y as f32 + 0.5) / self.plan.zoom)
    }

    fn rings(&self, y: usize, out: &mut [u8]) {
        let zoom = self.plan.zoom;
        for r in self.s.rings.iter().take(MOST_RINGS) {
            let reach = r.radius.max(r.width - r.radius) + 1.0 / zoom;
            if (self.canvas(0, y).1 - r.y).abs() > reach {
                continue;
            }
            for x in self.columns(r.x - reach, r.x + reach) {
                let (cx, cy) = self.canvas(x, y);
                let away = ((cx - r.x) * (cx - r.x) + (cy - r.y) * (cy - r.y)).sqrt();
                let off = (away - r.radius + r.width * 0.5).abs() - r.width * 0.5;
                let part = (0.5 - off * zoom).clamp(0.0, 1.0) * r.alpha;
                if part > 0.0 {
                    for (o, c) in out[x * 4..][..3].iter_mut().zip([r.color[2], r.color[1], r.color[0]]) {
                        *o = (f32::from(*o) * (1.0 - part) + c * 255.0 * part + 0.5) as u8;
                    }
                }
            }
        }
    }

    fn cursor(&self, y: usize, out: &mut [u8]) {
        let Some(c) = self.s.cursor else { return };
        let image = &self.cursors[c.image];
        let (left, top) = (c.x - image.hot.0 * c.scale, c.y - image.hot.1 * c.scale);
        let way = (c.trail.0 / c.scale, c.trail.1 / c.scale);
        let half = (way.0.abs() * 0.5, way.1.abs() * 0.5);
        let qy = (self.canvas(0, y).1 - top) / c.scale - 0.5;
        if qy <= -1.0 - half.1 || qy >= image.height as f32 + half.1 {
            return;
        }
        let copies = c.copies(self.plan.zoom);
        let (from, to) = (left - (1.0 + half.0) * c.scale, left + (image.width as f32 + 1.0 + half.0) * c.scale);
        for x in self.columns(from, to) {
            let qx = (self.canvas(x, y).0 - left) / c.scale - 0.5;
            let mut sum = [0f32; 4];
            for i in 0..copies {
                let on = (i as f32 + 0.5) / copies as f32 - 0.5;
                add(image, qx - way.0 * on, qy - way.1 * on, &mut sum);
            }
            let sum = sum.map(|v| v * c.alpha / copies as f32);
            for (o, s) in out[x * 4..][..3].iter_mut().zip([sum[2], sum[1], sum[0]]) {
                *o = (f32::from(*o) * (1.0 - sum[3]) + s + 0.5) as u8;
            }
        }
    }
}

/// Adds the pointer at a place between its pixels, multiplied by its alpha.
fn add(image: &CursorImage, qx: f32, qy: f32, sum: &mut [f32; 4]) {
    if qx <= -1.0 || qy <= -1.0 || qx >= image.width as f32 || qy >= image.height as f32 {
        return;
    }
    let (ix, iy) = (qx.floor(), qy.floor());
    let (px, py) = (qx - ix, qy - iy);
    for (dx, dy, part) in [(0, 0, (1. - px) * (1. - py)), (1, 0, px * (1. - py)), (0, 1, (1. - px) * py), (1, 1, px * py)] {
        let (tx, ty) = (ix as i32 + dx, iy as i32 + dy);
        if tx < 0 || ty < 0 || tx >= image.width as i32 || ty >= image.height as i32 {
            continue;
        }
        let p = &image.rgba[(ty as usize * image.width as usize + tx as usize) * 4..][..4];
        let a = f32::from(p[3]) / 255.0 * part;
        for i in 0..3 {
            sum[i] += f32::from(p[i]) * a;
        }
        sum[3] += a;
    }
}

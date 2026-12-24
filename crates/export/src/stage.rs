//! L5, L6. Where the screen and the camera stand, and how they move when the
//! view changes. Numbers are on the canvas, whose shorter side has 1080 pixels.

use std::ops::Range;
use swoomo_project::{BoxShape, CameraLook, CameraPart, Cuts, View};
use swoomo_render::{Area, Shadow};

/// A change takes this long. It ends at the moment that was chosen, so that
/// the new view is already there when the editor stands on it.
const MOVE: i64 = 500_000_000;
/// Between the small box and the edge, at rest.
const MARGIN: f32 = 32.0;
/// The small box in the closest zooms.
const SHRUNK: f32 = 0.72;

/// Everything that moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub screen: Area,
    /// How much of the screen's shadow is left.
    pub shade: f32,
    /// How much of the pointer and its clicks shows.
    pub pointer: f32,
    /// 0.0: a zoom enlarges the whole canvas. 1.0: it stays inside the
    /// screen's card, because something else stands beside it.
    pub inside: f32,
    pub camera: Area,
    pub corner: f32,
    pub alpha: f32,
    pub shadow: Shadow,
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    if k == 1.0 { b } else { a + (b - a) * k }
}

pub fn mix_area(a: Area, b: Area, k: f32) -> Area {
    Area::new(mix(a.x, b.x, k), mix(a.y, b.y, k), mix(a.width, b.width, k), mix(a.height, b.height, k))
}

impl Layout {
    fn mix(&self, b: &Self, k: f32) -> Self {
        let m = |f: fn(&Self) -> f32| mix(f(self), f(b), k);
        Self {
            screen: mix_area(self.screen, b.screen, k),
            shade: m(|l| l.shade),
            pointer: m(|l| l.pointer),
            inside: m(|l| l.inside),
            camera: mix_area(self.camera, b.camera, k),
            corner: m(|l| l.corner),
            alpha: m(|l| l.alpha),
            shadow: Shadow { strength: m(|l| l.shadow.strength), blur: m(|l| l.shadow.blur), down: m(|l| l.shadow.down) },
        }
    }
}

/// The same middle, times `by`.
fn sized(a: Area, by: f32) -> Area {
    let (width, height) = (a.width * by, a.height * by);
    Area::new(a.x + (a.width - width) / 2.0, a.y + (a.height - height) / 2.0, width, height)
}

/// As large as possible inside `room`, in the middle.
pub fn fit(size: (f32, f32), room: Area) -> Area {
    let k = (room.width / size.0).min(room.height / size.1);
    let (width, height) = (size.0 * k, size.1 * k);
    Area::new(room.x + (room.width - width) / 2.0, room.y + (room.height - height) / 2.0, width, height)
}

/// As small as possible around `room`, with the same middle.
pub fn cover(size: (f32, f32), room: Area) -> Area {
    let k = (room.width / size.0).max(room.height / size.1);
    let (width, height) = (size.0 * k, size.1 * k);
    Area::new(room.x + (room.width - width) / 2.0, room.y + (room.height - height) / 2.0, width, height)
}

/// L6. The small box. The editor uses it too, to let the mouse move it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmallBox {
    canvas: (f32, f32),
    size: (f32, f32),
}

impl SmallBox {
    /// `aspect` is the width of the camera's picture divided by its height.
    pub fn new(canvas: (f32, f32), aspect: f32, part: &CameraPart) -> Self {
        let height = canvas.0.min(canvas.1) * part.size;
        let width = if part.shape == BoxShape::Wide { height * aspect } else { height };
        let k = ((canvas.0 - 2.0 * MARGIN) / width).min((canvas.1 - 2.0 * MARGIN) / height).min(1.0);
        Self { canvas, size: (width * k, height * k) }
    }

    /// Room for moving between the margins.
    pub fn free(&self, by: f32) -> (f32, f32) {
        ((self.canvas.0 - 2.0 * MARGIN - self.size.0 * by).max(0.0), (self.canvas.1 - 2.0 * MARGIN - self.size.1 * by).max(0.0))
    }

    /// Its place on the canvas, in `by` times its size. It never leaves the
    /// canvas.
    pub fn area(&self, x: f32, y: f32, by: f32) -> Area {
        let (free, (width, height)) = (self.free(by), (self.size.0 * by, self.size.1 * by));
        let at = |v: f32, free: f32, size: f32, canvas: f32| (MARGIN + v * free).clamp(0.0, (canvas - size).max(0.0));
        Area::new(at(x, free.0, width, self.canvas.0), at(y, free.1, height, self.canvas.1), width, height)
    }

    /// The other way round: the settings for a left upper corner.
    pub fn place(&self, x: f32, y: f32, by: f32) -> (f32, f32) {
        let free = self.free(by);
        let part = |v: f32, free: f32| if free < 1.0 { 0.5 } else { ((v - MARGIN) / free).clamp(*CameraPart::PLACES.start(), *CameraPart::PLACES.end()) };
        (part(x, free.0), part(y, free.1))
    }

    fn corner(part: &CameraPart, a: &Area) -> f32 {
        let most = a.width.min(a.height) / 2.0;
        if part.shape == BoxShape::Circle { most } else { most * part.corners }
    }
}

/// How the video is framed.
#[derive(Clone, Copy)]
pub struct Framing {
    pub canvas: (f32, f32),
    pub padding: f32,
    pub corner: f32,
    pub shadow: Shadow,
    /// L3. The screen fills whatever place it has, and its edges are cut.
    pub fill: bool,
}

pub struct Stage {
    framing: Framing,
    aspect: f32,
    mirror: bool,
    /// What shows from when on. Here, `start` counts in video time.
    parts: Vec<CameraPart>,
}

impl Stage {
    /// `films` are the stretches of the recording that have camera pictures.
    pub fn new(framing: Framing, look: &CameraLook, aspect: f32, films: &[Range<i64>], cuts: &Cuts) -> Self {
        Self { framing, aspect, mirror: look.mirror, parts: parts(look, films, cuts) }
    }

    /// Whether the camera shows at all.
    pub fn is_used(&self) -> bool {
        self.parts.iter().any(|p| p.view != View::Screen)
    }

    fn number(&self, t: i64) -> usize {
        self.parts.partition_point(|p| p.start <= t).max(1) - 1
    }

    /// Whether the small box shows, and does not change into something else.
    pub fn is_small(&self, t: i64) -> bool {
        let i = self.number(t);
        self.parts[i].view == View::Small && self.parts.get(i + 1).is_none_or(|n| !n.soft || t <= n.start - MOVE)
    }

    /// L3. The place of the screen while it stands beside the camera. In order,
    /// and each from this moment on. None: it has its usual place.
    pub fn beside(&self, card: Area) -> Vec<(i64, Option<Area>)> {
        let whole = Area::new(0.0, 0.0, self.framing.canvas.0, self.framing.canvas.1);
        let begins = |i: usize| {
            let p = &self.parts[i];
            // It is already there when the change ends.
            i.checked_sub(1).filter(|_| p.soft).map_or(p.start, |b| p.start - MOVE.min(p.start - self.parts[b].start))
        };
        self.parts.iter().enumerate().map(|(i, p)| (begins(i), (p.view == View::Split).then(|| self.split(p, card, whole).0))).collect()
    }

    /// Everything at a moment of the video. `card` is the screen's usual place,
    /// and `level` how close the zoom is.
    pub fn at(&self, t: i64, card: Area, level: f32) -> Layout {
        let i = self.number(t);
        let now = &self.parts[i];
        let Some(next) = self.parts.get(i + 1).filter(|n| n.soft) else { return self.layout(now, now, card, level) };
        let time = MOVE.min(next.start - now.start).max(1);
        let v = ((t - (next.start - time)) as f32 / time as f32).clamp(0.0, 1.0);
        let from = self.layout(now, next, card, level);
        if v == 0.0 { from } else { from.mix(&self.layout(next, now, card, level), v * v * v * (v * (v * 6.0 - 15.0) + 10.0)) }
    }

    /// `other` is the part on the other side of a change.
    fn layout(&self, part: &CameraPart, other: &CameraPart, card: Area, level: f32) -> Layout {
        let f = &self.framing;
        let whole = Area::new(0.0, 0.0, f.canvas.0, f.canvas.1);
        match part.view {
            View::Small => {
                let by = if part.shrink { mix(1.0, SHRUNK, (level - 1.0).clamp(0.0, 1.0)) } else { 1.0 };
                let camera = SmallBox::new(f.canvas, self.aspect, part).area(part.x, part.y, by);
                let shadow = Shadow { strength: part.shadow, blur: 30.0, down: 9.0 };
                Layout { screen: card, shade: 1.0, pointer: 1.0, inside: 0.0, camera, corner: SmallBox::corner(part, &camera), alpha: 1.0, shadow }
            }
            // The screen hides behind the camera, a little smaller, so that
            // nothing of it looks out at the edges. A pointer still would.
            View::Full => Layout { screen: sized(card, 0.97), shade: 0.0, pointer: 0.0, inside: 1.0, camera: whole.shrink(f.padding), corner: f.corner, alpha: 1.0, shadow: f.shadow },
            View::Split => {
                let (screen, camera) = self.split(part, card, whole);
                Layout { screen, shade: 1.0, pointer: 1.0, inside: 1.0, camera, corner: f.corner, alpha: 1.0, shadow: f.shadow }
            }
            // The camera fades where it was, or where it is about to be.
            View::Screen => {
                let near = if other.view == View::Screen { CameraPart::default() } else { other.clone() };
                let l = self.layout(&near, other, card, level);
                let camera = sized(l.camera, if other.view == View::Full { 1.0 } else { 0.85 });
                Layout { screen: card, shade: 1.0, pointer: 1.0, inside: 0.0, camera, corner: l.corner * camera.height / l.camera.height, alpha: 0.0, ..l }
            }
        }
    }

    /// The camera gets a column, or a row in upright videos.
    fn split(&self, part: &CameraPart, card: Area, whole: Area) -> (Area, Area) {
        let room = whole.shrink(self.framing.padding);
        // A wide frame would leave no room for the screen beside the camera.
        let fit = |size, room| if self.framing.fill { room } else { fit(size, room) };
        let gap = (self.framing.padding * 0.5).min(room.width.max(room.height) * 0.1);
        if whole.width >= whole.height {
            let column = room.width * part.share;
            let s = fit((card.width, card.height), Area::new(0.0, room.y, room.width - gap - column, room.height));
            let left = room.x + (room.width - gap - column - s.width) / 2.0;
            let (screen, camera) = if part.first { (left + column + gap, left) } else { (left, left + s.width + gap) };
            (Area { x: screen, ..s }, Area::new(camera, s.y, column, s.height))
        } else {
            let row = room.height * part.share;
            let s = fit((card.width, card.height), Area::new(room.x, 0.0, room.width, room.height - gap - row));
            let top = room.y + (room.height - gap - row - s.height) / 2.0;
            let (screen, camera) = if part.first { (top + row + gap, top) } else { (top, top + s.height + gap) };
            (Area { y: screen, ..s }, Area::new(s.x, camera, s.width, row))
        }
    }

    /// The part of the camera's picture that fills a place, without
    /// stretching it.
    pub fn cover(&self, a: &Area) -> Area {
        let wide = a.width / a.height / self.aspect;
        let (width, height) = if wide < 1.0 { (wide, 1.0) } else { (1.0, 1.0 / wide) };
        Area::new((1.0 - width) / 2.0, (1.0 - height) / 2.0, width, height)
    }

    pub fn mirror(&self) -> bool {
        self.mirror
    }
}

/// The parts that are left after the cuts. Where nothing was filmed, only the
/// screen shows, and the camera comes and goes softly there.
fn parts(look: &CameraLook, films: &[Range<i64>], cuts: &Cuts) -> Vec<CameraPart> {
    // Where the camera only begins, the first pictures are for the movement.
    let begins = |i: usize| films[i].start > i.checked_sub(1).map_or(0, |b| films[b].end);
    let films: Vec<Range<i64>> = films.iter().enumerate().map(|(i, f)| f.start + if begins(i) { MOVE } else { 0 }..f.end).collect();
    let at = |t: i64| if films.iter().any(|f| f.contains(&t)) { look.parts[look.at(t)].clone() } else { CameraPart::new(t, View::Screen) };
    let mut changes: Vec<i64> = look.parts.iter().map(|v| v.start).chain(films.iter().flat_map(|f| [f.start, f.end])).collect();
    changes.sort_unstable();
    let mut out: Vec<CameraPart> = vec![];
    for (i, c) in cuts.clips().iter().enumerate() {
        for t in std::iter::once(c.start).chain(changes.iter().copied().filter(|t| c.start < *t && *t < c.end)) {
            let mut part = at(t);
            // Only the start of a part can be a jump. Where the camera goes on
            // after a gap, or after a cut in the video, it comes softly.
            part.soft |= part.start != t;
            part.start = cuts.video_in(i, t);
            if out.last().is_none_or(|l| !l.looks_like(&part)) {
                out.push(part);
            }
        }
    }
    if out.is_empty() {
        out.push(CameraPart::new(0, View::Screen));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::Clip;

    const S: i64 = 1_000_000_000;
    const CARD: Area = Area { x: 60.0, y: 33.75, width: 1800.0, height: 1012.5 };

    fn framing() -> Framing {
        Framing { canvas: (1920.0, 1080.0), padding: 60.0, corner: 14.0, shadow: Shadow { strength: 0.5, blur: 40.0, down: 14.0 }, fill: false }
    }

    fn look(views: &[(i64, View)]) -> CameraLook {
        CameraLook { parts: views.iter().map(|v| CameraPart::new(v.0 * S, v.1)).collect(), ..CameraLook::default() }
    }

    #[test]
    fn l5_views_follow_cuts_and_missing_pictures() {
        use View::*;
        let l = look(&[(0, Small), (10, Full), (20, Split)]);
        let all = Cuts::new(&[], 30 * S);
        let list = |films: &[Range<i64>], cuts: &Cuts| parts(&l, films, cuts).iter().map(|v| (v.start / S, v.view)).collect::<Vec<_>>();
        assert_eq!(list(std::slice::from_ref(&(0..30 * S)), &all), [(0, Small), (10, Full), (20, Split)]);
        // The camera was unplugged at 15 s, and another part had none.
        assert_eq!(list(std::slice::from_ref(&(2 * S..15 * S)), &all), [(0, Screen), (2, Small), (10, Full), (15, Screen)]);
        // The camera has pictures before it moves in, and while it leaves.
        let one = parts(&l, std::slice::from_ref(&(2 * S..15 * S)), &all);
        assert_eq!((one[1].start, one[3].start), (2 * S + MOVE, 15 * S));
        assert_eq!(list(&[0..5 * S, 5 * S..30 * S], &all), [(0, Small), (10, Full), (20, Split)]);
        assert_eq!(list(&[], &all), [(0, Screen)]);
        let clip = |a: i64, b: i64, speed| Clip::new(a * S, b * S, speed);
        let cuts = Cuts::new(&[clip(0, 8, 2.0), clip(12, 14, 1.0), clip(24, 30, 1.0)], 30 * S);
        assert_eq!(list(std::slice::from_ref(&(0..30 * S)), &cuts), [(0, Small), (4, Full), (6, Split)]);
    }

    #[test]
    fn l5_a_view_has_arrived_at_its_moment_and_moves_softly() {
        use View::*;
        let l = look(&[(0, Small), (5, Full), (10, Split), (15, Screen), (20, Small)]);
        let s = Stage::new(framing(), &l, 16.0 / 9.0, std::slice::from_ref(&(0..30 * S)), &Cuts::new(&[], 30 * S));
        let at = |t: i64| s.at(t, CARD, 1.0);
        assert_eq!(at(5 * S - MOVE), at(S));
        assert_eq!(at(5 * S).camera, Area::new(60.0, 60.0, 1800.0, 960.0));
        assert_eq!((at(5 * S).inside, at(2 * S).inside, at(2 * S).screen), (1.0, 0.0, CARD));
        // A pointer would look out from behind the camera.
        assert_eq!([2, 5, 10, 16].map(|s| at(s * S).pointer), [1.0, 0.0, 1.0, 1.0]);
        assert_eq!((at(16 * S).alpha, at(16 * S).screen), (0.0, CARD));
        // Never a jump, also not at the start and the end of a change.
        for ms in 0..25_000 {
            let (a, b) = (at(ms * 1_000_000), at((ms + 1) * 1_000_000));
            let far = |a: Area, b: Area| (a.x - b.x).abs().max((a.width - b.width).abs()).max((a.y - b.y).abs());
            assert!((b.alpha - a.alpha).abs() < 0.01, "{ms} ms");
            // While it cannot be seen, it may change places.
            assert!(far(a.screen, b.screen) < 8.0 && (far(a.camera, b.camera) < 8.0 || a.alpha.max(b.alpha) < 0.001), "{ms} ms: {a:?} {b:?}");
        }
        // Screen and camera side by side, equally high, and inside the frame.
        let l = at(12 * S);
        assert!((l.camera.x - l.screen.x - l.screen.width - 30.0).abs() < 0.01 && (l.camera.x + l.camera.width - 1860.0).abs() < 0.01, "{l:?}");
        assert_eq!((l.camera.y, l.camera.height), (l.screen.y, l.screen.height));
        assert!((l.screen.width / l.screen.height - 16.0 / 9.0).abs() < 0.01);
        // Its part of the picture is not stretched.
        let c = s.cover(&l.camera);
        assert!((c.width * 16.0 / 9.0 / c.height - l.camera.width / l.camera.height).abs() < 0.001 && c.height == 1.0, "{c:?}");
    }

    #[test]
    fn l5_each_part_has_its_own_box_and_comes_softly_or_at_once() {
        let left = CameraPart { x: 0.0, size: 0.4, shape: BoxShape::Circle, ..CameraPart::new(5 * S, View::Small) };
        let jump = CameraPart { first: true, share: 0.5, soft: false, ..CameraPart::new(10 * S, View::Split) };
        // Cut, but not changed: nothing moves there.
        let same = CameraPart { start: 15 * S, soft: true, ..jump.clone() };
        let l = CameraLook { parts: vec![CameraPart::default(), left, jump, same], ..CameraLook::default() };
        let film = 0..30 * S;
        let films = std::slice::from_ref(&film);
        let s = Stage::new(framing(), &l, 16.0 / 9.0, films, &Cuts::new(&[], 30 * S));
        let at = |ms: i64| s.at(ms * 1_000_000, CARD, 1.0);
        assert_eq!(at(5000).camera, Area::new(32.0, 1080.0 - 32.0 - 432.0, 432.0, 432.0));
        assert!(at(4750).camera.x > 300.0 && at(4750).camera.x < 1200.0, "on its way");
        assert!(!s.is_small(4_750_000_000) && s.is_small(4 * S) && s.is_small(9_999_000_000));
        assert_eq!(at(9999), at(6000), "it waits for its moment");
        let l = at(10_000);
        assert!(l.camera.x < l.screen.x && (l.camera.width - 900.0).abs() < 0.1, "{l:?}");
        assert_eq!(s.parts.len(), 3);
        assert_eq!(at(14_800), at(20_000));
        // After a cut in the video, it goes softly from what is left.
        let clip = |a: i64, b: i64| Clip::new(a * S, b * S, 1.0);
        let all = |clips: &[Clip]| parts(&l_of(&s), films, &Cuts::new(clips, 30 * S)).iter().map(|p| (p.start / S, p.soft)).collect::<Vec<_>>();
        assert_eq!(all(&[clip(0, 8), clip(11, 30)]), [(0, true), (5, true), (8, true)]);
        assert_eq!(all(&[clip(0, 8), clip(10, 30)]), [(0, true), (5, true), (8, false)]);
    }

    fn l_of(s: &Stage) -> CameraLook {
        CameraLook { parts: s.parts.clone(), ..CameraLook::default() }
    }

    #[test]
    fn l5_l6_every_shape_of_video_has_room() {
        for canvas in [(1920.0, 1080.0), (1080.0, 1080.0), (1080.0, 1920.0), (4320.0, 1080.0), (1080.0, 9000.0)] {
            for padding in [0.0, 60.0, 400.0] {
                for (shape, size, x, y, share) in [(BoxShape::Wide, 0.7, 1.2, -0.2, 0.6), (BoxShape::Circle, 0.12, 0.0, 1.0, 0.15), (BoxShape::Square, 0.7, 0.5, 0.3, 0.28)] {
                    for view in [View::Small, View::Full, View::Split, View::Screen] {
                        let l = CameraLook { parts: vec![CameraPart { shape, size, x, y, share, first: x < 0.5, ..CameraPart::new(0, view) }], ..CameraLook::default() };
                        let f = Framing { canvas, padding, fill: x > 1.0, ..framing() };
                        let s = Stage::new(f, &l, 4.0 / 3.0, std::slice::from_ref(&(0..S)), &Cuts::new(&[], S));
                        let card = Area::new(0.0, 0.0, canvas.0, canvas.1).shrink(padding);
                        for level in [1.0, 1.7, 5.0] {
                            let l = s.at(0, card, level);
                            for a in [l.camera, l.screen] {
                                assert!(a.width > 0.9 && a.height > 0.9 && a.x > -0.01 && a.y > -0.01, "{canvas:?} {padding} {view:?} {a:?}");
                                assert!(a.x + a.width < canvas.0 + 0.01 && a.y + a.height < canvas.1 + 0.01, "{canvas:?} {padding} {view:?} {a:?}");
                            }
                        }
                    }
                }
            }
        }
        // Moving it with the mouse and reading its place give the same.
        let b = SmallBox::new((1920.0, 1080.0), 1.5, &CameraPart::default());
        let a = b.area(0.3, 0.9, 1.0);
        let (x, y) = b.place(a.x, a.y, 1.0);
        assert!((x - 0.3).abs() < 1e-4 && (y - 0.9).abs() < 1e-4);
    }
}

//! E9, E10, Z5. Which masks, highlights and magnifying glasses there are at each
//! moment, and where.

use std::ops::Range;
use swoomo_media::{Hide, Mask};
use swoomo_project::{Comes, Cuts, Edit, Form, Item, Kind};
use swoomo_render::{Area, Light};

/// Masks are there this much longer on both sides: two pictures. A picture that
/// was recorded right at an end must not show for a moment.
const SPARE: i64 = 34_000_000;
/// In pixels of the recording, on every side. A video smears colours this far
/// when it smooths the borders of its blocks.
const GROW: f32 = 4.0;
/// How long a highlight or a glass takes to come in, or to go out.
pub const COMES: i64 = 250_000_000;
/// The bright line, on the canvas.
const EDGE: (f32, f32) = (2.5, 0.92);

/// From when to when it shows in the video. None if all of it was cut out.
pub fn item_in_video(i: &Item, cuts: &Cuts) -> Option<Range<i64>> {
    in_video_between(i.start, i.end, cuts)
}

/// The same for anything with a start and an end in recording time. A title
/// card at one of them is not a part of it.
pub fn in_video_between(start: i64, end: i64, cuts: &Cuts) -> Option<Range<i64>> {
    let left = cuts.clips().iter().any(|c| c.start.max(start) < c.end.min(end));
    let place = cuts.nearest(start)..cuts.nearest_end(end);
    (left && !place.is_empty()).then_some(place)
}

#[derive(Default)]
pub struct Items {
    masks: Vec<Item>,
    /// And from when to when they show, in the video.
    lights: Vec<(Item, Range<i64>)>,
    glasses: Vec<(Item, Range<i64>)>,
}

/// Z5. A magnifying glass at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glass {
    /// Its middle, on the canvas.
    pub x: f32,
    pub y: f32,
    /// From side to side, in parts of the video's shorter side.
    pub size: f32,
    pub level: f32,
    /// How much of it can be seen.
    pub alpha: f32,
    /// It is at the pointer now.
    pub follows: bool,
    pub line: f32,
    pub shadow: f32,
}

/// How much of something is there at `t`: it comes in softly, and goes out so.
fn there(comes: Comes, r: &Range<i64>, t: i64) -> f32 {
    if comes == Comes::AtOnce {
        return 1.0;
    }
    let v = ((t - r.start).min(r.end - t) as f32 / COMES.min((r.end - r.start) / 3).max(1) as f32).clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

impl Items {
    pub fn new(edit: &Edit, cuts: &Cuts) -> Self {
        if edit.rows.items.hidden {
            return Self::default();
        }
        let masks = edit.items.iter().filter(|i| i.kind.hides()).copied().collect();
        let of = |kind| edit.items.iter().filter(|i| i.kind == kind).filter_map(|i| Some((*i, item_in_video(i, cuts)?))).collect();
        Self { masks, lights: of(Kind::Highlight), glasses: of(Kind::Magnify) }
    }

    /// The masks at a moment of the recording. `whole` is the recorded picture,
    /// in its own pixels. They start and end at once and never fade.
    pub fn masks(&self, t: i64, whole: Area) -> Vec<Mask> {
        // Letters are about as large in a small window as on a large screen.
        let k = (whole.width.min(whole.height) / 1080.0).max(1.0);
        let on = self.masks.iter().filter(|i| i.start - SPARE <= t && t < i.end + SPARE);
        on.map(|i| {
            let side = |from: f32, size: f32, at: f32, part: f32| {
                let (a, b) = ((from + at * size - GROW).max(from), (from + (at + part) * size + GROW).min(from + size));
                (a.floor().max(0.0) as u32..b.ceil() as u32, ((b - a) / (i.blocks * k)) as u32)
            };
            let ((x, across), (y, down)) = (side(whole.x, whole.width, i.x, i.width), side(whole.y, whole.height, i.y, i.height));
            let blocks = (across.max(1), down.max(1));
            let how = match i.kind {
                Kind::Blur => Hide::Blur(blocks.0, blocks.1),
                Kind::Pixels => Hide::Pixels(blocks.0, blocks.1),
                Kind::Cover | Kind::Highlight | Kind::Magnify => Hide::Cover(i.color),
            };
            Mask { x, y, how }
        }).collect()
    }

    /// The highlights at a moment of the video, and how dark the rest is.
    /// `whole` is the recorded picture on the canvas, and `mouse` the pointer.
    pub fn lights(&self, t: i64, whole: Area, mouse: Option<(f32, f32)>) -> (f32, Vec<Light>) {
        let all: Vec<(f32, f32, Light)> = self.lights.iter().filter(|l| l.1.contains(&t)).map(|(i, r)| {
            let on = there(i.comes, r, t);
            let (mut w, mut h) = (i.width * whole.width, i.height * whole.height);
            let own = (whole.x + i.x * whole.width + w / 2.0, whole.y + i.y * whole.height + h / 2.0);
            let (x, y) = mouse.filter(|_| i.follow).unwrap_or(own);
            if i.form == Form::Circle {
                (w, h) = (w.min(h), w.min(h));
            }
            if i.comes == Comes::Grow {
                (w, h) = (w * (0.4 + 0.6 * on), h * (0.4 + 0.6 * on));
            }
            let (w, h) = (w.max(1.0), h.max(1.0));
            let corner = match i.form {
                Form::Box => 0.0,
                Form::Round => i.corners.min(w.min(h) / 2.0),
                Form::Circle => w.min(h) / 2.0,
            };
            let edge = if i.edge { (EDGE.0, EDGE.1 * on) } else { (0.0, 0.0) };
            (on, i.dim * on, Light { area: Area::new(x - w / 2.0, y - h / 2.0, w, h), corner, soft: i.soft, part: 1.0, edge })
        }).collect();
        let most = |v: fn(&(f32, f32, Light)) -> f32| all.iter().map(v).fold(0.0, f32::max);
        let (on, dim) = (most(|l| l.0), most(|l| l.1));
        // Of two, the one that is still coming in is not as bright yet.
        (dim, all.into_iter().filter(|l| l.0 > 0.0).map(|l| Light { part: l.0 / on, ..l.2 }).collect())
    }

    /// Z5. The magnifying glasses at a moment of the video. A new one lies above
    /// an older one.
    pub fn glasses(&self, t: i64, whole: Area, mouse: Option<(f32, f32)>) -> Vec<Glass> {
        let all = self.glasses.iter().filter(|g| g.1.contains(&t)).map(|(i, r)| {
            let on = there(i.comes, r, t);
            // It grows out of the picture, and so does what it shows.
            let (size, level) = if i.comes == Comes::Grow { (i.size * (0.4 + 0.6 * on), 1.0 + (i.level - 1.0) * on) } else { (i.size, i.level) };
            let mouse = mouse.filter(|_| i.follow);
            let (x, y) = mouse.unwrap_or((whole.x + i.x * whole.width, whole.y + i.y * whole.height));
            Glass { x, y, size, level, alpha: on, follows: mouse.is_some(), line: i.line, shadow: i.shadow }
        });
        all.filter(|g| g.alpha > 0.0).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::Clip;

    const S: i64 = 1_000_000_000;
    const WHOLE: Area = Area { x: 0.0, y: 0.0, width: 1920.0, height: 1080.0 };

    fn items(all: Vec<Item>) -> Items {
        Items::new(&Edit { items: all, ..Edit::default() }, &Cuts::new(&[], 60 * S))
    }

    #[test]
    fn e9_masks_are_there_at_once_and_a_little_longer() {
        let i = items(vec![Item { start: 5 * S, end: 7 * S, kind: Kind::Cover, ..Item::default() }]);
        let on = |t: i64| i.masks(t, WHOLE).len();
        assert_eq!([on(5 * S - 33_000_000), on(5 * S), on(7 * S - 1), on(7 * S + 33_000_000)], [1; 4]);
        assert_eq!([on(5 * S - 35_000_000), on(7 * S + 35_000_000)], [0; 2]);
    }

    #[test]
    fn e9_a_mask_never_covers_less_than_was_chosen() {
        // An area of a larger screen, at an odd place.
        let whole = Area::new(101.0, 51.0, 1280.0, 720.0);
        for n in 0..200 {
            let part = |k: usize| (n * k % 97) as f32 / 97.0;
            let i = Item { width: 0.05 + part(3) * 0.4, height: 0.05 + part(5) * 0.4, x: part(7) * 0.5, y: part(11) * 0.5, kind: Kind::Pixels, ..Item::default() };
            let m = &items(vec![i]).masks(S, whole)[0];
            let (x, y) = (101.0 + i.x * 1280.0, 51.0 + i.y * 720.0);
            assert!(m.x.start as f32 <= x && m.x.end as f32 >= x + i.width * 1280.0 && m.y.start as f32 <= y && m.y.end as f32 >= y + i.height * 720.0);
            assert!(m.x.start >= 101 && m.x.end <= 1381 && m.y.start >= 51 && m.y.end <= 771, "never what lies outside the recording");
            let Hide::Pixels(across, down) = m.how else { panic!() };
            assert!(m.x.len() as f32 / across as f32 >= 24.0 && m.y.len() as f32 / down as f32 >= 24.0 || across == 1 || down == 1);
        }
        // On a larger screen, blocks have the same part of the picture.
        let i = Item { kind: Kind::Blur, x: 0.0, y: 0.0, width: 1.0, height: 1.0, ..Item::default() };
        let how = |whole| items(vec![i]).masks(S, whole)[0].how;
        assert_eq!((how(WHOLE), how(Area::new(0.0, 0.0, 3840.0, 2160.0))), (Hide::Blur(80, 45), Hide::Blur(80, 45)));
        // But in a small window, they are as large as on the screen.
        assert_eq!(how(Area::new(0.0, 0.0, 480.0, 240.0)), Hide::Blur(20, 10));
    }

    #[test]
    fn e10_lights_come_in_softly_and_do_not_darken_each_other() {
        let one = Item { start: 5 * S, end: 8 * S, ..Item::default() };
        let i = items(vec![one, Item { start: 6 * S, end: 9 * S, dim: 0.3, ..one }]);
        let at = |t: i64| i.lights(t, WHOLE, None);
        assert_eq!(at(5 * S - 1).1, []);
        let (dim, l) = at(5 * S + COMES / 2);
        assert!((dim - 0.3).abs() < 1e-3 && l.len() == 1 && l[0].part == 1.0 && (l[0].edge.1 - 0.46).abs() < 1e-3);
        assert_eq!(at(5 * S + S / 2).0, 0.6);
        // The second one is halfway in.
        let (dim, l) = at(6 * S + COMES / 2);
        assert_eq!((dim, l[0].part), (0.6, 1.0));
        assert!((l[1].part - 0.5).abs() < 1e-3);
        assert_eq!(l[0].area, Area::new(672.0, 405.0, 576.0, 270.0));
        let only = |i: Item, t: i64, mouse| items(vec![i]).lights(t, WHOLE, mouse);
        assert_eq!(only(Item { comes: Comes::AtOnce, ..one }, 5 * S, None).0, 0.6);
        let circle = only(Item { form: Form::Circle, follow: true, ..one }, 6 * S, Some((100.0, 50.0))).1[0];
        assert_eq!((circle.area, circle.corner), (Area::new(-35.0, -85.0, 270.0, 270.0), 135.0));
        let grown = only(Item { comes: Comes::Grow, ..one }, 5 * S + COMES / 2, None).1[0].area;
        assert!((grown.width - 576.0 * 0.7).abs() < 0.1 && (grown.x + grown.width / 2.0 - 960.0).abs() < 0.1);
    }

    #[test]
    fn z5_a_glass_grows_out_of_its_middle_and_follows_the_pointer() {
        let one = Item { start: 5 * S, end: 8 * S, x: 0.25, y: 1.0, kind: Kind::Magnify, comes: Comes::Grow, follow: true, ..Item::default() };
        let at = |i: Item, t: i64, mouse| items(vec![i]).glasses(t, WHOLE, mouse);
        assert_eq!((at(one, 5 * S - 1, None), at(one, 5 * S, None), at(one, 8 * S, None)), (vec![], vec![], vec![]));
        let half = at(one, 5 * S + COMES / 2, None)[0];
        assert!((half.size - 0.21).abs() < 1e-3 && (half.level - 1.5).abs() < 1e-3 && (half.alpha - 0.5).abs() < 1e-3);
        // Without a pointer, it stays at its own spot.
        assert_eq!((half.x, half.y, half.follows), (480.0, 1080.0, false));
        let there = at(one, 6 * S, Some((100.0, 50.0)))[0];
        assert_eq!((there.x, there.y, there.size, there.level, there.alpha, there.follows), (100.0, 50.0, 0.3, 2.0, 1.0, true));
        let fades = at(Item { comes: Comes::Fade, follow: false, ..one }, 5 * S + COMES / 2, Some((100.0, 50.0)))[0];
        assert_eq!((fades.x, fades.size, fades.level), (480.0, 0.3, 2.0));
        assert_eq!(at(Item { comes: Comes::AtOnce, ..one }, 5 * S, None)[0].alpha, 1.0);
        // It is neither a mask nor a highlight.
        let i = items(vec![one]);
        assert_eq!((i.masks(6 * S, WHOLE).len(), i.lights(6 * S, WHOLE, None)), (0, (0.0, vec![])));
    }

    #[test]
    fn e10_cuts_leave_them_at_their_moment() {
        let clip = |a: i64, b: i64, speed| Clip::new(a * S, b * S, speed);
        let cuts = Cuts::new(&[clip(0, 4, 1.0), clip(6, 10, 2.0)], 20 * S);
        let place = |a: i64, b: i64| item_in_video(&Item { start: a * S, end: b * S, ..Item::default() }, &cuts).map(|r| (r.start * 10 / S, r.end * 10 / S));
        assert_eq!([place(1, 3), place(3, 8), place(5, 20)], [Some((10, 30)), Some((30, 50)), Some((40, 60))]);
        assert_eq!([place(4, 6), place(11, 12)], [None, None]);
    }
}

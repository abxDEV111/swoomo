//! Finds the parts worth zooming into. The numbers are first guesses, to be
//! adjusted by watching real recordings.

use crate::{Place, SECOND};

const fn ms(v: i64) -> i64 {
    v * 1_000_000
}

/// Clicks this early only started the recording.
const START: i64 = ms(300);
/// A click this late stopped the recording. Nothing could be shown anyway.
const END: i64 = ms(1000);
/// The click before it, which opened the menu with the stop button.
const MENU: i64 = ms(3000);
/// Longest pause between two clicks of one zoom.
const PAUSE: i64 = ms(3000);
/// Clicks faster than this share a zoom even when they lie far apart. The
/// camera would only rush back and forth.
const RUSH: i64 = ms(1200);
/// The camera leaves this long before the first click, to be there in time.
pub const LEAD: i64 = ms(600);
/// It stays this long after the last one.
pub const HOLD: i64 = ms(1600);
/// With less than this between two zooms, the camera moves over directly.
const APART: i64 = ms(1000);
const LEVEL: f32 = 2.0;
/// Clicks further apart than fits here get zooms of their own.
const WIDE: f32 = 1.5;
const WIDEST: f32 = 1.25;
/// Part of the view kept free on each side of the clicks.
const MARGIN: f32 = 0.1;
/// Without clicks: the pointer rests when it stays within this part of the
/// canvas width for so long, and has moved this far before.
const REST: (f32, i64) = (0.02, ms(700));
const MOVED: f32 = 0.08;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Click {
    pub t: i64,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    pub start: i64,
    pub end: i64,
    /// 2.0 shows half of the width and half of the height.
    pub level: f32,
    /// Where the camera looks first.
    pub x: f32,
    pub y: f32,
    /// Z2. It keeps looking there. Otherwise it follows the pointer.
    pub stay: bool,
    /// Z4. The picture jumps there and back.
    pub at_once: bool,
    /// Its two ends were set by hand, and not found from clicks.
    pub exact: bool,
}

/// The area around some clicks.
#[derive(Clone, Copy)]
struct Bounds {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Bounds {
    fn of(c: &Click) -> Self {
        Self { left: c.x, top: c.y, right: c.x, bottom: c.y }
    }

    fn and(self, c: &Click) -> Self {
        Self { left: self.left.min(c.x), top: self.top.min(c.y), right: self.right.max(c.x), bottom: self.bottom.max(c.y) }
    }

    /// The closest zoom that shows all of it.
    fn level(&self, (w, h): (f32, f32)) -> f32 {
        let free = 1.0 - 2.0 * MARGIN;
        let fit = |canvas: f32, size: f32| canvas * free / size.max(1.0);
        fit(w, self.right - self.left).min(fit(h, self.bottom - self.top))
    }
}

struct Group {
    first: i64,
    last: i64,
    bounds: Bounds,
}

/// Automatic zooms from clicks, in the order of a recording.
pub fn from_clicks(clicks: &[Click], length: i64, canvas: (f32, f32)) -> Vec<Zoom> {
    let mut clicks: Vec<Click> = clicks.iter().copied().filter(|c| c.t >= START && c.t <= length).collect();
    clicks.sort_by_key(|c| c.t);
    if clicks.last().is_some_and(|c| c.t > length - END) {
        // The click that stopped the recording, and the one that opened its
        // menu close by.
        let stop = clicks[clicks.len() - 1];
        clicks.retain(|c| {
            let near = (c.x - stop.x).abs() < canvas.0 * 0.1 && (c.y - stop.y).abs() < canvas.1 * 0.15;
            c.t <= length - END && !(near && c.t > stop.t - MENU)
        });
    }
    let mut groups: Vec<Group> = vec![];
    for c in &clicks {
        if let Some(g) = groups.last_mut() {
            let (pause, wider) = (c.t - g.last, g.bounds.and(c));
            let level = wider.level(canvas);
            if (pause <= PAUSE && level >= WIDE) || (pause < RUSH && level >= WIDEST) {
                (g.last, g.bounds) = (c.t, wider);
                continue;
            }
        }
        groups.push(Group { first: c.t, last: c.t, bounds: Bounds::of(c) });
    }
    to_zooms(&groups, length, canvas)
}

/// Suggested zooms from places where the pointer stops, for recordings
/// without clicks. `path` is in order of time.
pub fn from_rests(path: &[Place], length: i64, canvas: (f32, f32)) -> Vec<Zoom> {
    let near = canvas.0 * REST.0;
    let mut groups: Vec<Group> = vec![];
    // Where the pointer was at the last stop, or at first.
    let Some(mut before) = path.first().map(|p| (p.x, p.y)) else { return vec![] };
    let mut i = 0;
    while i < path.len() {
        let from = path[i];
        let next = path[i..].iter().position(|p| (p.x - from.x).hypot(p.y - from.y) > near).map_or(path.len(), |n| i + n);
        // Positions only come when the pointer moves, so it stays until the next.
        let until = path.get(next).map_or(length, |p| p.t);
        if until - from.t < REST.1 {
            i += 1;
            continue;
        }
        let moved = (from.x - before.0).hypot(from.y - before.1) > canvas.0 * MOVED;
        if moved && from.t >= START && from.t <= length - END {
            // A long stop is not worth staying for.
            let last = until.min(from.t + SECOND);
            groups.push(Group { first: from.t, last, bounds: Bounds::of(&Click { t: from.t, x: from.x, y: from.y }) });
        }
        before = (from.x, from.y);
        i = next;
    }
    to_zooms(&groups, length, canvas)
}

fn to_zooms(groups: &[Group], length: i64, canvas: (f32, f32)) -> Vec<Zoom> {
    let mut zooms: Vec<Zoom> = vec![];
    let mut last = 0;
    for g in groups {
        let b = g.bounds;
        let mut start = (g.first - LEAD).max(0);
        if let Some(z) = zooms.last_mut()
            && start - z.end < APART
        {
            // Move over directly, but not before the last click there.
            start = start.max(last);
            z.end = start;
        }
        zooms.push(Zoom {
            start,
            end: (g.last + HOLD).min(length),
            level: b.level(canvas).clamp(WIDEST, LEVEL),
            x: (b.left + b.right) / 2.0,
            y: (b.top + b.bottom) / 2.0,
            stay: false,
            at_once: false,
            exact: false,
        });
        last = g.last;
    }
    zooms
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: (f32, f32) = (1920.0, 1080.0);

    fn click(t: i64, x: f32, y: f32) -> Click {
        Click { t: ms(t), x, y }
    }

    fn place(t: i64, x: f32, y: f32) -> Place {
        Place { t: ms(t), x, y }
    }

    fn times(z: &[Zoom]) -> Vec<(i64, i64)> {
        z.iter().map(|z| (z.start / 1_000_000, z.end / 1_000_000)).collect()
    }

    #[test]
    fn z1_one_click_gives_one_zoom_that_is_there_in_time() {
        let z = from_clicks(&[click(5000, 400.0, 300.0)], ms(20_000), CANVAS);
        assert_eq!(z, [Zoom { start: ms(4400), end: ms(6600), level: 2.0, x: 400.0, y: 300.0, stay: false, at_once: false, exact: false }]);
        assert_eq!(from_clicks(&[], ms(20_000), CANVAS), []);
    }

    #[test]
    fn z1_clicks_close_together_share_a_zoom() {
        let z = from_clicks(&[click(5000, 400.0, 300.0), click(7500, 600.0, 400.0), click(10_400, 500.0, 350.0)], ms(20_000), CANVAS);
        assert_eq!(times(&z), [(4400, 12_000)]);
        assert_eq!((z[0].x, z[0].y, z[0].level), (500.0, 350.0, 2.0));
        // Wider groups are shown from further away.
        let z = from_clicks(&[click(5000, 400.0, 300.0), click(6000, 1300.0, 300.0)], ms(20_000), CANVAS);
        assert_eq!(z.len(), 1);
        assert!((z[0].level - 1536.0 / 900.0).abs() < 0.001);
    }

    #[test]
    fn z1_clicks_far_apart_get_their_own_zooms_joined_by_a_move() {
        let z = from_clicks(&[click(5000, 200.0, 200.0), click(7000, 1700.0, 900.0)], ms(20_000), CANVAS);
        assert_eq!(times(&z), [(4400, 6400), (6400, 8600)]);
        // Fast clicks far apart: the first one is still shown before moving.
        let z = from_clicks(&[click(5000, 10.0, 10.0), click(5300, 1900.0, 1070.0)], ms(20_000), CANVAS);
        assert_eq!(times(&z), [(4400, 5000), (5000, 6900)]);
        // Enough time between them: the camera goes all the way out.
        let z = from_clicks(&[click(5000, 200.0, 200.0), click(12_000, 300.0, 200.0)], ms(20_000), CANVAS);
        assert_eq!(times(&z), [(4400, 6600), (11_400, 13_600)]);
    }

    #[test]
    fn z1_clicks_that_start_or_stop_the_recording_do_not_count() {
        let menu = [click(200, 900.0, 500.0), click(26_180, 658.0, 357.0), click(28_660, 1651.0, 0.0), click(29_390, 1622.0, 55.0)];
        let z = from_clicks(&menu, ms(29_500), CANVAS);
        assert_eq!(times(&z), [(25_580, 27_780)]);
        // A click elsewhere shortly before stopping counts.
        let z = from_clicks(&[click(27_000, 100.0, 900.0), click(29_390, 1622.0, 55.0)], ms(29_500), CANVAS);
        assert_eq!(z.len(), 1);
    }

    #[test]
    fn z1_zooms_never_overlap_or_leave_the_video() {
        // Many clicks at made-up times and places.
        let mut n = 12345u64;
        let mut next = |most: u64| {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (n >> 33) % most
        };
        for _ in 0..300 {
            let length = ms(next(40_000) as i64);
            let clicks: Vec<_> = (0..next(30)).map(|_| click(next(45_000) as i64, next(1921) as f32, next(1081) as f32)).collect();
            let z = from_clicks(&clicks, length, CANVAS);
            assert!(z.iter().all(|z| z.start >= 0 && z.start <= z.end && z.end <= length && (1.25..=2.0).contains(&z.level)), "{z:?}");
            assert!(z.windows(2).all(|w| w[0].end <= w[1].start), "{z:?}");
        }
    }

    #[test]
    fn z1_without_clicks_the_pointers_stops_are_suggested() {
        // Rests at the start, moves away, stops, moves a little, moves far.
        let mut path = vec![place(0, 100.0, 100.0)];
        path.extend((0..20).map(|i| place(3000 + i * 20, 100.0 + 40.0 * i as f32, 100.0)));
        path.extend([place(6000, 900.0, 105.0), place(9000, 905.0, 100.0)]);
        path.extend((0..20).map(|i| place(12_000 + i * 20, 900.0, 100.0 + 40.0 * i as f32)));
        let z = from_rests(&path, ms(20_000), CANVAS);
        assert_eq!(z.len(), 2, "{z:?}");
        assert!((z[0].x - 860.0).abs() < 40.0 && (z[1].y - 860.0).abs() < 40.0, "{z:?}");
        assert_eq!(from_rests(&[], ms(20_000), CANVAS), []);
    }
}

//! Moves the camera like a weight on a spring: it starts softly, never
//! overshoots and comes to rest.

use crate::{Pointer, STEPS, Zoom, around, steps, time_of};
use serde::{Deserialize, Serialize};

/// Z6. How the camera moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Settles quickly.
    #[default]
    Focused,
    /// Takes its time.
    Smooth,
}

impl Style {
    /// The spring's strength. The damping follows from it, so that the camera
    /// arrives as fast as possible without swinging.
    fn strength(self) -> f32 {
        match self {
            Self::Focused => 170.0,
            Self::Smooth => 80.0,
        }
    }
}

/// The part of the canvas to show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The camera stands still while the pointer is inside this middle part of
/// the view, so small movements do not shake the picture.
const CALM: f32 = 0.5;

/// L3. What there is to look at from some moment on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    pub from: i64,
    /// Everything. It can be larger than the canvas.
    pub all: View,
    /// Width and height of what shows of it without a zoom.
    pub shown: (f32, f32),
}

/// Where the camera can look, in order. Never empty.
#[derive(Debug, Clone, PartialEq)]
pub struct Room(Vec<Reach>);

impl Room {
    /// Only the canvas, all the time.
    pub fn plain((width, height): (f32, f32)) -> Self {
        Self(vec![Reach { from: 0, all: View { x: 0.0, y: 0.0, width, height }, shown: (width, height) }])
    }

    /// The first one also counts for the time before it.
    pub fn new(first: Reach, others: impl IntoIterator<Item = Reach>) -> Self {
        Self(std::iter::once(first).chain(others).collect())
    }

    fn at(&self, t: i64) -> &Reach {
        &self.0[self.0.partition_point(|r| r.from <= t).max(1) - 1]
    }
}

pub struct Camera {
    room: Room,
    /// Zoom level and the middle of the view, for each step.
    path: Vec<[f32; 3]>,
    /// Z4. The steps that nothing leads to, and the exact moments of the jumps.
    jumps: Vec<(usize, i64)>,
}

impl Camera {
    /// `zooms` are in order and do not overlap. Where not everything shows, the
    /// camera also follows the pointer without a zoom.
    pub fn new(zooms: &[Zoom], pointer: &Pointer, style: Style, room: Room, length: i64) -> Self {
        let a = &room.0[0].all;
        let whole = [1.0, a.x + a.width / 2.0, a.y + a.height / 2.0];
        let speed = style.strength().sqrt();
        let step = 1.0 / STEPS as f32;
        let fade = (-speed * step).exp();
        let (mut now, mut moving, mut goal) = (whole, [0.0; 3], whole);
        let (mut current, mut jumps) = (None, vec![]);
        let path = (0..steps(length))
            .map(|s| {
                let t = time_of(s);
                let i = zooms.partition_point(|z| z.start <= t).checked_sub(1).filter(|i| t < zooms[*i].end);
                let mut jump = false;
                if i != current {
                    let before = current.map(|i: usize| &zooms[i]);
                    jump = i.map_or(before.is_some_and(|z| z.at_once), |i| zooms[i].at_once);
                    if jump {
                        jumps.push((s, i.map_or(before.map_or(t, |z| z.end), |i| zooms[i].start)));
                    }
                    current = i;
                    goal = i.map_or([1.0, goal[1], goal[2]], |i| [zooms[i].level.max(1.0), zooms[i].x, zooms[i].y]);
                }
                // On the way there it looks at the zoom's own place. After that,
                // it follows the pointer.
                let follows = i.map(|i| &zooms[i]).is_none_or(|z| !z.stay && (z.at_once || t - z.start > 600_000_000));
                let r = room.at(t);
                let (w, h) = r.shown;
                if let Some((x, y)) = pointer.step(s).filter(|_| follows) {
                    let near = |goal: f32, at: f32, size: f32| goal.clamp(at - size * CALM / 2.0, at + size * CALM / 2.0);
                    (goal[1], goal[2]) = (near(goal[1], x, w / goal[0]), near(goal[2], y, h / goal[0]));
                }
                (goal[1], goal[2]) = (inside(goal[1], w / goal[0], r.all.x, r.all.width), inside(goal[2], h / goal[0], r.all.y, r.all.height));
                // At the start it is already where it belongs.
                if jump || s == 0 && i.is_none() {
                    (now, moving) = (goal, [0.0; 3]);
                }
                // The exact movement of such a spring over one step.
                for k in 0..3 {
                    let away = now[k] - goal[k];
                    let push = moving[k] + speed * away;
                    now[k] = goal[k] + (away + push * step) * fade;
                    moving[k] = (moving[k] - speed * push * step) * fade;
                }
                now
            })
            .collect();
        Self { room, path, jumps }
    }

    /// The middle of what shows, and how many times larger it is.
    pub fn eye(&self, t: i64) -> ((f32, f32), f32) {
        let (a, b, mut part) = around(t, self.path.len());
        if let Ok(j) = self.jumps.binary_search_by_key(&b, |j| j.0) {
            part = if t >= self.jumps[j].1 { 1.0 } else { 0.0 };
        }
        let [level, x, y] = [0, 1, 2].map(|k| self.path[a][k] + (self.path[b][k] - self.path[a][k]) * part);
        // Too close to 1.0 to see: keep the picture perfectly sharp.
        ((x, y), if level < 1.0005 { 1.0 } else { level })
    }

    /// The part that shows. It never reaches past what there is.
    pub fn at(&self, t: i64) -> View {
        let (((x, y), level), r) = (self.eye(t), self.room.at(t));
        let (width, height) = (r.shown.0 / level, r.shown.1 / level);
        let corner = |middle: f32, size: f32, from: f32, all: f32| inside(middle, size, from, all) - size / 2.0;
        View { x: corner(x, width, r.all.x, r.all.width), y: corner(y, height, r.all.y, r.all.height), width, height }
    }
}

/// The nearest middle for which something of this size stays inside.
fn inside(middle: f32, size: f32, from: f32, all: f32) -> f32 {
    let half = size / 2.0;
    middle.clamp(from + half, (from + all - half).max(from + half))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Click, Manner, Place, SECOND, Stretch, from_clicks};

    const CANVAS: (f32, f32) = (1920.0, 1080.0);

    fn hidden() -> Pointer {
        Pointer::new(&[], &[], Manner::default(), 20 * SECOND)
    }

    fn zoom(start: i64, end: i64, x: f32, y: f32) -> Zoom {
        Zoom { start: start * SECOND / 10, end: end * SECOND / 10, level: 2.0, x, y, stay: false, at_once: false, exact: true }
    }

    fn frames(c: &Camera, seconds: i64) -> Vec<View> {
        (0..seconds * 60).map(|i| c.at(i * SECOND / 60)).collect()
    }

    #[test]
    fn z1_the_camera_is_there_when_the_click_lands() {
        let click = Click { t: 5 * SECOND, x: 700.0, y: 500.0 };
        let z = from_clicks(&[click], 20 * SECOND, CANVAS);
        for (style, most) in [(Style::Focused, 1.01), (Style::Smooth, 1.05)] {
            let c = Camera::new(&z, &hidden(), style, Room::plain(CANVAS), 20 * SECOND);
            let v = c.at(click.t);
            assert!(v.width < 960.0 * most, "{style:?} {v:?}");
            assert!((v.x + v.width / 2.0 - 700.0).abs() < 25.0, "{style:?} {v:?}");
            // Before and long after, all of it shows.
            for t in [0, 4 * SECOND, 10 * SECOND] {
                assert_eq!(c.at(t), View { x: 0.0, y: 0.0, width: 1920.0, height: 1080.0 });
            }
        }
    }

    #[test]
    fn z6_it_never_leaves_the_canvas_or_overshoots() {
        // Corners, and moving straight from one to another.
        let z = [zoom(10, 30, 0.0, 0.0), zoom(30, 50, 1920.0, 1080.0), zoom(50, 52, 1920.0, 0.0), zoom(90, 120, 960.0, 540.0)];
        for style in [Style::Focused, Style::Smooth] {
            for v in frames(&Camera::new(&z, &hidden(), style, Room::plain(CANVAS), 15 * SECOND), 15) {
                assert!(v.x >= 0.0 && v.y >= 0.0 && v.x + v.width <= 1920.01 && v.y + v.height <= 1080.01, "{v:?}");
                assert!(v.width >= 959.9 && (v.width / v.height - 16.0 / 9.0).abs() < 0.001, "{v:?}");
            }
        }
    }

    #[test]
    fn z6_movement_is_even() {
        // No jerks: the speed changes little from one frame to the next.
        let z = [zoom(10, 30, 0.0, 0.0), zoom(30, 50, 1920.0, 1080.0)];
        let f = frames(&Camera::new(&z, &hidden(), Style::Focused, Room::plain(CANVAS), 8 * SECOND), 8);
        let most = f.windows(3).map(|w| (w[0].x - 2.0 * w[1].x + w[2].x).abs()).fold(0.0, f32::max);
        assert!(most < 45.0, "{most}");
    }

    /// From one side of the canvas to the other and back, all the time.
    fn restless(seconds: i64) -> Pointer {
        let places = (0..seconds * 60).map(|i| Place { t: i * SECOND / 60, x: 960.0 + 900.0 * (i as f32 / 40.0).sin(), y: 540.0 }).collect();
        Pointer::new(&[Stretch { places, end: seconds * SECOND, speed: 1.0 }], &[], Manner::default(), seconds * SECOND)
    }

    #[test]
    fn z2_a_zoom_that_stays_never_moves_with_the_mouse() {
        let view = |stay: bool| {
            let c = Camera::new(&[Zoom { stay, ..zoom(10, 90, 700.0, 500.0) }], &restless(10), Style::Focused, Room::plain(CANVAS), 10 * SECOND);
            (180..530).map(|i| c.at(i * SECOND / 60)).collect::<Vec<_>>()
        };
        let still = view(true);
        assert!(still.iter().all(|v| (v.x - 220.0).abs() < 0.05 && (v.y - 230.0).abs() < 0.05), "{:?}", still[0]);
        assert!(view(false).iter().any(|v| (v.x - 220.0).abs() > 100.0), "the other kind follows");
    }

    #[test]
    fn z4_at_once_takes_exactly_one_picture() {
        let whole = View { x: 0.0, y: 0.0, width: 1920.0, height: 1080.0 };
        // Its ends lie between two steps, and then right at a picture.
        for (start, end) in [(1_001_000_000, 2_003_333_333), (SECOND, 2 * SECOND)] {
            let z = Zoom { start, end, at_once: true, stay: true, ..zoom(0, 0, 700.0, 500.0) };
            let c = Camera::new(&[z], &hidden(), Style::Smooth, Room::plain(CANVAS), 4 * SECOND);
            for fps in [24, 30, 60, 1000] {
                for i in 0..4 * fps {
                    let t = i * SECOND / fps;
                    let want = if (start..end).contains(&t) { View { x: 220.0, y: 230.0, width: 960.0, height: 540.0 } } else { whole };
                    assert_eq!(c.at(t), want, "{t}");
                }
            }
        }
        // Straight to the next one, and gliding from there to a usual one.
        let z = [zoom(10, 20, 700.0, 500.0), Zoom { at_once: true, ..zoom(20, 30, 1400.0, 800.0) }, zoom(30, 50, 700.0, 500.0)];
        let c = Camera::new(&z, &hidden(), Style::Focused, Room::plain(CANVAS), 6 * SECOND);
        assert!((c.at(2 * SECOND - 1).x - 220.0).abs() < 1.0 && c.at(2 * SECOND).x == 920.0);
        assert!(c.at(3 * SECOND).x > 919.0 && (600.0..919.0).contains(&c.at(3 * SECOND + SECOND / 10).x));
    }

    #[test]
    fn z4_at_once_it_is_already_with_the_pointer() {
        let z = Zoom { at_once: true, ..zoom(10, 40, 0.0, 0.0) };
        let p = restless(6);
        let c = Camera::new(&[z], &p, Style::Focused, Room::plain(CANVAS), 6 * SECOND);
        for i in 60..200 {
            let (t, v) = (i * SECOND / 60, c.at(i * SECOND / 60));
            let (x, _) = p.at(t).unwrap();
            assert!(v.x <= x && x <= v.x + v.width, "{t}: {x} {v:?}");
        }
    }

    #[test]
    fn l3_past_the_canvas_it_always_follows_the_pointer() {
        // An upright part of a wide picture: 1080 of 3413 across.
        let wide = Reach { from: 0, all: View { x: -1166.5, y: 0.0, width: 3413.0, height: 1920.0 }, shown: (1080.0, 1920.0) };
        let across = |i: i64| 540.0 + 1700.0 * (i as f32 / 90.0).sin();
        let places = (0..600).map(|i| Place { t: i * SECOND / 60, x: across(i + 60), y: 300.0 }).collect();
        let p = Pointer::new(&[Stretch { places, end: 10 * SECOND, speed: 1.0 }], &[], Manner::default(), 10 * SECOND);
        let zooms = [Zoom { level: 1.5, stay: true, ..zoom(30, 50, 1500.0, 300.0) }];
        let c = Camera::new(&zooms, &p, Style::Focused, Room::new(wide, []), 10 * SECOND);
        for (i, v) in frames(&c, 10).into_iter().enumerate() {
            assert!(v.x >= -1166.6 && v.x + v.width <= 2246.6 && v.y >= 0.0 && v.y + v.height <= 1920.01, "{i}: {v:?}");
            let (x, _) = p.at(i as i64 * SECOND / 60).unwrap();
            // It needs a moment to catch up, and the zoom stays where it is.
            if !(170..390).contains(&i) {
                assert!(v.width == 1080.0 && v.y == 0.0 && v.x <= x + 1.0 && x <= v.x + v.width + 1.0, "{i}: {x} {v:?}");
            }
        }
        // Right from the start, without gliding there.
        assert!((c.at(0).x - c.at(SECOND / 60).x).abs() < 40.0 && c.at(0).x > 400.0, "{:?}", c.at(0));
        assert!((c.at(48 * SECOND / 10).x - 1140.0).abs() < 0.5, "{:?}", c.at(48 * SECOND / 10));
        // Without a pointer, the middle shows. And later there may be less to see.
        let two = Room::new(wide, [Reach { from: 5 * SECOND, all: View { x: 0.0, y: 0.0, width: 1080.0, height: 1920.0 }, ..wide }]);
        assert_eq!(Camera::new(&[], &hidden(), Style::Smooth, two.clone(), 10 * SECOND).at(3 * SECOND), View { x: 0.0, y: 0.0, width: 1080.0, height: 1920.0 });
        assert_eq!(Camera::new(&[], &p, Style::Smooth, two, 10 * SECOND).at(6 * SECOND), View { x: 0.0, y: 0.0, width: 1080.0, height: 1920.0 });
    }

    #[test]
    fn z1_it_follows_the_pointer_but_ignores_small_movements() {
        let path = |to: f32| {
            let places = (0..600).map(|i| Place { t: i * SECOND / 60, x: 960.0 + (to * (i as f32 / 60.0 - 3.0) / 3.0).clamp(0.0, to), y: 540.0 }).collect();
            Pointer::new(&[Stretch { places, end: 10 * SECOND, speed: 1.0 }], &[], Manner::default(), 10 * SECOND)
        };
        let z = [zoom(10, 90, 960.0, 540.0)];
        let x = |to| Camera::new(&z, &path(to), Style::Focused, Room::plain(CANVAS), 10 * SECOND).at(8 * SECOND).x;
        assert!((x(200.0) - 480.0).abs() < 0.5);
        // The pointer ends up at the edge of the middle part of the view.
        assert!((x(500.0) - 740.0).abs() < 1.0, "{}", x(500.0));
        assert!((x(960.0) - 960.0).abs() < 1.0);
    }
}

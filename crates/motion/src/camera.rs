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

pub struct Camera {
    canvas: (f32, f32),
    /// Zoom level and the middle of the view, for each step.
    path: Vec<[f32; 3]>,
}

impl Camera {
    /// `zooms` are in order and do not overlap.
    pub fn new(zooms: &[Zoom], pointer: &Pointer, style: Style, canvas: (f32, f32), length: i64) -> Self {
        let (w, h) = canvas;
        let whole = [1.0, w / 2.0, h / 2.0];
        let speed = style.strength().sqrt();
        let step = 1.0 / STEPS as f32;
        let fade = (-speed * step).exp();
        let (mut now, mut moving, mut goal) = (whole, [0.0; 3], whole);
        let mut current = None;
        let path = (0..steps(length))
            .map(|s| {
                let t = time_of(s);
                let i = zooms.partition_point(|z| z.start <= t).checked_sub(1).filter(|i| t < zooms[*i].end);
                if i != current {
                    current = i;
                    goal = i.map_or(whole, |i| [zooms[i].level.max(1.0), zooms[i].x, zooms[i].y]);
                }
                if let Some(i) = i {
                    // On the way there it looks at the zoom's own place. After
                    // that, it follows the pointer.
                    let arrived = t - zooms[i].start > 600_000_000;
                    if let Some((x, y)) = pointer.step(s).filter(|_| arrived) {
                        let near = |goal: f32, at: f32, size: f32| goal.clamp(at - size * CALM / 2.0, at + size * CALM / 2.0);
                        (goal[1], goal[2]) = (near(goal[1], x, w / goal[0]), near(goal[2], y, h / goal[0]));
                    }
                    (goal[1], goal[2]) = (inside(goal[1], w, goal[0]), inside(goal[2], h, goal[0]));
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
        Self { canvas, path }
    }

    /// Never shows anything outside the canvas.
    pub fn at(&self, t: i64) -> View {
        let (a, b, part) = around(t, self.path.len());
        let [level, x, y] = [0, 1, 2].map(|k| self.path[a][k] + (self.path[b][k] - self.path[a][k]) * part);
        let (w, h) = self.canvas;
        // Too close to 1.0 to see: keep the picture perfectly sharp.
        if level < 1.0005 {
            return View { x: 0.0, y: 0.0, width: w, height: h };
        }
        let (width, height) = (w / level, h / level);
        let corner = |middle: f32, size: f32, whole: f32| (middle - size / 2.0).clamp(0.0, whole - size);
        View { x: corner(x, width, w), y: corner(y, height, h), width, height }
    }
}

/// The nearest middle for which the view stays on the canvas.
fn inside(middle: f32, size: f32, level: f32) -> f32 {
    let half = size / level / 2.0;
    middle.clamp(half, (size - half).max(half))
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
        Zoom { start: start * SECOND / 10, end: end * SECOND / 10, level: 2.0, x, y, suggested: false }
    }

    fn frames(c: &Camera, seconds: i64) -> Vec<View> {
        (0..seconds * 60).map(|i| c.at(i * SECOND / 60)).collect()
    }

    #[test]
    fn z1_the_camera_is_there_when_the_click_lands() {
        let click = Click { t: 5 * SECOND, x: 700.0, y: 500.0 };
        let z = from_clicks(&[click], 20 * SECOND, CANVAS);
        for (style, most) in [(Style::Focused, 1.01), (Style::Smooth, 1.05)] {
            let c = Camera::new(&z, &hidden(), style, CANVAS, 20 * SECOND);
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
            for v in frames(&Camera::new(&z, &hidden(), style, CANVAS, 15 * SECOND), 15) {
                assert!(v.x >= 0.0 && v.y >= 0.0 && v.x + v.width <= 1920.01 && v.y + v.height <= 1080.01, "{v:?}");
                assert!(v.width >= 959.9 && (v.width / v.height - 16.0 / 9.0).abs() < 0.001, "{v:?}");
            }
        }
    }

    #[test]
    fn z6_movement_is_even() {
        // No jerks: the speed changes little from one frame to the next.
        let z = [zoom(10, 30, 0.0, 0.0), zoom(30, 50, 1920.0, 1080.0)];
        let f = frames(&Camera::new(&z, &hidden(), Style::Focused, CANVAS, 8 * SECOND), 8);
        let most = f.windows(3).map(|w| (w[0].x - 2.0 * w[1].x + w[2].x).abs()).fold(0.0, f32::max);
        assert!(most < 45.0, "{most}");
    }

    #[test]
    fn z1_it_follows_the_pointer_but_ignores_small_movements() {
        let path = |to: f32| {
            let places = (0..600).map(|i| Place { t: i * SECOND / 60, x: 960.0 + (to * (i as f32 / 60.0 - 3.0) / 3.0).clamp(0.0, to), y: 540.0 }).collect();
            Pointer::new(&[Stretch { places, end: 10 * SECOND, speed: 1.0 }], &[], Manner::default(), 10 * SECOND)
        };
        let z = [zoom(10, 90, 960.0, 540.0)];
        let x = |to| Camera::new(&z, &path(to), Style::Focused, CANVAS, 10 * SECOND).at(8 * SECOND).x;
        assert!((x(200.0) - 480.0).abs() < 0.5);
        // The pointer ends up at the edge of the middle part of the view.
        assert!((x(500.0) - 740.0).abs() < 1.0, "{}", x(500.0));
        assert!((x(960.0) - 960.0).abs() < 1.0);
    }
}

//! The recording as a bar with its zooms below. Its two ends can be dragged.

use crate::theme::{ACCENT, BG, DIM, LINE, RAISED, TEXT};
use eframe::egui::{Align2, Color32, CursorIcon, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use swoomo_motion::Zoom;

/// The shortest video that can be left.
pub const LEAST: i64 = 300_000_000;
const RULER: f32 = 18.0;
const CLIP: f32 = 36.0;
const ZOOMS: f32 = 24.0;
const GRIP: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Moved {
    /// Show this moment. The flag is set while the mouse is still down.
    To(i64, bool),
    Start(i64),
    End(i64),
}

pub struct Timeline<'a> {
    pub length: i64,
    pub now: i64,
    pub trim: (i64, i64),
    pub zooms: &'a [Zoom],
    pub clicks: &'a [i64],
}

/// Seconds between two numbers on the ruler.
fn step(seconds: f32, width: f32) -> f32 {
    let steps = [0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0];
    steps.into_iter().find(|s| s / seconds.max(0.1) * width >= 64.0).unwrap_or(7200.0)
}

pub fn clock(ns: i64) -> String {
    let tenths = ns.max(0) / 100_000_000;
    format!("{:02}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

impl Timeline<'_> {
    pub fn show(&self, ui: &mut Ui) -> Option<Moved> {
        let size = vec2(ui.available_width(), RULER + CLIP + 6.0 + ZOOMS);
        let (all, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let line = all.shrink2(vec2(GRIP + 2.0, 0.0));
        let length = self.length.max(1) as f32;
        let x = |t: i64| line.left() + t as f32 / length * line.width();
        let t = |x: f32| (f64::from(((x - line.left()) / line.width()).clamp(0.0, 1.0)) * self.length as f64) as i64;
        let p = ui.painter().clone();

        let seconds = length / 1e9;
        let step = step(seconds, line.width());
        for n in 0..=(seconds / step) as u32 {
            let s = n as f32 * step;
            let at = line.left() + s / seconds * line.width();
            if at + 30.0 > all.right() {
                break;
            }
            p.vline(at, all.top() + 13.0..=all.top() + RULER, Stroke::new(1.0, LINE));
            let text = if step < 1.0 { format!("{}:{:04.1}", s as u32 / 60, s % 60.0) } else { format!("{}:{:02}", s as u32 / 60, s as u32 % 60) };
            p.text(pos2(at + 4.0, all.top()), Align2::LEFT_TOP, text, FontId::proportional(10.5), DIM);
        }

        let clip = Rect::from_min_size(pos2(line.left(), all.top() + RULER), vec2(line.width(), CLIP));
        p.rect_filled(clip, 7.0, RAISED.gamma_multiply(0.7));
        let kept = Rect::from_x_y_ranges(x(self.trim.0)..=x(self.trim.1), clip.y_range());
        p.rect_filled(kept, 7.0, Color32::from_rgb(58, 62, 72));
        for c in self.clicks {
            let on = (self.trim.0..=self.trim.1).contains(c);
            p.circle_filled(pos2(x(*c), clip.center().y), 2.0, if on { TEXT } else { LINE });
        }

        let row = Rect::from_min_size(pos2(line.left(), clip.bottom() + 6.0), vec2(line.width(), ZOOMS));
        p.rect_filled(row, 6.0, RAISED.gamma_multiply(0.45));
        for z in self.zooms {
            let block = Rect::from_x_y_ranges(x(z.start)..=x(z.end), row.y_range()).shrink2(vec2(0.5, 2.0));
            p.rect(block, 5.0, ACCENT.gamma_multiply(0.24), Stroke::new(1.0, ACCENT.gamma_multiply(0.7)), StrokeKind::Inside);
            if block.width() > 34.0 {
                p.text(block.center(), Align2::CENTER_CENTER, format!("{:.1}×", z.level).replace(".0", ""), FontId::proportional(11.5), TEXT);
            }
        }
        if self.zooms.is_empty() {
            p.text(row.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, "No zooms", FontId::proportional(11.5), DIM);
        }
        // What will be cut off, over both rows.
        for cut in [clip.left()..=kept.left(), kept.right()..=clip.right()] {
            let r = Rect::from_x_y_ranges(cut, clip.top()..=row.bottom());
            if r.width() > 0.5 {
                p.rect_filled(r, 6.0, BG.gamma_multiply(0.6));
            }
        }

        let mut moved = None;
        if (response.clicked() || response.dragged())
            && let Some(at) = response.interact_pointer_pos()
        {
            moved = Some(Moved::To(t(at.x), response.dragged()));
        }
        if response.drag_stopped() {
            moved = Some(Moved::To(self.now, false));
        }
        // After the bar, so the ends get the mouse first.
        for (name, at, side) in [("Start", kept.left(), -1.0), ("End", kept.right(), 1.0)] {
            let grip = Rect::from_center_size(pos2(at + side * GRIP / 2.0, clip.center().y), vec2(GRIP, CLIP));
            let r = ui.interact(grip.expand2(vec2(4.0, 2.0)), ui.scope_id().with(name), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            let color = if r.hovered() || r.dragged() { ACCENT } else { ACCENT.gamma_multiply(0.8) };
            p.rect_filled(grip, 4.0, color);
            p.vline(grip.center().x, grip.center().y - 6.0..=grip.center().y + 6.0, Stroke::new(1.5, BG));
            r.widget_info(|| eframe::egui::WidgetInfo::labeled(eframe::egui::Role::Slider, true, name));
            if r.dragged()
                && let Some(at) = r.interact_pointer_pos()
            {
                // The edge follows the middle of the grip.
                let to = t(at.x - side * GRIP / 2.0);
                moved = Some(if side < 0.0 { Moved::Start(to.clamp(0, (self.trim.1 - LEAST).max(0))) } else { Moved::End(to.clamp((self.trim.0 + LEAST).min(self.length), self.length)) });
            }
        }
        let head = x(self.now);
        p.vline(head, all.top() + 6.0..=row.bottom(), Stroke::new(2.0, Color32::WHITE));
        p.circle_filled(pos2(head, all.top() + 7.0), 5.0, Color32::WHITE);
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ruler_stays_readable() {
        for seconds in [0.4, 7.0, 95.0, 1800.0, 20_000.0] {
            let s = step(seconds, 900.0);
            assert!(s / seconds * 900.0 >= 64.0, "{seconds}");
            assert!(seconds / s < 15.0, "{seconds}");
        }
        assert_eq!(clock(83_450_000_000), "01:23.4");
        assert_eq!(clock(-5), "00:00.0");
    }
}

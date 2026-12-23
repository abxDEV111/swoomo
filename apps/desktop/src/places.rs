//! For tests. With SWOOMO_PLACES set to a file, the names and places of all
//! controls are always written there. So a script can find a button by its name,
//! as a person does, and not by a place that changes with every new design.
//!
//! Each line has the left, top, width and height in pixels, then `on`, `off` or
//! `-`, then `ready` or `grey`, then the name, then what it is, such as `Button`
//! or `Label`. The last ones are the left, top, width and height of the part that
//! a click can reach, or `-` if there is none: it is a text, it is grey, it is
//! scrolled away, or something lies in front. Tabs are between them.
//!
//! That is the main window, counted from its own corner. A second file with
//! `.screen` at its end has all open windows, counted from the screen's corner.
//! Its last word is not the free part, but the window's title, or `root` for the
//! main one, which comes first.
//!
//! The bar can open the editor, so its two files have `.bar` before that.

use eframe::egui::{Context, FullOutput, Plugin, Rect, Ui, Vec2, ViewportId, pos2};
use std::fmt::Write;
use std::path::{Path, PathBuf};

struct Window {
    id: ViewportId,
    /// On the screen, in pixels.
    corner: Vec2,
    lines: Vec<String>,
}

struct Places {
    file: PathBuf,
    windows: Vec<Window>,
    /// The one that is being drawn.
    now: usize,
    /// What the two files have now.
    last: [String; 2],
}

/// What is left of a control where it scrolls: both its sides are still there, or
/// its top and its bottom. egui does not say which place belongs to which control.
/// So if nothing of a control is left, but something as high as it lies inside, such
/// as a grip, this takes that one.
fn reached(all: Rect, free: &[Rect]) -> Option<Rect> {
    let same = |a: f32, b: f32| (a - b).abs() < 0.6;
    let part = |r: &&Rect| {
        let sides = same(r.left(), all.left()) && same(r.right(), all.right());
        let ends = same(r.top(), all.top()) && same(r.bottom(), all.bottom());
        all.expand(0.6).contains_rect(**r) && (sides || ends)
    };
    free.iter().filter(part).max_by(|a, b| a.area().total_cmp(&b.area())).copied()
}

impl Plugin for Places {
    fn debug_name(&self) -> &'static str {
        "places"
    }

    fn setup(&mut self, ctx: &Context) {
        // This is what a screen reader gets as well.
        ctx.enable_accesskit();
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let (id, k) = (ui.ctx().viewport_id(), ui.ctx().pixels_per_point());
        let corner = ui.input(|i| i.viewport().inner_rect.map_or(Vec2::ZERO, |r| r.min.to_vec2() * k));
        self.now = self.windows.iter().position(|w| w.id == id).unwrap_or_else(|| {
            // The main one ends after the others, but it comes first.
            let at = if id == ViewportId::ROOT { 0 } else { self.windows.len() };
            self.windows.insert(at, Window { id, corner, lines: vec![] });
            at
        });
        self.windows[self.now].corner = corner;
    }

    fn output_hook(&mut self, ctx: &Context, out: &mut FullOutput) {
        let (Some(tree), Some(window)) = (&out.platform_output.accesskit_update, self.windows.get_mut(self.now)) else { return };
        let k = f64::from(out.pixels_per_point);
        let main = window.id == ViewportId::ROOT;
        let free = if main { ctx.interactive_rects_last_pass() } else { vec![] };
        let mut own = String::new();
        window.lines.clear();
        for (_, n) in &tree.nodes {
            let (Some(name), Some(b)) = (n.label().or(n.value()), n.bounds()) else { continue };
            let on = n.toggled().map_or("-", |t| if format!("{t:?}") == "True" { "on" } else { "off" });
            let ready = if n.is_disabled() { "grey" } else { "ready" };
            let rest = format!("{:.0}\t{:.0}\t{on}\t{ready}\t{}\t{:?}", (b.x1 - b.x0) * k, (b.y1 - b.y0) * k, name.replace(['\n', '\t'], " "), n.role());
            let (x, y) = (b.x0 * k + f64::from(window.corner.x), b.y0 * k + f64::from(window.corner.y));
            window.lines.push(format!("{x:.0}\t{y:.0}\t{rest}"));
            let _ = write!(own, "{:.0}\t{:.0}\t{rest}", b.x0 * k, b.y0 * k);
            let _ = match reached(Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32)), &free) {
                Some(r) => writeln!(own, "\t{:.0} {:.0} {:.0} {:.0}", f64::from(r.left()) * k, f64::from(r.top()) * k, f64::from(r.width()) * k, f64::from(r.height()) * k),
                None => writeln!(own, "\t-"),
            };
        }
        // The others are drawn inside of its turn.
        if main {
            self.windows.retain(|w| w.id == ViewportId::ROOT || out.viewport_output.contains_key(&w.id));
            let mut all = String::new();
            for w in &self.windows {
                let title = out.viewport_output.get(&w.id).and_then(|v| v.builder.title.as_deref()).filter(|_| w.id != ViewportId::ROOT);
                for l in &w.lines {
                    let _ = writeln!(all, "{l}\t{}", title.unwrap_or("root"));
                }
            }
            save(&self.file, own, &mut self.last[0]);
            save(&with(&self.file, ".screen"), all, &mut self.last[1]);
        }
    }
}

fn save(file: &Path, text: String, last: &mut String) {
    if text == *last {
        return;
    }
    // Nobody ever reads half of it.
    let new = with(file, ".new");
    if std::fs::write(&new, &text).and_then(|()| std::fs::rename(&new, file)).is_ok() {
        *last = text;
    }
}

fn with(file: &Path, end: &str) -> PathBuf {
    let mut name = file.to_owned().into_os_string();
    name.push(end);
    name.into()
}

/// In the editor.
pub fn watch(ctx: &Context) {
    start(ctx, "");
}

/// In the bar.
pub fn watch_bar(ctx: &Context) {
    start(ctx, ".bar");
}

fn start(ctx: &Context, end: &str) {
    if let Some(file) = std::env::var_os("SWOOMO_PLACES") {
        ctx.add_plugin(Places { file: with(Path::new(&file), end), windows: vec![], now: 0, last: Default::default() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u4_the_part_that_a_click_reaches() {
        let r = |x0, y0, x1, y1| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
        let free = [r(0.0, 48.0, 100.0, 60.0), r(10.0, 100.0, 50.0, 120.0), r(20.0, 104.0, 30.0, 110.0)];
        // The upper half is scrolled away.
        assert_eq!(reached(r(0.0, 30.0, 100.0, 60.0), &free), Some(free[0]));
        assert_eq!(reached(r(10.0, 100.0, 50.0, 120.0), &free), Some(free[1]));
        // All of it is, and only something else lies there.
        assert_eq!(reached(r(0.0, 98.0, 100.0, 122.0), &free), None);
    }
}

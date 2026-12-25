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
//! U5. A third file, with `.cut`, has every text of all windows that nobody can
//! read as a whole, one in each line: what is wrong, the text, and what is in its
//! way. `dots`: it ends with them. `edge`: something cuts it off at the side.
//! `behind`: something small covers a part of it. `out`: it is wider than its button.
//! `over`: it lies on another text. A fourth file, with `.texts`, has every text
//! that is there, to find the ones that stay English.
//!
//! U1. A fifth one, with `.focus`, has the name of what has the focus.
//!
//! The bar can open the editor, so its files have `.bar` before that, and those of
//! the window with all projects have `.projects`.

use eframe::egui::accesskit::{NodeId, Role};
use eframe::egui::{Context, FullOutput, LayerId, Plugin, Rect, Shape, Ui, Vec2, ViewportId, pos2};
use std::collections::HashSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};

struct Window {
    id: ViewportId,
    /// On the screen, in pixels.
    corner: Vec2,
    lines: Vec<String>,
    /// U5.
    cut: Vec<String>,
    texts: Vec<String>,
}

struct Places {
    file: PathBuf,
    windows: Vec<Window>,
    /// The one that is being drawn.
    now: usize,
    /// What a dialog or a menu covers in it, also if it is only a corner.
    covered: HashSet<NodeId>,
    /// What the files have now.
    last: [String; 5],
}

/// U5. A text as it was drawn.
struct Drawn {
    text: String,
    letters: Rect,
    /// The part of the window where it could be drawn.
    clip: Rect,
    dots: bool,
    /// Something lies on a part of it, such as a dialog.
    behind: bool,
    /// Something small does, such as a field with a number.
    covered: bool,
}

impl Drawn {
    fn seen(&self) -> Rect {
        self.letters.intersect(self.clip)
    }

    fn cut(&self) -> bool {
        self.letters.left() < self.clip.left() - 1.0 || self.letters.right() > self.clip.right() + 1.0
    }
}

/// Finds all texts, from the lowest to the highest. What something covers is gone.
fn texts(shape: &Shape, clip: Rect, all: &mut Vec<Drawn>) {
    match shape {
        Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, clip, all)),
        Shape::Rect(r) if r.fill.is_opaque() => {
            let r = r.rect.intersect(clip);
            all.retain(|t| !r.contains_rect(t.seen()));
            for t in all.iter_mut().filter(|t| r.intersects(t.seen().shrink(1.0))) {
                // Not what lies on the dialog.
                t.covered |= !t.behind && r.height() < 40.0;
                t.behind = true;
            }
        }
        Shape::Text(t) if t.angle == 0.0 && t.opacity_factor > 0.0 => {
            let new = Drawn { text: t.galley.text().into(), letters: t.galley.mesh_bounds.translate(t.pos.to_vec2()), clip, dots: t.galley.elided, behind: false, covered: false };
            if new.seen().is_positive() {
                all.push(new);
            }
        }
        _ => {}
    }
}

/// What nobody can read. `controls` are the places of all buttons.
fn unread(all: &[Drawn], controls: &[(Rect, String)]) -> Vec<String> {
    let mut found = vec![];
    for (i, t) in all.iter().enumerate() {
        let mut add = |what: &str, other: &str| found.push([what, &t.text, other].map(|t| t.replace(['\n', '\t'], " ")).join("\t"));
        // The white line may lie on the times of the ruler.
        let covered = t.covered && t.text.contains(char::is_alphabetic);
        for (what, wrong) in [("dots", t.dots), ("edge", t.cut()), ("behind", covered)] {
            if wrong {
                add(what, "");
            }
        }
        if t.behind {
            continue;
        }
        // It lies in the middle of a button, or starts at its left. What is scrolled
        // away lies nowhere.
        let points = [t.seen().center(), t.seen().left_center()];
        let around = controls.iter().filter(|(r, _)| points.iter().any(|p| r.contains(*p))).min_by(|a, b| a.0.area().total_cmp(&b.0.area()));
        if let Some((r, name)) = around.filter(|(r, _)| t.seen().left() < r.left() - 1.0 || t.seen().right() > r.right() + 1.0) {
            add("out", &format!("{name} ({:.0} in {:.0})", t.letters.width(), r.width()));
        }
        for other in all[..i].iter().filter(|o| !o.behind && o.seen().shrink(1.0).intersects(t.seen().shrink(1.0))) {
            add("over", &other.text);
        }
    }
    found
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
            self.windows.insert(at, Window { id, corner, lines: vec![], cut: vec![], texts: vec![] });
            at
        });
        self.windows[self.now].corner = corner;
        // Afterwards, egui would only answer for the main window.
        let all: Vec<_> = ui.ctx().viewport(|v| v.this_pass.widgets.layers().flat_map(|(l, all)| all.iter().map(|w| (w.id.accesskit_id(), *l, w.rect))).collect());
        let hidden = |l: LayerId, r: Rect| {
            // The corners themselves are round.
            let r = r.shrink(4.0);
            [r.left_top(), r.right_top(), r.center(), r.left_bottom(), r.right_bottom()].iter().any(|p| ui.ctx().layer_id_at(*p) != Some(l))
        };
        self.covered = all.into_iter().filter(|(_, l, r)| hidden(*l, *r)).map(|a| a.0).collect();
    }

    fn output_hook(&mut self, ctx: &Context, out: &mut FullOutput) {
        let (Some(tree), Some(window)) = (&out.platform_output.accesskit_update, self.windows.get_mut(self.now)) else { return };
        let k = f64::from(out.pixels_per_point);
        let main = window.id == ViewportId::ROOT;
        let free = if main { ctx.interactive_rects_last_pass() } else { vec![] };
        let mut own = String::new();
        let mut controls = vec![];
        window.lines.clear();
        for (id, n) in &tree.nodes {
            let (Some(name), Some(b)) = (n.label().or(n.value()), n.bounds()) else { continue };
            let on = n.toggled().map_or("-", |t| if format!("{t:?}") == "True" { "on" } else { "off" });
            let ready = if n.is_disabled() { "grey" } else { "ready" };
            let rest = format!("{:.0}\t{:.0}\t{on}\t{ready}\t{}\t{:?}", (b.x1 - b.x0) * k, (b.y1 - b.y0) * k, name.replace(['\n', '\t'], " "), n.role());
            let (x, y) = (b.x0 * k + f64::from(window.corner.x), b.y0 * k + f64::from(window.corner.y));
            window.lines.push(format!("{x:.0}\t{y:.0}\t{rest}"));
            let _ = write!(own, "{:.0}\t{:.0}\t{rest}", b.x0 * k, b.y0 * k);
            let whole = Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32));
            let found = reached(whole, &free);
            // Not the ones behind a dialog or a menu, and not the places that are as
            // large as a part of the picture.
            let button = matches!(n.role(), Role::Button | Role::Link | Role::TextInput | Role::CheckBox | Role::RadioButton | Role::ComboBox | Role::SpinButton);
            let low = whole.height() < 60.0;
            if button && low && !self.covered.contains(id) && (found.is_some_and(|f| f.area() > whole.area() * 0.9) || !main) {
                controls.push((whole, name.to_owned()));
            }
            let _ = match found {
                Some(r) => writeln!(own, "\t{:.0} {:.0} {:.0} {:.0}", f64::from(r.left()) * k, f64::from(r.top()) * k, f64::from(r.width()) * k, f64::from(r.height()) * k),
                None => writeln!(own, "\t-"),
            };
        }
        let mut drawn = vec![];
        for s in &out.shapes {
            texts(&s.shape, s.clip_rect, &mut drawn);
        }
        window.cut = unread(&drawn, &controls);
        window.texts = drawn.iter().map(|t| t.text.replace(['\n', '\t'], " ")).collect();
        // The others are drawn inside of its turn.
        if main {
            self.windows.retain(|w| w.id == ViewportId::ROOT || out.viewport_output.contains_key(&w.id));
            let (mut all, mut cut, mut texts) = (String::new(), String::new(), String::new());
            for w in &self.windows {
                let title = out.viewport_output.get(&w.id).and_then(|v| v.builder.title.as_deref()).filter(|_| w.id != ViewportId::ROOT);
                for l in &w.lines {
                    let _ = writeln!(all, "{l}\t{}", title.unwrap_or("root"));
                }
                for l in &w.cut {
                    let _ = writeln!(cut, "{l}\t{}", title.unwrap_or("root"));
                }
                for l in &w.texts {
                    let _ = writeln!(texts, "{l}");
                }
            }
            save(&with(&self.file, ".cut"), cut, &mut self.last[2]);
            save(&with(&self.file, ".texts"), texts, &mut self.last[3]);
            save(&with(&self.file, ".screen"), all, &mut self.last[1]);
            let focus = tree.nodes.iter().find(|n| n.0 == tree.focus).and_then(|n| n.1.label().or(n.1.value())).unwrap_or_default();
            save(&with(&self.file, ".focus"), format!("{focus}\n"), &mut self.last[4]);
            save(&self.file, own, &mut self.last[0]);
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

/// U8. In the window with all projects.
pub fn watch_projects(ctx: &Context) {
    start(ctx, ".projects");
}

fn start(ctx: &Context, end: &str) {
    if let Some(file) = std::env::var_os("SWOOMO_PLACES") {
        ctx.add_plugin(Places { file: with(Path::new(&file), end), windows: vec![], now: 0, covered: HashSet::new(), last: Default::default() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u5_it_finds_every_text_that_nobody_can_read() {
        use eframe::egui::{Align2, Color32, FontId, Painter};
        let place = |x: f32, y: f32, width: f32| Rect::from_min_size(pos2(x, y), Vec2::new(width, 20.0));
        let mut out = Context::default().run_ui(Default::default(), |ui| {
            let put = |p: &Painter, y: f32, text: &str| p.text(pos2(10.0, y), Align2::LEFT_TOP, text, FontId::proportional(14.0), Color32::WHITE);
            let p = ui.painter();
            put(p, 0.0, "all of it can be read");
            put(p, 30.0, "below");
            put(p, 33.0, "above");
            put(p, 60.0, "gone");
            p.rect_filled(place(0.0, 60.0, 200.0), 0.0, Color32::BLACK);
            put(p, 60.0, "in front");
            put(p, 90.0, "with something on it");
            p.rect_filled(place(60.0, 90.0, 20.0), 0.0, Color32::BLACK);
            put(p, 120.0, "behind a dialog");
            p.rect_filled(place(60.0, 120.0, 90.0).with_max_y(170.0), 0.0, Color32::BLACK);
            put(&p.with_clip_rect(place(10.0, 180.0, 30.0)), 180.0, "cut off at its end");
            put(p, 210.0, "too long for its button");
            put(p, 240.0, "short");
            let mut long = eframe::egui::text::LayoutJob::simple_singleline("it ends with dots".into(), FontId::proportional(14.0), Color32::WHITE);
            long.wrap = eframe::egui::text::TextWrapping::truncate_at_width(50.0);
            p.galley(pos2(10.0, 270.0), p.layout_job(long), Color32::WHITE);
        });
        out.textures_delta.clear();
        let mut drawn = vec![];
        for s in &out.shapes {
            texts(&s.shape, s.clip_rect, &mut drawn);
        }
        let found = unread(&drawn, &[(place(8.0, 208.0, 60.0), "Button".into()), (place(8.0, 238.0, 60.0), "Other".into())]);
        let found: Vec<_> = found.iter().map(|f| f.split(" (").next().unwrap()).collect();
        assert_eq!(found, ["over\tabove\tbelow", "behind\twith something on it\t", "edge\tcut off at its end\t", "out\ttoo long for its button\tButton", "dots\tit ends with dots\t"]);
    }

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

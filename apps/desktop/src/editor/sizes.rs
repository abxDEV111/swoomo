//! L3. The list to choose the video's shape from. Each one is a small outline in
//! its own shape, with its name and its ratio below: first the plain ones, then
//! by where the video goes.

use crate::icons::{Icon, icon};
use crate::theme::{colors, dim, focus_ring, medium, named, segments, strong};
use crate::words::editor as w;
use eframe::egui::{self, Align, FontId, Layout, Popup, PopupCloseBehavior, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use swoomo_project::Edit;

type Ratio = (u32, u32);

/// In rows of three. The recording's own shape comes before them.
const PLAIN: [Ratio; 11] = [(21, 9), (2, 1), (16, 9), (3, 2), (4, 3), (5, 4), (1, 1), (4, 5), (3, 4), (2, 3), (9, 16)];
const IN_A_ROW: usize = 3;
const WIDTH: f32 = 284.0;
/// The largest outline.
const MOST: Vec2 = vec2(76.0, 84.0);
/// The names of these are the same in every language.
const TWITTER: &str = "Twitter";
const YOUTUBE: &str = "YouTube";
const INSTAGRAM: &str = "Instagram";

/// One in the list.
struct Size {
    name: String,
    /// None is the shape of the recording.
    ratio: Option<Ratio>,
    /// Which one it is for `Edit::shape_for`. The plain ones have none.
    key: Option<&'static str>,
}

struct Place {
    name: &'static str,
    icon: Icon,
    sizes: Vec<Size>,
}

fn say((a, b): Ratio) -> String {
    format!("{a}:{b}")
}

/// By where the video goes. The icons are our own and say what goes there.
fn places() -> [Place; 3] {
    let all = |sizes: &[(&'static str, &str, Ratio)]| sizes.iter().map(|(k, n, r)| Size { name: (*n).into(), ratio: Some(*r), key: Some(*k) }).collect();
    [
        Place { name: TWITTER, icon: Icon::Bubble, sizes: all(&[("twitter-tweet", w().tweet, (16, 9)), ("twitter-cover", w().cover_photo, (3, 1))]) },
        Place { name: YOUTUBE, icon: Icon::Clip, sizes: all(&[("youtube-banner", w().banner, (16, 9)), ("youtube-thumbnail", w().thumbnail, (16, 9)), ("youtube-video", w().row_video, (16, 9))]) },
        Place { name: INSTAGRAM, icon: Icon::Picture, sizes: all(&[("instagram-post", w().post, (1, 1)), ("instagram-portrait", w().portrait, (4, 5)), ("instagram-story", w().story, (9, 16))]) },
    ]
}

/// The ones that stand for no place, and first the recording's own.
fn plain() -> Vec<Size> {
    let first = Size { name: w().original_size.into(), ratio: None, key: None };
    std::iter::once(first).chain(PLAIN.iter().map(|r| Size { name: say(*r), ratio: Some(*r), key: None })).collect()
}

/// What tells one of them from all others.
type Which = (Option<Ratio>, Option<&'static str>);

/// The one that is chosen. Several have the same shape, but only one was clicked.
fn chosen(edit: &Edit) -> Which {
    let Some(shape) = edit.shape else { return (None, None) };
    let of_places: Vec<Size> = places().into_iter().flat_map(|p| p.sizes).filter(|s| s.ratio == Some(shape)).collect();
    let clicked = of_places.iter().find(|s| s.key == edit.shape_for.as_deref()).and_then(|s| s.key);
    // Nobody knows which one it was, but some shapes only stand there.
    let only = || of_places.first().filter(|_| !PLAIN.contains(&shape)).and_then(|s| s.key);
    (Some(shape), clicked.or_else(only))
}

/// The largest box of this shape in there.
fn outline(shape: f32, most: Vec2) -> Vec2 {
    let size = if shape > most.x / most.y { vec2(most.x, most.x / shape) } else { vec2(most.y * shape, most.y) };
    size.max(Vec2::splat(6.0))
}

/// A row of outlines. `own` is the recording's shape. Returns what was clicked.
fn row(ui: &mut Ui, sizes: &[Size], sign: Option<(Icon, &str)>, own: f32, now: Which) -> Option<Which> {
    let shape = |s: &Size| outline(s.ratio.map_or(own, |r| r.0 as f32 / r.1 as f32), MOST);
    let high = sizes.iter().map(|s| shape(s).y).fold(0.0, f32::max);
    let lines = if sign.is_some() { 2.0 } else { 1.0 };
    let (all, id) = ui.allocate_exact_size(vec2(ui.available_width(), high + 8.0 + 16.0 * lines), Sense::hover());
    let (one, mut hit) = (all.width() / IN_A_ROW as f32, None);
    for (i, s) in sizes.iter().enumerate() {
        let place = Rect::from_min_size(all.min + vec2(i as f32 * one, 0.0), vec2(one, all.height()));
        let r = ui.interact(place, id.id.with(i), Sense::click());
        let on = (s.ratio, s.key) == now;
        let c = colors();
        let body = Rect::from_center_size(pos2(place.center().x, place.top() + high / 2.0), shape(s));
        let edge = if on || r.has_focus() { Stroke::new(2.0, c.accent) } else { Stroke::new(1.0, if r.hovered() { c.dim } else { c.track }) };
        ui.painter().rect(body, 8.0f32.min(body.height() / 3.0), if on { c.lit } else { c.under(&r) }, edge, StrokeKind::Inside);
        let (ink, small) = (if on { c.on_lit } else { c.dim }, FontId::proportional(11.5));
        if let Some((i, _)) = sign {
            icon(ui.painter(), i, body.center(), 16.0f32.min(body.height() - 6.0), ink);
        }
        let ratio = s.ratio.map(say);
        let texts = match (&ratio, sign) {
            (Some(r), Some(_)) => vec![(s.name.as_str(), medium(12.0), if on { c.on_lit } else { c.text }), (r.as_str(), small, c.dim)],
            _ => vec![(s.name.as_str(), medium(12.0), ink)],
        };
        for (n, (text, font, color)) in texts.into_iter().enumerate() {
            let g = crate::theme::cut_off(ui, text, font, color, one - 6.0);
            ui.painter().galley(pos2(place.center().x - g.size().x / 2.0, all.top() + high + 8.0 + 16.0 * n as f32), g, color);
        }
        let name = match (sign, &ratio) {
            (Some((_, where_to)), Some(r)) => format!("{where_to}: {}, {r}", s.name),
            _ => s.name.clone(),
        };
        named(&r, &name, Some(on));
        if r.clicked() {
            hit = Some((s.ratio, s.key));
        }
    }
    hit
}

/// The whole list. `own` is the recording's shape, and `fills` whether the video
/// has another one, so that there is something to choose about the rest. `import`
/// is whether another program made it.
fn list(ui: &mut Ui, edit: &mut Edit, own: f32, import: bool) {
    let line = |ui: &mut Ui| {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, colors().line));
    };
    let mut hit = None;
    if edit.shape.is_some_and(|(a, b)| !(0.99..1.01).contains(&(a as f32 / b as f32 / own))) {
        segments(ui, &mut edit.fill, &[(false, w().show_everything), (true, w().fill_picture)]);
        ui.label(dim(match (edit.fill, import) {
            (false, _) => w().show_all_hint,
            (true, false) => w().fill_hint,
            (true, true) => w().fill_hint_own,
        }));
        line(ui);
    }
    let now = chosen(edit);
    for sizes in plain().chunks(IN_A_ROW) {
        hit = row(ui, sizes, None, own, now).or(hit);
    }
    for p in places() {
        line(ui);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
            icon(ui.painter(), p.icon, r.center(), 19.0, colors().text);
            ui.label(egui::RichText::new(p.name).font(strong(14.0)));
        });
        hit = row(ui, &p.sizes, Some((p.icon, p.name)), own, now).or(hit);
    }
    if let Some((shape, key)) = hit {
        (edit.shape, edit.shape_for) = (shape, key.map(Into::into));
        // The list lies over the picture, and that is what one wants to see now.
        ui.close();
    }
}

/// What stands on the button.
fn text(edit: &Edit) -> String {
    edit.shape.map_or_else(|| w().original_size.into(), say)
}

/// Beside the text: the outline, and the sign that a list opens.
const AROUND: f32 = 58.0;

/// How wide the button is.
pub fn width(ui: &Ui, edit: &Edit) -> f32 {
    ui.painter().layout_no_wrap(text(edit), medium(12.5), colors().text).size().x + AROUND
}

/// The button, and the list below it. `own` is the recording's shape, and `import`
/// whether another program made it.
pub fn button(ui: &mut Ui, edit: &mut Edit, own: f32, import: bool) -> Response {
    let c = colors();
    let g = ui.painter().layout_no_wrap(text(edit), medium(12.5), c.text);
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + AROUND, 32.0), Sense::hover());
    // A name of its own. Things beside it come and go, such as the progress of the
    // small copy, and the open list would close with them.
    let r = ui.interact(rect, ui.scope_id().with("video size"), Sense::click());
    if r.hovered() || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&r)) {
        ui.painter().rect_filled(rect, 9.0, c.hover);
    }
    let ink = if ui.is_enabled() { c.text } else { c.dim };
    let shape = edit.shape.map_or(own, |(a, b)| a as f32 / b as f32);
    let body = Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), outline(shape, Vec2::splat(16.0)));
    ui.painter().rect_stroke(body, 2.5, Stroke::new(1.5, if edit.shape.is_some() { c.accent } else { ink }), StrokeKind::Inside);
    ui.painter().galley(rect.left_center() + vec2(33.0, -g.size().y / 2.0), g, ink);
    icon(ui.painter(), Icon::Down, rect.right_center() - vec2(13.0, 0.0), 14.0, c.dim);
    named(&r, w().video_size, None);
    focus_ring(ui, &r, 9);
    let r = r.on_hover_text(w().video_size_hint);
    let room = (ui.ctx().content_rect().bottom() - rect.bottom() - 44.0).max(160.0);
    // As high as the window allows, so that all sizes can be seen at once.
    Popup::menu(&r).gap(6.0).layout(Layout::top_down(Align::Min)).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(WIDTH + 12.0);
        ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
            ui.set_width(WIDTH);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 8)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 11.0;
                list(ui, edit, own, import);
            });
        });
    });
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l3_every_size_in_the_list_can_be_a_video() {
        let all = PLAIN.into_iter().chain(places().into_iter().flat_map(|p| p.sizes).filter_map(|s| s.ratio));
        for (a, b) in all {
            assert!(Edit::SHAPES.contains(&(a as f32 / b as f32)), "{a}:{b}");
            let o = outline(a as f32 / b as f32, MOST);
            assert!(o.x <= MOST.x + 0.01 && o.y <= MOST.y + 0.01 && (o.x / o.y - a as f32 / b as f32).abs() < 0.01, "{o:?}");
        }
        assert_eq!((PLAIN.len() + 1) % IN_A_ROW, 0, "no holes");
    }

    #[test]
    fn l3_only_the_one_that_was_clicked_is_chosen() {
        let all = || plain().into_iter().chain(places().into_iter().flat_map(|p| p.sizes)).map(|s| (s.ratio, s.key));
        for (shape, key) in all() {
            let edit = Edit { shape, shape_for: key.map(Into::into), ..Edit::default() };
            assert_eq!(all().filter(|w| *w == chosen(&edit)).collect::<Vec<_>>(), [(shape, key)]);
        }
        // From before, or from a later version: the plain one, if there is one.
        for (shape, key, want) in [((16, 9), None, None), ((16, 9), Some("tiktok"), None), ((3, 1), None, Some("twitter-cover")), ((9, 16), Some("youtube-banner"), None)] {
            let edit = Edit { shape: Some(shape), shape_for: key.map(Into::into), ..Edit::default() };
            assert_eq!(chosen(&edit), (Some(shape), want), "{shape:?} {key:?}");
        }
    }
}

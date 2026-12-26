//! E18, E19. Texts and shapes in the editor: how they are called, the settings
//! of one, and moving it in the picture.

use super::crop::zone;
use super::panel::{Ask, Panel, swatches, tiles};
use crate::icons::{Icon, icon};
use crate::theme::{PERCENT, PIXELS, button, choice, colors, cut_off, dim, fitted, focus_ring, heading, named, number, pulled, segments_called, slider, snaps, strong, switch, taken};
use crate::words::editor as w;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{self, Color32, CursorIcon, FontId, Popup, PopupCloseBehavior, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2};
use swoomo_export::{Held, Notes};
use swoomo_project::{Color, Motion, Note, NoteKind, TextStyle};

/// White and black first: most texts have one of them.
const COLORS: [Color; 7] = [[255, 255, 255], [28, 29, 37], Note::ACCENT, [255, 201, 63], [71, 200, 120], [75, 140, 247], [167, 139, 250]];

const STYLES: [TextStyle; 4] = [TextStyle::Label, TextStyle::Plain, TextStyle::Accent, TextStyle::Title];

/// The shapes that can be added with one click.
pub const SHAPES: [NoteKind; 5] = [NoteKind::Arrow, NoteKind::Line, NoteKind::Box, NoteKind::Circle, NoteKind::Number];

pub fn kind(k: NoteKind) -> (Icon, &'static str) {
    match k {
        NoteKind::Text => (Icon::Text, w().text),
        NoteKind::Arrow => (Icon::Arrow, w().arrow),
        NoteKind::Line => (Icon::Line, w().line),
        NoteKind::Box => (Icon::Box, w().form_box),
        NoteKind::Circle => (Icon::Circle, w().circle),
        NoteKind::Number => (Icon::Step, w().step),
        NoteKind::Picture => (Icon::Picture, w().picture),
        NoteKind::Drawing => (Icon::Pen, w().drawing),
    }
}

/// What stands on its bar: the words of a text, or what it is.
pub fn look(n: &Note) -> (Icon, String) {
    let (icon, name) = kind(n.kind);
    let words = || n.words.split_whitespace().take(12).collect::<Vec<_>>().join(" ");
    let name = match n.kind {
        NoteKind::Text => Some(words()).filter(|t| !t.is_empty()).unwrap_or_else(|| name.into()),
        NoteKind::Number => (w().step_number)(n.number),
        _ => name.into(),
    };
    (icon, name)
}

/// A new one for the middle of what shows. `level` is how much larger the
/// recorded picture is, or None while that is not there, and `canvas` the size of
/// the video.
pub fn new(kind: NoteKind, level: Option<f32>, looks_at: (f32, f32), shape: (f32, f32), canvas: (f32, f32), others: &[Note]) -> Note {
    let moves = level.is_some();
    let field = if moves { shape } else { canvas };
    let mut n = Note { moves, ..Note::new(kind, field.0 / field.1) };
    if let Some(level) = level {
        (n.x, n.y) = looks_at;
        scale(&mut n, 1.0 / level.max(1.0));
    }
    if kind == NoteKind::Text {
        n.words = w().new_text.into();
    }
    // Steps count on, and look like the ones before.
    if let Some(last) = others.iter().filter(|o| kind == NoteKind::Number && o.kind == kind).max_by_key(|o| o.number) {
        (n.number, n.color) = ((last.number + 1).min(999), last.color);
        if last.moves == moves {
            n.size = last.size;
        }
    }
    // Not right on top of another one, or nobody would see that there are two.
    while others.iter().any(|o| (o.x - n.x).abs() < 0.01 && (o.y - n.y).abs() < 0.01) && n.x < 0.95 && n.y < 0.95 {
        (n.x, n.y) = (n.x + 0.03, n.y + 0.04);
    }
    n
}

/// Everything about its size, also how thick its lines are.
fn scale(n: &mut Note, by: f32) {
    (n.width, n.height) = (n.width * by, n.height * by);
    lines(n, by);
}

fn lines(n: &mut Note, by: f32) {
    let within = |v: f32, r: std::ops::RangeInclusive<f32>| (v * by).clamp(*r.start(), *r.end());
    n.size = within(n.size, Note::SIZE);
    n.line = within(n.line, Note::LINE);
    n.corners = within(n.corners, Note::CORNERS);
}

/// From the recorded picture to the video or back, without a jump.
pub fn change_field(n: &mut Note, held: Option<&Held>) {
    n.moves = !n.moves;
    let Some(h) = held else { return };
    let a = h.whole;
    if n.moves {
        (n.x, n.y, n.width, n.height) = ((n.x - a.x) / a.width, (n.y - a.y) / a.height, n.width / a.width, n.height / a.height);
        lines(n, 1.0 / h.level);
    } else {
        (n.x, n.y, n.width, n.height) = (a.x + n.x * a.width, a.y + n.y * a.height, n.width * a.width, n.height * a.height);
        lines(n, h.level);
    }
}

/// What the settings of one need to know.
pub struct About<'a> {
    pub notes: &'a Notes,
    pub held: Option<&'a Held>,
    /// The mouse draws right now.
    pub drawing: bool,
}

pub fn settings(ui: &mut Ui, panel: &mut Panel, n: &mut Note, about: &About) -> Option<Ask> {
    let mut ask = None;
    match n.kind {
        NoteKind::Text => {
            text(ui, panel, n, about.notes);
            if n.width > 0.0 && button(ui, w().one_line).clicked() {
                n.width = 0.0;
            }
        }
        NoteKind::Number => {
            count(ui, &mut n.number);
            slider(ui, w().size, &mut n.size, Note::SIZE, PIXELS, None);
        }
        NoteKind::Picture => {
            if !about.notes.has_picture(n) {
                warn(ui, w().picture_missing);
            }
            let mut size = n.width;
            slider(ui, w().size, &mut size, 0.02..=1.5, PERCENT, None);
            if size != n.width {
                (n.height, n.width) = (n.height * size / n.width, size);
            }
            slider(ui, w().corners, &mut n.corners, Note::CORNERS, PIXELS, None);
        }
        NoteKind::Arrow | NoteKind::Line | NoteKind::Box | NoteKind::Circle | NoteKind::Drawing => {
            slider(ui, w().thickness, &mut n.line, Note::LINE, PIXELS, None);
            if n.kind.is_line() {
                slider(ui, w().bend, &mut n.bend, Note::BEND, PERCENT, None);
            } else if n.kind != NoteKind::Drawing {
                slider(ui, w().inside, &mut n.fill, 0.0..=1.0, PERCENT, None);
                if n.kind == NoteKind::Box {
                    slider(ui, w().corners, &mut n.corners, Note::CORNERS, PIXELS, None);
                }
            } else if button(ui, if about.drawing { w().done_drawing } else { w().draw_more }).clicked() {
                ask = Some(Ask::Draw(!about.drawing));
            }
        }
    }
    if n.kind != NoteKind::Picture {
        colour(ui, n);
    }
    ways(ui, n);
    let mut moves = n.moves;
    if switch(ui, &mut moves, w().moves) {
        change_field(n, about.held);
    }
    if !n.moves {
        ui.label(dim(w().stays_hint));
    }
    ask
}

pub fn colour(ui: &mut Ui, n: &mut Note) {
    heading(ui, w().colour);
    swatches(ui, &mut n.color, &COLORS, w().note_colour);
}

/// How it comes in, and how it goes out.
pub fn ways(ui: &mut Ui, n: &mut Note) {
    // Both rows have the same names, so each says which one it is.
    let ways = [(Motion::Fade, w().fade), (Motion::Slide, w().slide), (Motion::Pop, w().pop)];
    let mut comes = ways.to_vec();
    if n.kind == NoteKind::Text {
        comes.push((Motion::Typed, w().typed));
    }
    comes.push((Motion::None, w().no_motion));
    heading(ui, w().comes_in);
    segments_called(ui, &mut n.comes, &comes, |how| (w().motion_say)(w().comes_in, how));
    heading(ui, w().goes_out);
    segments_called(ui, &mut n.goes, &[ways[0], ways[1], ways[2], (Motion::None, w().no_motion)], |how| (w().motion_say)(w().goes_out, how));
}

fn warn(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(colors().yellow)).wrap());
}

fn count(ui: &mut Ui, n: &mut u32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let name = cut_off(ui, w().number, FontId::proportional(12.5), colors().text, r.width() - 56.0);
    ui.painter().galley(r.left_center() - vec2(0.0, name.size().y / 2.0), name, colors().text);
    let field = r.with_min_x(r.right() - 48.0).shrink2(vec2(0.0, 1.0));
    let mut v = *n as f32;
    let middle = egui::Layout::centered_and_justified(egui::Direction::LeftToRight);
    ui.scope_builder(UiBuilder::new().max_rect(field).layout(middle), |ui| {
        number(ui, field.size(), &mut v, 0.0..=999.0, PIXELS, None).widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, w().number));
    });
    *n = v.round() as u32;
}

/// The words of a text, and how they look.
pub fn text(ui: &mut Ui, panel: &mut Panel, n: &mut Note, notes: &Notes) {
    let id = ui.scope_id().with("words");
    let field = TextEdit::multiline(&mut n.words).id(id).hint_text(w().new_text).char_limit(Note::WORDS).desired_rows(2).desired_width(f32::INFINITY).margin(vec2(10.0, 8.0));
    let r = ui.add(field);
    r.widget_info(|| egui::WidgetInfo { label: Some(w().text_field.into()), ..egui::WidgetInfo::text_edit(true, &n.words, &n.words, w().new_text) });
    if std::mem::take(&mut panel.writing) {
        r.request_focus();
        let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(n.words.chars().count()))));
        state.store(ui.ctx(), id);
    }
    // Asking must not hold up the window while a picture is drawn.
    let lost = ui.scope_id().with("lost");
    match notes.is_lost_now(n) {
        Some(v) => drop(ui.data_mut(|d| d.insert_temp(lost, v))),
        None => ui.ctx().request_repaint_after(std::time::Duration::from_millis(60)),
    }
    if ui.data(|d| d.get_temp::<bool>(lost)).unwrap_or(false) {
        warn(ui, w().letters_missing);
    }
    tiles(ui, STYLES.len(), 4, 54.0, |ui, i, r, b| style(ui, STYLES[i], r, &b, n));
    font(ui, panel, n, notes);
    slider(ui, w().size, &mut n.size, Note::SIZE, PIXELS, None);
}

/// One of the ready styles, with an example.
fn style(ui: &Ui, s: TextStyle, r: Rect, b: &Response, n: &mut Note) {
    let (name, on) = (match s {
        TextStyle::Label => w().style_label,
        TextStyle::Plain => w().style_plain,
        TextStyle::Accent => w().style_accent,
        TextStyle::Title => w().style_title,
    }, n.style == s);
    let (p, c) = (ui.painter(), colors());
    p.rect_filled(r, 9.0, c.under(b));
    if on || b.has_focus() {
        p.rect_stroke(r, 9.0, Stroke::new(if on { 2.0 } else { 1.0 }, c.accent), StrokeKind::Inside);
    }
    let of = |c: Color| Color32::from_rgb(c[0], c[1], c[2]);
    let middle = pos2(r.center().x, r.top() + 20.0);
    let (ink, field) = match s {
        TextStyle::Label => (of([255; 3]), Some((of([28, 29, 37]), 5.0))),
        TextStyle::Accent => (of([255; 3]), Some((of(Note::ACCENT), 11.0))),
        TextStyle::Plain | TextStyle::Title => (c.text, None),
    };
    if let Some((color, corner)) = field {
        // On a dark ground, the dark one needs a line around it.
        p.rect(Rect::from_center_size(middle, vec2(38.0, 22.0)), corner, color, Stroke::new(1.0, Color32::from_rgba_unmultiplied(127, 130, 150, 90)), StrokeKind::Outside);
    }
    p.text(middle, egui::Align2::CENTER_CENTER, "Aa", strong(if s == TextStyle::Title { 20.0 } else { 14.0 }), ink);
    let color = if on { c.text } else { c.dim };
    let g = fitted(ui, name, &[11.5, 11.0, 10.5, 10.0].map(FontId::proportional), color, r.width() - 6.0);
    p.galley(pos2(r.center().x - g.size().x / 2.0, r.bottom() - 11.0 - g.size().y / 2.0), g, color);
    named(b, &(w().style_say)(name), Some(on));
    if b.clicked() && !on {
        // Another colour that someone chose stays.
        if n.color == n.style.color() {
            n.color = s.color();
        }
        n.style = s;
    }
}

/// The font: our own first, then all of the computer.
fn font(ui: &mut Ui, panel: &mut Panel, n: &mut Note, notes: &Notes) {
    let name = if n.font.is_empty() { w().usual_font } else { &n.font };
    let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    ui.painter().rect(r, 9.0, if b.hovered() { colors().hover } else { colors().field }, Stroke::new(1.0, colors().line), StrokeKind::Inside);
    let g = cut_off(ui, name, FontId::proportional(12.5), colors().text, r.width() - 44.0);
    ui.painter().galley(pos2(r.left() + 11.0, r.center().y - g.size().y / 2.0), g, colors().text);
    icon(ui.painter(), Icon::Down, pos2(r.right() - 16.0, r.center().y), 14.0, colors().dim);
    named(&b, &(w().font_say)(name), None);
    focus_ring(ui, &b, 9);
    if b.clicked() {
        panel.wanted_font.clear();
    }
    let width = r.width();
    Popup::menu(&b).gap(4.0).width(width).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(width - 12.0);
        let field = ui.add(TextEdit::singleline(&mut panel.wanted_font).hint_text(w().find_font).desired_width(f32::INFINITY).margin(vec2(9.0, 7.0)));
        field.widget_info(|| egui::WidgetInfo { label: Some(w().find_font.into()), ..egui::WidgetInfo::text_edit(true, &panel.wanted_font, &panel.wanted_font, w().find_font) });
        if b.clicked() {
            field.request_focus();
        }
        let Some(all) = notes.fonts() else {
            ui.label(dim(w().fonts_wait));
            return ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        };
        let wanted = panel.wanted_font.trim().to_lowercase();
        let ours = wanted.is_empty() || w().usual_font.to_lowercase().contains(&wanted);
        let found: Vec<&str> = ours.then_some("").into_iter().chain(all.iter().map(String::as_str).filter(|f| f.to_lowercase().contains(&wanted))).collect();
        if found.is_empty() {
            return drop(ui.label(dim(w().no_such_font)));
        }
        ui.spacing_mut().item_spacing.y = 1.0;
        // Hundreds of names: only those that show are made.
        ScrollArea::vertical().id_salt("fonts").max_height(240.0).show_rows(ui, 30.0, found.len(), |ui, rows| {
            for f in &found[rows] {
                if choice(ui, if f.is_empty() { w().usual_font } else { f }, n.font == **f).clicked() {
                    n.font = (*f).into();
                    ui.close();
                }
            }
        });
    });
    if !notes.knows(&n.font) {
        warn(ui, &(w().font_missing)(&n.font));
    }
}

/// Where the picture stands in the window.
pub struct On<'a> {
    pub place: Rect,
    pub held: Option<&'a Held>,
    /// The size of the video.
    pub canvas: (f32, f32),
}

impl On<'_> {
    /// What its place counts in, on the screen. None if that is not there now.
    pub fn field(&self, moves: bool) -> Option<Rect> {
        if !moves {
            return Some(self.place);
        }
        let a = self.held?.whole;
        Some(Rect::from_min_size(self.place.min + vec2(a.x, a.y) * self.place.size(), vec2(a.width, a.height) * self.place.size()))
    }

    /// Points on the screen for each one of its sizes.
    pub fn scale(&self, moves: bool) -> f32 {
        self.place.width() / self.canvas.0 * if moves { self.held.map_or(1.0, |h| h.level) } else { 1.0 }
    }

    /// A place on the screen, in parts of its field. The middle always stays in
    /// the video.
    fn set_middle(&self, n: &mut Note, field: Rect, at: Pos2) {
        let at = (at.clamp(self.place.min, self.place.max) - field.min) / field.size();
        (n.x, n.y) = (at.x, at.y);
    }
}

fn middle(n: &Note, field: Rect) -> Pos2 {
    field.min + vec2(n.x, n.y) * field.size()
}

fn size(n: &Note, field: Rect) -> Vec2 {
    vec2(n.width, n.height) * field.size()
}

/// The start, the end and the middle of an arrow or a line.
fn ends(n: &Note, field: Rect) -> [Pos2; 3] {
    let (c, d) = (middle(n, field), size(n, field));
    [c - d / 2.0, c + d / 2.0, c + vec2(d.y, -d.x) * n.bend]
}

/// What it looks like as lines on the screen, if one can click between them.
fn outline(n: &Note, field: Rect) -> Option<Vec<Vec<Pos2>>> {
    let (c, half) = (middle(n, field), size(n, field) / 2.0);
    Some(match n.kind {
        NoteKind::Arrow | NoteKind::Line => {
            let [a, b, m] = ends(n, field);
            let bend = c + (m - c) * 2.0;
            vec![(0..=16).map(|i| { let t = i as f32 / 16.0; a.lerp(bend, t).lerp(bend.lerp(b, t), t) }).collect()]
        }
        NoteKind::Box if n.fill == 0.0 => vec![[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(x, y)| c + vec2(x, y) * half).to_vec()],
        NoteKind::Circle if n.fill == 0.0 => vec![(0..=32).map(|i| c + Vec2::angled(i as f32 / 16.0 * std::f32::consts::PI) * half).collect()],
        NoteKind::Drawing => n.strokes.iter().map(|s| s.iter().map(|p| c + (vec2(p.0, p.1) * 2.0 - Vec2::splat(1.0)) * half).collect()).collect(),
        _ => return None,
    })
}

/// Whether the mouse is on it. `drawn` is the box around it.
fn is_on(n: &Note, on: &On, drawn: Rect, p: Pos2) -> bool {
    let Some(field) = on.field(n.moves) else { return false };
    let Some(lines) = outline(n, field) else { return drawn.contains(p) };
    let reach = (n.line * on.scale(n.moves) / 2.0 + 4.0).max(9.0);
    let far = |a: Pos2, b: Pos2| {
        let (d, long) = (b - a, (b - a).length_sq());
        p.distance(if long > 0.0 { a + d * ((p - a).dot(d) / long).clamp(0.0, 1.0) } else { a })
    };
    lines.iter().any(|l| if l.len() == 1 { l[0].distance(p) < reach } else { l.windows(2).any(|t| far(t[0], t[1]) < reach) })
}

/// The one under the mouse that lies on top. `drawn` tells where each one stands.
pub fn at(all: &[Note], drawn: &[(usize, Rect)], on: &On, p: Pos2) -> Option<usize> {
    let hit = drawn.iter().filter(|(i, r)| all.get(*i).is_some_and(|n| is_on(n, on, *r, p)));
    hit.max_by_key(|(i, _)| (!all[*i].moves, *i)).map(|h| h.0)
}

fn handle(ui: &Ui, zone: Rect, id: impl std::hash::Hash + std::fmt::Debug, look: CursorIcon, name: &'static str) -> Response {
    let r = ui.interact(zone, ui.scope_id().with(id), Sense::drag()).on_hover_cursor(look);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, name));
    r
}

fn square(ui: &Ui, at: Pos2) {
    ui.painter().rect(Rect::from_center_size(at, vec2(9.0, 9.0)), 2.0, Color32::WHITE, Stroke::new(1.5, colors().accent), StrokeKind::Outside);
}

/// The frame around the chosen one, with all that can be pulled. `drawn` is
/// where the picture shows it. True after a double click.
pub fn over(ui: &mut Ui, on: &On, n: &mut Note, drawn: Rect) -> bool {
    let Some(field) = on.field(n.moves) else { return false };
    let mut ui = ui.new_child(UiBuilder::new().max_rect(on.place).id_salt("note"));
    // A handle right at the edge of the picture can still be seen.
    ui.set_clip_rect(on.place.expand(6.0).intersect(ui.clip_rect()));
    // Letters decide how large a text is. All others say it themselves.
    let own = matches!(n.kind, NoteKind::Text | NoteKind::Number);
    let around = |n: &Note| if own || n.kind.is_line() { drawn } else { Rect::from_center_size(middle(n, field), size(n, field)) };
    let now = around(n);

    // First the inside, so that the handles get the mouse before it.
    let body = ui.interact(now.expand(4.0), ui.scope_id().with("body"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Move);
    named(&body, w().note_frame, None);
    if let Some(p) = pulled(&body, middle(n, field)) {
        on.set_middle(n, field, p);
    }

    if n.kind.is_line() {
        line_handles(&ui, on, n, field);
    } else {
        box_handles(&ui, on, n, field, now, own);
        ui.painter().rect_stroke(around(n), 0.0, Stroke::new(1.5, colors().accent), StrokeKind::Middle);
        for s in SIDES.into_iter().filter(|s| shows(n.kind, *s)) {
            square(&ui, corner(around(n), s));
        }
    }
    body.double_clicked()
}

/// Both ends, and the bend between them.
fn line_handles(ui: &Ui, on: &On, n: &mut Note, field: Rect) {
    let [a, b, m] = ends(n, field);
    let around = |at: Pos2| Rect::from_center_size(at, vec2(22.0, 22.0));
    // The bend first: on a short line, the ends matter more.
    let r = handle(ui, around(m), "bend", CursorIcon::Grab, w().note_bend);
    let easy = snaps(ui.ctx());
    if let Some(p) = pulled(&r, m) {
        let d = b - a;
        let up = vec2(d.y, -d.x);
        let bend = (p - a.lerp(b, 0.5)).dot(up) / up.length_sq().max(1.0);
        // Straight is easy to find again.
        n.bend = if easy && bend.abs() < 0.02 { 0.0 } else { bend.clamp(*Note::BEND.start(), *Note::BEND.end()) };
    }
    for (k, (at, still, name)) in [(a, b, w().note_from), (b, a, w().note_to)].into_iter().enumerate() {
        let r = handle(ui, around(at), ("end", k), CursorIcon::Crosshair, name);
        let Some(p) = pulled(&r, at) else { continue };
        let mut to = p.clamp(on.place.min, on.place.max) - still;
        if ui.input(|i| i.modifiers.shift) {
            // Level, upright or halfway between.
            const EIGHTH: f32 = std::f32::consts::FRAC_PI_4;
            let straight = Vec2::angled((to.angle() / EIGHTH).round() * EIGHTH);
            to = straight * to.dot(straight);
        }
        if to.length() < 6.0 {
            continue;
        }
        let d = if k == 0 { -to } else { to } / field.size();
        (n.width, n.height) = (d.x, d.y);
        on.set_middle(n, field, still + to / 2.0);
    }
    let [a, b, m] = ends(n, field);
    square(ui, a);
    square(ui, b);
    ui.painter().circle(m, 5.0, Color32::WHITE, Stroke::new(1.5, colors().accent));
}

const SIDES: [(i8, i8); 8] = [(0, -1), (0, 1), (-1, 0), (1, 0), (-1, -1), (1, 1), (1, -1), (-1, 1)];

/// Corners change the size of a text, and its sides where the lines break.
fn shows(kind: NoteKind, (x, y): (i8, i8)) -> bool {
    match kind {
        NoteKind::Text => x != 0,
        NoteKind::Number | NoteKind::Picture => x != 0 && y != 0,
        _ => true,
    }
}

fn corner(r: Rect, (x, y): (i8, i8)) -> Pos2 {
    r.center() + r.size() / 2.0 * vec2(x.into(), y.into())
}

fn box_handles(ui: &Ui, on: &On, n: &mut Note, field: Rect, now: Rect, own: bool) {
    let kind = n.kind;
    for side in SIDES.into_iter().filter(|s| shows(kind, *s)) {
        let is_corner = side.0 != 0 && side.1 != 0;
        let look = match side {
            (0, _) => CursorIcon::ResizeVertical,
            (_, 0) => CursorIcon::ResizeHorizontal,
            (a, b) if a == b => CursorIcon::ResizeNwSe,
            _ => CursorIcon::ResizeNeSw,
        };
        let at = corner(now, side);
        let r = handle(ui, zone(now, side), side, look, if is_corner { w().note_corner } else { w().note_side });
        let id = r.id.with("start");
        if taken(&r) {
            ui.data_mut(|d| d.insert_temp(id, (n.clone(), now)));
        }
        let Some(p) = pulled(&r, at) else { continue };
        // Everything counts from how it was at the start, so nothing adds up.
        let Some((was, old)) = ui.data(|d| d.get_temp::<(Note, Rect)>(id)) else { continue };
        let dir = vec2(side.0.into(), side.1.into());
        if own && is_corner {
            let c = old.center();
            let half = corner(old, side) - c;
            let by = ((p - c).dot(half) / half.length_sq().max(1.0)).max(0.0);
            n.size = (was.size * by).clamp(*Note::SIZE.start(), *Note::SIZE.end()).round();
            n.width = was.width * n.size / was.size;
        } else if own {
            // The other side stays.
            let still = corner(old, (-side.0, 0));
            let least = n.size * on.scale(n.moves) * 2.5;
            let wide = ((p.x - still.x) * dir.x).max(least);
            n.width = wide / field.width();
            on.set_middle(n, field, pos2(still.x + dir.x * wide / 2.0, old.center().y));
        } else {
            let still = corner(old, (-side.0, -side.1));
            let least = Vec2::splat(12.0).max(field.size() * Note::SMALLEST);
            let pull = (p - still) * dir;
            let mut to = vec2(if side.0 == 0 { old.width() } else { pull.x.max(least.x) }, if side.1 == 0 { old.height() } else { pull.y.max(least.y) });
            if is_corner && (n.kind == NoteKind::Picture || ui.input(|i| i.modifiers.shift)) {
                let by = (to.x / old.width()).max(to.y / old.height()).max(least.x / old.width()).max(least.y / old.height());
                to = old.size() * by;
            }
            (n.width, n.height) = (to.x / field.width(), to.y / field.height());
            on.set_middle(n, field, still + to / 2.0 * dir);
        }
    }
}

/// E19. Free drawing with the mouse.
#[derive(Default)]
pub struct Pen {
    /// The line that is being drawn, on the screen.
    line: Vec<Pos2>,
    /// The one before, until the picture shows it.
    old: Option<(Vec<Pos2>, std::time::Instant)>,
}

impl Pen {
    /// A finished line. Until then it is drawn here, right under the mouse.
    pub fn over(&mut self, ui: &mut Ui, on: &On, color: Color, thick: f32) -> Option<Vec<Pos2>> {
        let r = ui.interact(on.place, ui.scope_id().with("pen"), Sense::drag()).on_hover_cursor(CursorIcon::Crosshair);
        named(&r, w().free_drawing, Some(true));
        if r.drag_started() {
            self.line = ui.input(|i| i.pointer.press_origin()).into_iter().collect();
        }
        if r.dragged() || r.drag_stopped() {
            // Several places can come at once, and a round line needs them all.
            let new: Vec<Pos2> = ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::PointerMoved(p) = e { Some(*p) } else { None }).collect());
            for p in new.into_iter().map(|p| p.clamp(on.place.min, on.place.max)) {
                if self.line.last().is_none_or(|l| l.distance(p) > 2.0) {
                    self.line.push(p);
                }
            }
        }
        let stroke = Stroke::new(thick * on.place.width() / on.canvas.0, Color32::from_rgb(color[0], color[1], color[2]));
        let p = ui.painter().with_clip_rect(on.place);
        if self.old.as_ref().is_some_and(|o| o.1.elapsed().as_millis() > 150) {
            self.old = None;
        }
        for line in self.old.iter().map(|o| &o.0).chain([&self.line]) {
            p.line(line.clone(), stroke);
            for end in line.first().into_iter().chain(line.last()) {
                p.circle_filled(*end, stroke.width / 2.0, stroke.color);
            }
        }
        crate::theme::advice(&p, on.place, w().draw_hint);
        if !r.drag_stopped() || self.line.is_empty() {
            return None;
        }
        let done = std::mem::take(&mut self.line);
        self.old = Some((done.clone(), std::time::Instant::now()));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(160));
        Some(done)
    }
}

/// Adds a line to a drawing. Its place grows with it.
pub fn add_line(n: &mut Note, line: &[Pos2], field: Rect) {
    let (corner, size) = (vec2(n.x - n.width / 2.0, n.y - n.height / 2.0), vec2(n.width, n.height));
    let mut all: Vec<Vec<Vec2>> = n.strokes.iter().map(|s| s.iter().map(|p| corner + vec2(p.0, p.1) * size).collect()).collect();
    all.push(line.iter().map(|p| (*p - field.min) / field.size()).collect());
    let (least, most) = all.iter().flatten().fold((Vec2::INFINITY, -Vec2::INFINITY), |(a, b), p| (a.min(*p), b.max(*p)));
    let (middle, size) = ((least + most) / 2.0, (most - least).max(Vec2::splat(Note::SMALLEST)));
    (n.x, n.y, n.width, n.height) = (middle.x, middle.y, size.x, size.y);
    let part = |p: &Vec2| { let p = (*p - middle) / size + Vec2::splat(0.5); (p.x.clamp(0.0, 1.0), p.y.clamp(0.0, 1.0)) };
    n.strokes = all.iter().map(|s| s.iter().map(part).collect()).collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_render::Area;

    const PLACE: Rect = Rect { min: pos2(100.0, 50.0), max: pos2(1060.0, 590.0) };

    fn held() -> Held {
        Held { whole: Area::new(-0.5, -0.25, 1.8, 1.8), level: 2.0, close: 1.0, mouse: None }
    }

    fn near(a: Pos2, b: Pos2) -> bool {
        a.distance(b) < 0.05
    }

    #[test]
    fn e18_nothing_jumps_when_it_moves_with_the_picture_or_not() {
        let h = held();
        let on = On { place: PLACE, held: Some(&h), canvas: (1920.0, 1080.0) };
        let show = |n: &Note| { let f = on.field(n.moves).unwrap(); (middle(n, f), size(n, f), n.size * on.scale(n.moves), n.line * on.scale(n.moves)) };
        for kind in [NoteKind::Text, NoteKind::Arrow, NoteKind::Box, NoteKind::Picture] {
            let mut n = Note { x: 0.4, y: 0.3, ..Note::new(kind, 16.0 / 9.0) };
            let (first, before) = (n.clone(), show(&n));
            change_field(&mut n, Some(&h));
            let after = show(&n);
            assert!(!n.moves && near(before.0, after.0) && (before.1 - after.1).length() < 0.05 && (before.2 - after.2).abs() < 0.01 && (before.3 - after.3).abs() < 0.01, "{before:?} {after:?}");
            change_field(&mut n, Some(&h));
            assert!(n.moves && (n.x - first.x).abs() < 1e-5 && (n.size - first.size).abs() < 1e-3 && (n.width - first.width).abs() < 1e-5);
        }
    }

    #[test]
    fn e19_a_new_one_is_in_the_middle_and_steps_count_on() {
        let one = |kind, level, others: &[Note]| new(kind, level, (0.6, 0.4), (1920.0, 1080.0), (1080.0, 1080.0), others);
        let a = one(NoteKind::Number, Some(2.0), &[]);
        assert_eq!((a.number, a.x, a.y, a.size, a.moves), (1, 0.6, 0.4, 24.0, true), "half as large, because the zoom doubles it");
        let b = one(NoteKind::Number, Some(2.0), &[Note { color: [1, 2, 3], number: 7, size: 60.0, ..a.clone() }, a.clone()]);
        assert_eq!((b.number, b.color, b.size), (8, [1, 2, 3], 60.0));
        assert!(b.x > a.x && b.y > a.y, "beside the others");
        let c = one(NoteKind::Circle, None, &[]);
        assert_eq!((c.moves, c.x, c.width, c.height), (false, 0.5, 0.25, 0.25), "round in the shape of the video");
    }

    #[test]
    fn e19_lines_are_only_hit_where_they_are() {
        let on = On { place: PLACE, held: None, canvas: (1920.0, 1080.0) };
        let still = |kind| Note { moves: false, ..Note::new(kind, 16.0 / 9.0) };
        let all = [still(NoteKind::Box), still(NoteKind::Arrow), Note { x: 0.1, y: 0.1, fill: 0.5, ..still(NoteKind::Box) }];
        let drawn: Vec<(usize, Rect)> = all.iter().enumerate().map(|(i, n)| (i, Rect::from_center_size(middle(n, PLACE), size(n, PLACE).abs()).expand(4.0))).collect();
        let hit = |p| at(&all, &drawn, &on, p);
        let [a, b, m] = ends(&all[1], PLACE);
        assert_eq!([hit(a), hit(b), hit(m)], [Some(1); 3], "also where it bends");
        // The box around it is empty in the middle.
        let left = pos2(PLACE.center().x - 0.125 * PLACE.width(), PLACE.center().y);
        assert_eq!([hit(left), hit(left + vec2(20.0, 0.0)), hit(left - vec2(20.0, 0.0))], [Some(0), None, None]);
        assert_eq!(hit(middle(&all[2], PLACE)), Some(2), "but not if it has a colour inside");
    }

    #[test]
    fn e19_a_drawing_grows_and_its_old_lines_stay() {
        let mut n = Note { strokes: vec![], ..Note::new(NoteKind::Drawing, 1.0) };
        let lines = [vec![pos2(300.0, 200.0), pos2(400.0, 300.0)], vec![pos2(900.0, 100.0)], vec![pos2(200.0, 400.0), pos2(210.0, 400.0), pos2(800.0, 500.0)]];
        for l in &lines {
            add_line(&mut n, l, PLACE);
        }
        let shown = outline(&n, PLACE).unwrap();
        assert_eq!(shown.iter().map(Vec::len).collect::<Vec<_>>(), [2, 1, 3]);
        assert!(shown.iter().flatten().zip(lines.iter().flatten()).all(|(a, b)| near(*a, *b)), "{shown:?}");
        // A straight line still has a place that can be grabbed.
        let mut n = Note { strokes: vec![], ..Note::new(NoteKind::Drawing, 1.0) };
        add_line(&mut n, &[pos2(300.0, 200.0), pos2(500.0, 200.0)], PLACE);
        assert_eq!(n.height, Note::SMALLEST);
        assert!(near(outline(&n, PLACE).unwrap()[0][1], pos2(500.0, 200.0)));
    }
}

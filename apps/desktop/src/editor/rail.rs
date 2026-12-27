//! U1. The icons at the far right. Each opens one group of settings in the
//! panel beside them, and below are the keys and the settings of the app.

use super::timeline::Lane;
use crate::icons::{Icon, icon};
use crate::theme::{colors, focus_ring, hint_left, named};
use crate::words::editor as w;
use eframe::egui::{Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2};

pub const WIDTH: f32 = 52.0;
const BUTTON: f32 = 38.0;
const GAP: f32 = 4.0;
const EDGE: f32 = 8.0;

/// One group of settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Group {
    #[default]
    Background,
    Cursor,
    Clicks,
    /// C10.
    Keys,
    Zoom,
    Camera,
    Sound,
    Looks,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Self::Background => w().background,
            Self::Cursor => w().cursor,
            Self::Clicks => w().clicks,
            Self::Keys => w().row_keys,
            Self::Zoom => w().zoom,
            Self::Camera => w().camera,
            Self::Sound => w().sound,
            Self::Looks => w().looks,
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Background => Icon::Background,
            Self::Cursor => Icon::Cursor,
            Self::Clicks => Icon::Click,
            Self::Keys => Icon::Press,
            Self::Zoom => Icon::Zoom,
            Self::Camera => Icon::Camera,
            Self::Sound => Icon::Speaker,
            Self::Looks => Icon::Palette,
        }
    }

    /// Whether the recording has something for it. Nobody knows what was pressed in
    /// a video of another program, and where the pointer was.
    fn is_there(self, lanes: &[Lane], import: bool, knows_pointer: bool) -> bool {
        match self {
            Self::Cursor | Self::Clicks => knows_pointer,
            Self::Keys => !import,
            Self::Camera => lanes.contains(&Lane::Camera),
            // A3. There can always be music.
            _ => true,
        }
    }
}

/// What was clicked.
pub enum Go {
    Group(Group),
    Keys,
    Settings,
}

fn button(ui: &mut Ui, i: Icon, name: &str, say: &str, lit: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(WIDTH, BUTTON), Sense::click());
    let body = Rect::from_center_size(rect.center(), Vec2::splat(BUTTON));
    if lit || r.hovered() {
        ui.painter().rect_filled(body, 11.0, if lit { colors().lit } else { colors().hover });
    }
    if lit {
        ui.painter().rect_filled(Rect::from_min_max(pos2(rect.right() - 3.0, rect.top() + 9.0), pos2(rect.right(), rect.bottom() - 9.0)), 1.5, colors().accent);
    }
    icon(ui.painter(), i, body.center(), 20.0, if lit { colors().on_lit } else if r.hovered() { colors().text } else { colors().dim });
    named(&r, say, Some(lit));
    focus_ring(ui, &r.clone().with_new_rect(body), 11);
    hint_left(&r, name);
    r.clicked()
}

/// `lanes` are the rows of the timeline, and `lit` is the group that is open.
/// `import` is whether another program made the video. In a low window the icons
/// scroll.
pub fn show(ui: &mut Ui, lanes: &[Lane], import: bool, knows_pointer: bool, lit: Option<Group>) -> Option<Go> {
    let mut go = None;
    let place = ui.max_rect();
    ui.painter().vline(place.left() + 0.5, place.y_range(), Stroke::new(1.0, colors().line));
    let groups = [Group::Background, Group::Cursor, Group::Clicks, Group::Keys, Group::Zoom, Group::Camera, Group::Sound, Group::Looks];
    let groups: Vec<Group> = groups.into_iter().filter(|g| g.is_there(lanes, import, knows_pointer)).collect();
    let all = 2.0 * EDGE + (groups.len() + 2) as f32 * (BUTTON + GAP) - GAP;
    let free = ui.available_height() - all;
    ui.spacing_mut().item_spacing = vec2(0.0, GAP);
    // One can see that there is more by the half icon at the end.
    ScrollArea::vertical().auto_shrink(false).scroll_bar_visibility(eframe::egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
        ui.add_space(EDGE - GAP);
        for g in groups {
            if button(ui, g.icon(), g.name(), &(w().group)(g.name()), lit == Some(g)) {
                go = Some(Go::Group(g));
            }
        }
        ui.add_space((free - GAP).max(0.0));
        if button(ui, Icon::Keys, w().keys_hint, w().keys, false) {
            go = Some(Go::Keys);
        }
        if button(ui, Icon::Gear, w().settings, w().settings, false) {
            go = Some(Go::Settings);
        }
        ui.add_space(EDGE - GAP);
    });
    go
}

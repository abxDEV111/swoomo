//! U3. The settings: in front of the editor, and above the recording bar. Both
//! are programs of their own. What changes here reaches the other one through
//! the file of `settings`, and the shortcuts through the bar's socket.

use crate::desktop::{self, Check, Level};
use crate::engine::{Shared, lock, on_x11};
use crate::icons::{Icon, icon};
use crate::report::{LANGUAGES, PROBLEMS, Report};
use crate::settings::{Language, NewLook, Settings, Theme};
use crate::shelf::Shelf;
use crate::shortcuts::{self, Keys, Way, gnome};
use crate::update::{self, Updates};
use crate::theme::{button, choice, colors, dim, entry, focus_ring, heading, icon_button, labelled, list_of, medium, mix, named, opener, primary, quiet, segments, sheet, small_button, strong, title, toggle};
use crate::words::{self, bar, numbers, settings as w, why};
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, FontId, Key, Label, Layout, Margin, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextStyle, Ui, UiBuilder, Vec2, pos2, vec2};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};
use swoomo_control::{Who, cache_folder, can_be_used, default_folder, lasting_command, recordings_folder, recordings_folders, send};

pub const SIZE: Vec2 = vec2(700.0, 500.0);
/// The list of pages at the left, and the same without names for a window that
/// cannot have its full width.
const LIST: f32 = 184.0;
const ICONS: f32 = 56.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Page {
    #[default]
    General,
    Recording,
    Editor,
    Shortcuts,
    Storage,
    About,
    /// U10. Behind a button in `About`, so it is not in the list.
    Report,
}

const PAGES: [(Page, Icon); 6] = [
    (Page::General, Icon::Gear),
    (Page::Recording, Icon::Record),
    (Page::Editor, Icon::Cut),
    (Page::Shortcuts, Icon::Keys),
    (Page::Storage, Icon::Disk),
    (Page::About, Icon::Info),
];

impl Page {
    fn name(self) -> &'static str {
        match self {
            Self::General => w().general,
            Self::Recording => w().recording,
            Self::Editor => w().editor,
            Self::Shortcuts => w().shortcuts,
            Self::Storage => w().storage,
            Self::About => w().about,
            Self::Report => w().report,
        }
    }
}

/// An open settings window.
pub struct SettingsWindow {
    page: Page,
    /// How large it can be, and how round its corners are.
    room: Vec2,
    round: u8,
    checks: Checks,
    keys: GlobalKeys,
    choosing: Choosing,
    kept: Option<Shared<Option<Found>>>,
    permission: Permission,
    /// Something the user has to know about the last change.
    wrong: Option<String>,
    /// The one of the texts that are kept here.
    language: usize,
    updates: Updates,
    /// U9. On the first page: put it into the menu when somebody starts.
    add: bool,
    adding: Option<Receiver<Result<(), String>>>,
    report: Reporting,
}

/// U10. A text to read, to copy, and to paste at GitHub.
#[derive(Default)]
struct Reporting {
    asked: bool,
    found: Shared<Option<Report>>,
    without_errors: bool,
    copied: bool,
}

impl SettingsWindow {
    pub fn new(page: Page, updates: Updates) -> Self {
        Self { page, room: SIZE, round: 0, checks: Checks::default(), keys: GlobalKeys::default(), choosing: Choosing::No, kept: None, permission: Permission::default(), wrong: None, language: words::number(), updates, add: update::can_be_added(), adding: None, report: Reporting::default() }
    }

    /// Where to go on the next time.
    pub fn page(&self) -> Page {
        if self.page == Page::Report { Page::About } else { self.page }
    }

    /// Where it is shown decides how large it can be.
    pub fn within(&mut self, room: Vec2, round: u8) -> &mut Self {
        (self.room, self.round) = (room, round);
        self
    }

    /// The desktop's own window for folders is open. It must not be covered, and
    /// this one has to wait for its answer.
    pub fn is_busy(&self) -> bool {
        matches!(self.choosing, Choosing::Desktop(_))
    }

    /// The list of pages and the open page. Returns true when it should close.
    pub fn show(&mut self, ui: &mut Ui, settings: &Shared<Settings>) -> bool {
        self.follow_folder(ui.ctx(), settings);
        self.follow_language();
        let (all, _) = ui.allocate_exact_size(SIZE.min(self.room).floor(), Sense::hover());
        let narrow = all.width() < SIZE.x;
        let (list, page) = all.split_left_right_at_x(all.left() + if narrow { ICONS } else { LIST });
        let round = CornerRadius { nw: self.round, sw: self.round, ne: 0, se: 0 };
        ui.painter().rect_filled(list, round, colors().ground);
        ui.painter().vline(list.right(), list.y_range(), Stroke::new(1.0, colors().line));
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| self.list(ui, narrow));
        ui.scope_builder(UiBuilder::new().max_rect(page), |ui| self.open_page(ui, settings)).inner
    }

    /// Asks again for the texts that are kept here.
    fn follow_language(&mut self) {
        if self.language != words::number() {
            (self.language, self.checks, self.keys, self.wrong) = (words::number(), Checks::default(), GlobalKeys::default(), None);
        }
    }

    /// The first thing that someone new sees. Returns true when it should close.
    pub fn welcome(&mut self, ui: &mut Ui, settings: &Shared<Settings>) -> bool {
        self.follow_language();
        ui.horizontal(|ui| {
            crate::logo::show(ui, 26.0, None);
            ui.label(RichText::new(bar().welcome).font(strong(18.0)));
        });
        ui.label(dim(bar().welcome_about));
        ui.add_space(2.0);
        self.checks.show(ui);
        ui.add_space(4.0);
        heading(ui, bar().shortcuts);
        self.keys.show(ui, settings);
        ui.add_space(4.0);
        heading(ui, w().this_computer);
        if update::can_be_added() {
            row(ui, w().in_menu, w().in_menu_about, |ui| toggle(ui, &mut self.add, w().in_menu));
        }
        let mut look = lock(settings).look_for_versions;
        let before = look;
        row(ui, w().look_for, w().look_for_short, |ui| toggle(ui, &mut look, w().look_for));
        if look != before {
            self.change(settings, |s| s.look_for_versions = look);
        }
        ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| primary(ui, bar().start).clicked()).inner).inner
    }

    /// U9. The first page closes. Returns whether to put Swoomo into the menu.
    pub fn wants_menu(&self) -> bool {
        self.add && update::can_be_added()
    }

    fn list(&mut self, ui: &mut Ui, narrow: bool) {
        // It would have the other side's colour.
        ui.spacing_mut().scroll.fade.strength = 0.0;
        ScrollArea::vertical().id_salt("pages").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin::symmetric(10, 16)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                if !narrow {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::hover());
                    ui.painter().text(r.left_top() + vec2(10.0, 0.0), Align2::LEFT_TOP, w().settings, strong(15.0), colors().text);
                }
                for (page, i) in PAGES {
                    if self.entry(ui, page, i, narrow).clicked() && page != self.page {
                        self.keys.leave(ui.ctx());
                        (self.page, self.kept, self.wrong) = (page, None, None);
                    }
                }
            });
        });
    }

    fn entry(&self, ui: &mut Ui, page: Page, i: Icon, narrow: bool) -> Response {
        let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        let on = page == self.page();
        if on || b.hovered() {
            let c = colors();
            ui.painter().rect_filled(r, 9.0, if on { mix(c.ground, c.accent, 0.12) } else { c.hover });
        }
        let color = if on { colors().on_lit } else if b.hovered() { colors().text } else { colors().dim };
        let middle = if narrow { r.center() } else { r.left_center() + vec2(19.0, 0.0) };
        icon(ui.painter(), i, middle, 18.0, color);
        if !narrow {
            ui.painter().text(r.left_center() + vec2(38.0, 0.0), Align2::LEFT_CENTER, page.name(), medium(12.5), color);
        }
        named(&b, page.name(), Some(on));
        focus_ring(ui, &b, 9);
        if narrow { b.on_hover_text(page.name()) } else { b }
    }

    fn open_page(&mut self, ui: &mut Ui, settings: &Shared<Settings>) -> bool {
        ui.spacing_mut().item_spacing.y = 0.0;
        let head = egui::Frame::new().inner_margin(Margin { left: 22, right: 14, top: 10, bottom: 4 });
        let close = head.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(32.0);
                if self.page == Page::Report && small_button(ui, Icon::Back, w().about, 26.0, 18.0).clicked() {
                    self.page = Page::About;
                }
                ui.label(RichText::new(self.page.name()).font(strong(14.5)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| icon_button(ui, Icon::Close, w().close).clicked()).inner
            })
            .inner
        });
        // What fades out at the end is square, so it stays inside the round corner.
        let mut room = ui.available_rect_before_wrap();
        room.max -= vec2(4.0, 5.0);
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(room));
        if self.page == Page::Report {
            self.report(ui);
            return close.inner;
        }
        ScrollArea::vertical().id_salt(("page", self.page)).auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin { left: 22, right: 18, top: 4, bottom: 13 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 9.0;
                if let Some(e) = &self.wrong {
                    ui.add(Label::new(RichText::new(e).color(colors().yellow)).wrap());
                }
                match self.page {
                    Page::General => self.general(ui, settings),
                    Page::Recording => self.recording(ui, settings),
                    Page::Editor => self.editor(ui, settings),
                    Page::Shortcuts => self.shortcuts(ui, settings),
                    Page::Storage => self.storage(ui),
                    Page::About => self.about(ui, settings),
                    Page::Report => {}
                }
            });
        });
        close.inner
    }

    fn change(&mut self, settings: &Shared<Settings>, f: impl FnOnce(&mut Settings)) {
        self.wrong = lock(settings).change(f).err().map(|e| (w().not_saved)(&why(&e)));
    }

    fn general(&mut self, ui: &mut Ui, settings: &Shared<Settings>) {
        if let Choosing::Here(_) = self.choosing {
            return self.pick_folder(ui, settings);
        }
        let now = lock(settings).clone();
        heading(ui, w().theme);
        let mut theme = now.theme;
        themes(ui, &mut theme);
        if theme != now.theme {
            self.change(settings, |s| s.theme = theme);
        }
        line(ui);
        if let Some(l) = language(ui, now.language) {
            self.change(settings, |s| s.language = l);
        }
        // English is the one that the others are made from.
        if words::code() != "en" && quiet(ui, w().improve_words).clicked() {
            self.go(LANGUAGES);
        }
        ui.add_space(6.0);
        let usual = default_folder().unwrap_or_default();
        let folder = now.folder.clone().unwrap_or_else(|| usual.clone());
        let (mut ask, mut back) = (false, false);
        row(ui, w().folder, &place_name(&folder), |ui| {
            ui.add_enabled_ui(!self.is_busy(), |ui| {
                ask = labelled(ui, Icon::Folder, w().change).clicked();
                back = now.folder.is_some() && button(ui, w().usual_folder).clicked();
            });
        });
        if now.folder.as_ref().is_some_and(|f| !can_be_used(f)) {
            ui.add(Label::new(RichText::new((w().folder_gone)(&place_name(&usual))).size(12.0).color(colors().yellow)).wrap());
        }
        if ask {
            // Beside the folder of now, or the nearest one that is there.
            let start = folder.ancestors().skip(1).find(|f| f.is_dir()).unwrap_or(Path::new("/")).to_owned();
            self.wrong = None;
            self.choosing = Choosing::Desktop(ask_desktop(start, ui.ctx().clone()));
        }
        if back {
            self.change(settings, |s| s.folder = None);
        }
        ui.add_space(6.0);
        let mut zooms = now.auto_zoom;
        row(ui, w().auto_zoom, w().auto_zoom_about, |ui| toggle(ui, &mut zooms, w().auto_zoom));
        if zooms != now.auto_zoom {
            self.change(settings, |s| s.auto_zoom = zooms);
        }
        ui.add_space(6.0);
        if let Some(l) = row(ui, w().new_look, w().new_look_about, |ui| new_look(ui, &now.new_look)) {
            self.change(settings, |s| s.new_look = l);
        }
    }

    /// Takes the answer of the desktop's own window.
    fn follow_folder(&mut self, ctx: &egui::Context, settings: &Shared<Settings>) {
        let Choosing::Desktop(answer) = &self.choosing else { return };
        let (start, answer) = match answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => (default_folder().ok().and_then(|f| f.parent().map(Path::to_owned)), Answer::NoWindow),
            Ok((start, a)) => (Some(start), a),
        };
        self.choosing = match answer {
            Answer::NoWindow => Choosing::Here(Folders::new(start.unwrap_or_else(|| "/".into()), &[], ctx)),
            _ => Choosing::No,
        };
        if let Answer::Folder(f) = answer {
            self.use_folder(f, settings);
        }
    }

    fn use_folder(&mut self, f: PathBuf, settings: &Shared<Settings>) {
        if !can_be_used(&f) {
            self.wrong = Some((w().cannot_write)(&place_name(&f)));
            return;
        }
        let usual = default_folder().is_ok_and(|d| d == f);
        self.change(settings, |s| s.folder = (!usual).then_some(f));
    }

    /// For desktops without a window for folders.
    fn pick_folder(&mut self, ui: &mut Ui, settings: &Shared<Settings>) {
        let Choosing::Here(here) = &self.choosing else { return };
        title(ui, w().choose_folder);
        let up = here.at.parent().map(Path::to_owned);
        let mut go = None;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(up.is_some(), |ui| {
                if small_button(ui, Icon::Back, w().folder_up, 32.0, 18.0).clicked() {
                    go = up;
                }
            });
            ui.add(Label::new(RichText::new(place_name(&here.at)).font(medium(12.5))).truncate());
        });
        let good = can_be_used(&here.at);
        if !good {
            ui.add(Label::new(RichText::new((w().cannot_write)(&place_name(&here.at))).color(colors().yellow)).wrap());
        }
        let (mut take, mut cancel) = (false, false);
        ui.horizontal(|ui| {
            take = ui.add_enabled_ui(good, |ui| primary(ui, w().use_folder).clicked()).inner;
            cancel = button(ui, w().cancel).clicked();
        });
        ui.add_space(4.0);
        match &*lock(&here.inside) {
            None => waiting(ui, w().looking),
            Some((all, _)) if all.is_empty() => drop(ui.label(dim(w().no_folders))),
            Some((all, _)) => {
                ui.spacing_mut().item_spacing.y = 1.0;
                for name in all {
                    if entry(ui, Icon::Folder, name, colors().text).clicked() {
                        go = Some(here.at.join(name));
                    }
                }
            }
        }
        let at = here.at.clone();
        if let Some(to) = go {
            self.choosing = Choosing::Here(Folders::new(to, &[], ui.ctx()));
        } else if take {
            self.choosing = Choosing::No;
            self.use_folder(at, settings);
        } else if cancel {
            self.choosing = Choosing::No;
        }
    }

    fn recording(&mut self, ui: &mut Ui, settings: &Shared<Settings>) {
        heading(ui, w().countdown);
        let before = lock(settings).countdown;
        let mut now = before;
        let names = [3, 5, 10].map(|n| (n, (w().seconds)(n)));
        let mut all = vec![(0, w().none)];
        all.extend(names.iter().map(|(n, name)| (*n, name.as_str())));
        segments(ui, &mut now, &all);
        ui.label(dim(w().countdown_about));
        if now != before {
            self.change(settings, |s| s.countdown = now);
        }
        line(ui);
        heading(ui, w().keys);
        let (before, alone) = { let s = lock(settings); (s.keys, s.keys_alone) };
        let (mut keys, mut all) = (before, alone);
        row(ui, w().keys_save, w().keys_save_about, |ui| toggle(ui, &mut keys, w().keys_save));
        ui.add_space(6.0);
        ui.add_enabled_ui(keys, |ui| row(ui, w().keys_alone, w().keys_alone_about, |ui| toggle(ui, &mut all, w().keys_alone)));
        if (keys, all) != (before, alone) {
            self.change(settings, |s| (s.keys, s.keys_alone) = (keys, all));
        }
        if keys {
            self.permission.show(ui);
        }
    }

    fn editor(&mut self, ui: &mut Ui, settings: &Shared<Settings>) {
        let before = lock(settings).small_copy;
        let mut now = before;
        row(ui, w().small_copy, w().small_copy_about, |ui| toggle(ui, &mut now, w().small_copy));
        if now != before {
            self.change(settings, |s| s.small_copy = now);
        }
        line(ui);
        let changed = {
            let s = lock(settings);
            s.panel_width.is_some() || s.timeline_height.is_some()
        };
        let back = row(ui, w().sizes, w().sizes_about, |ui| ui.add_enabled_ui(changed, |ui| button(ui, w().usual_sizes).clicked()).inner);
        if back {
            self.change(settings, |s| (s.panel_width, s.timeline_height) = (None, None));
        }
    }

    fn shortcuts(&mut self, ui: &mut Ui, settings: &Shared<Settings>) {
        heading(ui, w().everywhere);
        self.keys.show(ui, settings);
        line(ui);
        heading(ui, w().in_editor);
        crate::editor::key_table(ui);
    }

    fn storage(&mut self, ui: &mut Ui) {
        let kept = self.kept.get_or_insert_with(|| count_all(ui.ctx().clone()));
        let kept = lock(kept);
        let Some(found) = &*kept else { return waiting(ui, w().looking) };
        for k in &found.folders {
            let mut text = (w().recordings)(k.recordings.0);
            if k.recordings.0 > 0 {
                text = (w().with_size)(&text, &amount(k.recordings.1));
            }
            if k.videos.0 > 0 {
                text += &format!("\n{}", (w().with_size)(&(w().videos)(k.videos.0), &amount(k.videos.1)));
            }
            if let Some(free) = k.free {
                text += &format!("\n{}", (w().free)(&amount(free)));
            }
            let open = row(ui, &place_name(&k.folder), &text, |ui| ui.add_enabled_ui(k.folder.is_dir(), |ui| labelled(ui, Icon::Folder, w().open_folder).clicked()).inner);
            if open {
                self.wrong = desktop::open(&k.folder).err().map(|e| why(&e));
            }
            line(ui);
        }
        ui.add(Label::new(dim(w().storage_about)).wrap());
        line(ui);
        let text = if found.copies == 0 { w().no_copies.into() } else { (w().copies_about)(&amount(found.copies)) };
        let delete = row(ui, w().copies, &text, |ui| ui.add_enabled_ui(found.copies > 0, |ui| labelled(ui, Icon::Bin, w().delete_copies).clicked()).inner);
        drop(kept);
        if delete {
            let done = cache_folder().and_then(|c| swoomo_export::delete_copies(&c));
            self.wrong = done.err().map(|e| why(&e));
            self.kept = None;
        }
    }

    /// U7, U9.
    fn about(&mut self, ui: &mut Ui, settings: &Shared<Settings>) {
        ui.horizontal(|ui| {
            crate::logo::show(ui, 60.0, None);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("Swoomo").font(strong(18.0)));
                ui.label(dim(w().what));
                ui.label(dim((w().version)(update::mine())));
            });
        });
        line(ui);
        let updates = self.updates.clone();
        updates.page(ui);
        line(ui);
        let now = lock(settings).look_for_versions;
        let mut look = now;
        row(ui, w().look_for, w().look_for_about, |ui| toggle(ui, &mut look, w().look_for));
        if look != now {
            self.change(settings, |s| s.look_for_versions = look);
        }
        line(ui);
        if updates.way_back(ui) {
            line(ui);
        }
        if row(ui, w().not_working, w().not_working_about, |ui| button(ui, w().report).clicked()) {
            (self.page, self.report) = (Page::Report, Reporting::default());
        }
        line(ui);
        self.add_to_menu(ui);
        ui.add_space(4.0);
        ui.label(w().rights);
        ui.add(Label::new(dim(w().licence)).wrap());
    }

    fn go(&mut self, page: &str) {
        self.wrong = desktop::open(page.as_ref()).err().map(|e| why(&e));
    }

    /// U10. The text has the room that is left, and what to do with it always stays in
    /// sight.
    fn report(&mut self, ui: &mut Ui) {
        if !std::mem::replace(&mut self.report.asked, true) {
            let (out, ctx) = (self.report.found.clone(), ui.ctx().clone());
            std::thread::spawn(move || {
                let made = Report::make();
                *lock(&out) = Some(made);
                ctx.request_repaint();
            });
        }
        let found = lock(&self.report.found).clone();
        egui::Frame::new().inner_margin(Margin { left: 22, right: 18, top: 4, bottom: 13 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 9.0;
            // As high as it was in the last picture. In a very small window all of it
            // scrolls.
            let id = ui.scope_id().with("below the report");
            let below = ui.data(|d| d.get_temp(id)).unwrap_or(120.0_f32);
            let high = ui.available_height();
            ScrollArea::vertical().id_salt("report").auto_shrink([false, false]).show(ui, |ui| {
                let top = ui.cursor().top();
                if let Some(e) = &self.wrong {
                    ui.add(Label::new(RichText::new(e).color(colors().yellow)).wrap());
                }
                ui.add(Label::new(dim(w().report_about)).wrap());
                // The line around it belongs to its height. With a pixel too many, a bar to
                // scroll would lie over the switch.
                let text = (high - (ui.cursor().top() - top) - below - 3.0).max(110.0);
                let c = colors();
                egui::Frame::new().fill(c.field).stroke(Stroke::new(1.0, c.line)).corner_radius(11.0).inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| {
                    ui.set_height(text);
                    ScrollArea::vertical().id_salt("text of the report").max_height(text).auto_shrink([false, false]).show(ui, |ui| {
                        ui.add_space(10.0);
                        match &found {
                            None => waiting(ui, w().checking),
                            Some(r) => drop(ui.add(Label::new(RichText::new(r.text(!self.report.without_errors).trim_end()).font(FontId::monospace(11.5)).color(c.text)).wrap())),
                        }
                        ui.add_space(10.0);
                    });
                });
                let start = ui.cursor().top();
                let mut errors = !self.report.without_errors;
                row(ui, w().with_errors, "", |ui| toggle(ui, &mut errors, w().with_errors));
                if errors == self.report.without_errors {
                    (self.report.without_errors, self.report.copied) = (!errors, false);
                }
                if self.report.copied {
                    ui.horizontal_top(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, c.green);
                        ui.add(Label::new(RichText::new(w().copied).size(12.0)).wrap());
                    });
                } else {
                    ui.add(Label::new(dim(w().sends_nothing)).wrap());
                }
                let decide = vec2(ui.available_width(), 32.0);
                let copied = self.report.copied;
                let (copy, open) = ui.allocate_ui_with_layout(decide, Layout::right_to_left(Align::Center).with_main_wrap(true), |ui| {
                    let open = if copied { primary(ui, w().open_github) } else { button(ui, w().open_github) }.clicked();
                    let copy = ui.add_enabled_ui(found.is_some(), |ui| if copied { button(ui, w().copy_again) } else { primary(ui, w().copy) }.clicked()).inner;
                    (copy, open)
                }).inner;
                if let (true, Some(r)) = (copy, &found) {
                    ui.ctx().copy_text(r.text(!self.report.without_errors));
                    self.report.copied = true;
                }
                if open {
                    self.go(PROBLEMS);
                }
                let used = ui.cursor().top() - start;
                if (used - below).abs() > 0.5 {
                    ui.data_mut(|d| d.insert_temp(id, used));
                    ui.ctx().request_discard("the text below the report has another height");
                }
            });
        });
    }

    fn add_to_menu(&mut self, ui: &mut Ui) {
        if let Some(Ok(r)) = self.adding.as_ref().map(Receiver::try_recv) {
            (self.adding, self.wrong) = (None, r.err().map(|e| crate::engine::sentence(&words::reason(&e))));
        }
        if !update::can_be_added() && self.adding.is_none() {
            return;
        }
        let add = row(ui, w().in_menu, w().in_menu_about, |ui| ui.add_enabled_ui(self.adding.is_none(), |ui| button(ui, w().add_to_menu).clicked()).inner);
        if add {
            let ((tx, rx), ctx) = (channel(), ui.ctx().clone());
            std::thread::spawn(move || {
                let _ = tx.send(update::add_to_menu());
                ctx.request_repaint();
            });
            self.adding = Some(rx);
        }
        line(ui);
    }
}

/// In front of the editor.
pub fn modal(ctx: &egui::Context, open: &mut Option<SettingsWindow>, settings: &Shared<Settings>) {
    let Some(window) = open else { return };
    let room = ctx.content_rect().size() - Vec2::splat(24.0);
    let m = egui::Modal::new(egui::Id::unique("settings")).frame(sheet(ctx).inner_margin(0.0)).show(ctx, |ui| window.within(room, 15).show(ui, settings));
    if m.inner || m.should_close() && !window.is_busy() {
        *open = None;
    }
}

/// "Videos / Swoomo" is easier to read than the whole path.
pub fn place_name(f: &Path) -> String {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty());
    let Some(rest) = home.and_then(|h| f.strip_prefix(h).ok().map(Path::to_owned)) else { return f.display().to_string() };
    if rest.as_os_str().is_empty() { w().home.into() } else { rest.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join(" / ") }
}

/// A name with an explanation below it, and something to use at the right.
fn row<R>(ui: &mut Ui, name: &str, about: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    row_with(ui, None, name, about, control)
}

/// The same with a coloured dot before the name.
pub fn row_with<R>(ui: &mut Ui, mark: Option<Color32>, name: &str, about: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    // As wide as it was in the last picture, so that the text ends before it.
    let id = ui.scope_id().with(("row", name));
    let used = ui.data(|d| d.get_temp(id)).unwrap_or(110.0_f32);
    let room = (ui.available_width() - used - 16.0).max(60.0);
    let aside = if mark.is_some() { 16.0 } else { 0.0 };
    let high = |text: &str, font: FontId, room: f32| ui.painter().layout(text.into(), font, colors().text, room).size().y;
    let first = high(name, medium(12.5), room - aside);
    let height = (first + 2.0 + high(about, FontId::proportional(12.0), room)).max(32.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.scope_builder(UiBuilder::new().max_rect(r.with_max_x(r.left() + room)).layout(Layout::top_down(Align::Min)), |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if let Some(c) = mark {
                ui.painter().circle_filled(ui.cursor().left_top() + vec2(4.0, first / 2.0), 4.0, c);
                ui.add_space(aside);
            }
            ui.add(Label::new(RichText::new(name).font(medium(12.5))).wrap());
        });
        if !about.is_empty() {
            ui.add(Label::new(dim(about)).wrap());
        }
    });
    let shown = ui.scope_builder(UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)), control);
    let now = shown.response.rect.width();
    if (now - used).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, now));
        ui.ctx().request_discard("the text beside a control has another width");
    }
    shown.inner
}

/// U5. Each language calls itself what its speakers call it. Returns another one
/// when somebody chooses it.
fn language(ui: &mut Ui, now: Language) -> Option<Language> {
    let name = |l: Language| if l == Language::System { w().system } else { words::own_name(l) };
    row(ui, w().language, &words::LANGUAGES.map(words::own_name).join(", "), |ui| {
        let b = opener(ui, name(now), &(bar().chosen)(w().language, name(now)));
        let hit = list_of(ui, &b, 6.0, |ui| {
            ui.set_width(196.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            [Language::System].into_iter().chain(words::LANGUAGES).filter(|l| choice(ui, name(*l), *l == now).clicked()).last()
        });
        hit.flatten().filter(|l| *l != now)
    })
}

/// R20. The list to choose the look of new recordings from. Also in the editor.
pub fn new_look(ui: &mut Ui, now: &NewLook) -> Option<NewLook> {
    let shelf = Shelf::open();
    let name = |l: &NewLook| match l {
        NewLook::Last => w().look_last.to_owned(),
        NewLook::Named(n) if shelf.has(n) => n.clone(),
        NewLook::Named(_) | NewLook::Usual => w().look_usual.to_owned(),
    };
    let text = name(now);
    let b = opener(ui, &text, &(bar().chosen)(w().new_look, &text));
    let hit = list_of(ui, &b, 6.0, |ui| {
        ui.set_width(236.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        let all = [NewLook::Last, NewLook::Usual].into_iter().chain(shelf.all().into_iter().map(|l| NewLook::Named(l.0)));
        ScrollArea::vertical().max_height(260.0).show(ui, |ui| all.filter(|l| choice(ui, &name(l), l == now).clicked()).last()).inner
    });
    hit.flatten().filter(|l| l != now)
}

/// U2. Three small pictures of a window to choose from.
fn themes(ui: &mut Ui, now: &mut Theme) {
    const GAP: f32 = 16.0;
    const HIGH: f32 = 74.0;
    let dark = [0x08090b, 0x1a1c20, 0xd5d8e0, 0x555a66];
    let light = [0xdfe2ea, 0xffffff, 0x454b5a, 0xc5cad6];
    let color = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    let (all, group) = ui.allocate_exact_size(vec2(ui.available_width(), HIGH + 30.0), Sense::hover());
    let width = (all.width() - 4.0 - 2.0 * GAP) / 3.0;
    for (n, (value, name, looks)) in [(Theme::System, w().system, vec![light, dark]), (Theme::Light, w().light, vec![light]), (Theme::Dark, w().dark, vec![dark])].into_iter().enumerate() {
        let card = Rect::from_min_size(all.min + vec2(2.0 + n as f32 * (width + GAP), 3.0), vec2(width, HIGH));
        let b = ui.interact(card.with_max_y(all.bottom()), group.id.with(n), Sense::click());
        let p = ui.painter();
        let half = width / looks.len() as f32;
        for (i, look) in looks.iter().enumerate() {
            let [ground, window, words, weak] = look.map(color);
            let part = Rect::from_min_size(card.min + vec2(half * i as f32, 0.0), vec2(half, HIGH));
            let at = |edge: bool| if edge { 11 } else { 0 };
            let (first, last) = (at(i == 0), at(i + 1 == looks.len()));
            p.rect_filled(part, CornerRadius { nw: first, sw: first, ne: last, se: last }, ground);
            let inside = Rect::from_min_max(part.min + Vec2::splat(10.0), part.max);
            p.rect_filled(inside, CornerRadius { nw: 7, sw: 0, ne: 0, se: last }, window);
            let mut top = inside.top() + 8.0;
            for (size, color) in [(vec2(34.0, 5.0), words), (vec2(22.0, 5.0), weak), (vec2(26.0, 9.0), color(0xff7a45))] {
                p.rect_filled(Rect::from_min_size(pos2(inside.left() + 8.0, top), size), 2.5, color);
                top += size.y + if size.x > 30.0 { 6.0 } else { 8.0 };
            }
        }
        if *now == value {
            p.rect_stroke(card.expand(2.0), 13.0, Stroke::new(2.0, colors().accent), StrokeKind::Outside);
        } else {
            p.rect_stroke(card, 11.0, Stroke::new(1.0, if b.hovered() { colors().dim } else { colors().line }), StrokeKind::Inside);
        }
        p.text(pos2(card.center().x, all.bottom()), Align2::CENTER_BOTTOM, name, medium(12.5), colors().text);
        named(&b, name, Some(*now == value));
        focus_ring(ui, &b, 11);
        if b.clicked() {
            *now = value;
        }
    }
}

/// Where the user looks for another folder.
enum Choosing {
    No,
    /// In the desktop's own window.
    Desktop(Receiver<(PathBuf, Answer)>),
    /// In a list here.
    Here(Folders),
}

enum Answer {
    Folder(PathBuf),
    Cancelled,
    /// This desktop has no such window.
    NoWindow,
}

/// Opens the desktop's own window for folders. The answer comes with the place
/// where it started.
fn ask_desktop(start: PathBuf, ctx: egui::Context) -> Receiver<(PathBuf, Answer)> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let answer = desktop::choose_folder(&start, w().choose_folder, w().use_folder);
        let answer = answer.map_or(Answer::NoWindow, |f| f.map_or(Answer::Cancelled, Answer::Folder));
        let _ = tx.send((start, answer));
        ctx.request_repaint();
    });
    rx
}

/// A folder and what is in it.
pub struct Folders {
    pub at: PathBuf,
    /// The folders, and the files that were asked for. `None` until they are
    /// read.
    pub inside: Shared<Option<(Vec<String>, Vec<String>)>>,
}

impl Folders {
    /// `files` are the ends of the names of files to look for.
    pub fn new(at: PathBuf, files: &'static [&'static str], ctx: &egui::Context) -> Self {
        let inside = Shared::default();
        let (out, folder, ctx) = (Shared::clone(&inside), at.clone(), ctx.clone());
        std::thread::spawn(move || {
            let all = std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| Some((e.path().is_dir(), e.file_name().into_string().ok()?)));
            let mut all: Vec<(bool, String)> = all.filter(|(_, n)| !n.starts_with('.')).collect();
            all.sort_by_key(|(_, n)| n.to_lowercase());
            let (folders, others): (Vec<_>, Vec<_>) = all.into_iter().partition(|e| e.0);
            let wanted = |n: &String| n.rsplit_once('.').is_some_and(|(_, end)| files.contains(&end.to_lowercase().as_str()));
            *lock(&out) = Some((folders.into_iter().map(|e| e.1).collect(), others.into_iter().map(|e| e.1).filter(wanted).collect()));
            ctx.request_repaint();
        });
        Self { at, inside }
    }

    /// For desktops without a window for files: the way up, and at most `high`
    /// points with folders and files. `nothing` says that there are no files.
    pub fn files(&self, ui: &mut Ui, i: Icon, nothing: &str, high: f32) -> Option<Clicked> {
        let mut found = None;
        let up = self.at.parent();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(up.is_some(), |ui| {
                if small_button(ui, Icon::Back, w().folder_up, 32.0, 18.0).clicked() {
                    found = up.map(|u| Clicked::Folder(u.to_owned()));
                }
            });
            ui.add(Label::new(RichText::new(self.at.display().to_string()).font(medium(12.5))).truncate());
        });
        ScrollArea::vertical().max_height(high).min_scrolled_height(high).auto_shrink([false, true]).show(ui, |ui| match &*lock(&self.inside) {
            None => waiting(ui, w().looking),
            Some((folders, files)) => {
                ui.spacing_mut().item_spacing.y = 1.0;
                for name in folders {
                    if entry(ui, Icon::Folder, name, colors().text).clicked() {
                        found = Some(Clicked::Folder(self.at.join(name)));
                    }
                }
                for name in files {
                    if entry(ui, i, name, colors().text).clicked() {
                        found = Some(Clicked::File(self.at.join(name)));
                    }
                }
                if files.is_empty() {
                    // In line with the names of the folders.
                    let around = Margin { left: 36, right: 10, top: 8, bottom: 8 };
                    egui::Frame::new().inner_margin(around).show(ui, |ui| ui.add(Label::new(dim(nothing)).wrap()));
                }
            }
        });
        found
    }
}

/// What was clicked in a list of files.
pub enum Clicked {
    Folder(PathBuf),
    File(PathBuf),
}

/// C10. On Wayland, somebody has to allow it first that shortcuts are seen.
#[derive(Default)]
struct Permission {
    asked: Option<Instant>,
    there: Shared<Option<bool>>,
}

impl Permission {
    /// Says how, and goes away by itself once that has been done.
    fn show(&mut self, ui: &mut Ui) {
        const AGAIN: Duration = Duration::from_secs(2);
        let there = *lock(&self.there);
        if there == Some(true) {
            return;
        }
        if self.asked.is_none_or(|a| a.elapsed() >= AGAIN) {
            self.asked = Some(Instant::now());
            let (out, ctx) = (self.there.clone(), ui.ctx().clone());
            std::thread::spawn(move || {
                let found = Some(desktop::keys_work());
                if std::mem::replace(&mut *lock(&out), found) != found {
                    ctx.request_repaint();
                }
            });
        }
        ui.ctx().request_repaint_after(AGAIN);
        if there.is_none() {
            return;
        }
        ui.add_space(4.0);
        let c = colors();
        egui::Frame::new().fill(c.field).stroke(Stroke::new(1.0, c.line)).corner_radius(11.0).inner_margin(13.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(Label::new(RichText::new(w().keys_permission).font(medium(12.5))).wrap());
            ui.add(Label::new(dim(w().keys_permission_about)).wrap());
            let command = desktop::allow_keys();
            // Whoever runs this can read all of it, also when it has a long path.
            let copy = ui.painter().layout_no_wrap(w().copy.into(), TextStyle::Button.resolve(ui.style()), c.text).size().x + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
            let mut job = egui::text::LayoutJob::simple(command.clone(), FontId::monospace(11.5), c.text, ui.available_width() - copy - 20.0);
            job.wrap.break_anywhere = true;
            let text = ui.painter().layout_job(job);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), text.size().y + 18.0), Layout::right_to_left(Align::Center), |ui| {
                if button(ui, w().copy).clicked() {
                    ui.ctx().copy_text(command);
                }
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), text.size().y + 18.0), Sense::hover());
                ui.painter().rect_filled(r, 7.0, c.raised);
                ui.painter().galley(r.left_center() + vec2(10.0, -text.size().y / 2.0), text, c.text);
            });
        });
    }
}

/// What works on this desktop. Finding out takes a moment.
#[derive(Default)]
struct Checks {
    asked: bool,
    found: Shared<Option<Vec<Check>>>,
}

impl Checks {
    fn show(&mut self, ui: &mut Ui) {
        if !std::mem::replace(&mut self.asked, true) {
            let (out, ctx) = (self.found.clone(), ui.ctx().clone());
            std::thread::spawn(move || {
                let found = desktop::checks();
                *lock(&out) = Some(found);
                ctx.request_repaint();
            });
        }
        match &*lock(&self.found) {
            None => waiting(ui, w().checking),
            Some(all) => {
                let wide = widest(ui, 72.0, all.iter().map(|c| c.name));
                all.iter().for_each(|c| check(ui, c, wide));
            }
        }
    }
}

fn check(ui: &mut Ui, c: &Check, wide: f32) {
    let color = match c.level {
        Level::Good => colors().green,
        Level::Limited => colors().yellow,
        Level::Missing => colors().red,
    };
    ui.horizontal_top(|ui| {
        // As high as the first line beside them.
        let high = ui.fonts_mut(|f| f.row_height(&FontId::proportional(12.0)));
        let (r, _) = ui.allocate_exact_size(vec2(12.0, high), Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, color);
        column(ui, c.name, vec2(wide, high));
        ui.vertical(|ui| {
            ui.add(Label::new(dim(&c.text)).wrap());
            if let Some(command) = &c.command {
                copy_command(ui, command, w().copy_command);
            }
        });
    });
}

fn copy_command(ui: &mut Ui, command: &str, name: &str) {
    ui.horizontal(|ui| {
        if ui.small_button(name).clicked() {
            ui.ctx().copy_text(command.to_owned());
        }
        ui.add(Label::new(RichText::new(command).monospace().size(11.0).color(colors().dim)).truncate());
    });
}

/// How wide a column of names has to be. Other languages have longer ones.
fn widest<'a>(ui: &Ui, least: f32, names: impl Iterator<Item = &'a str>) -> f32 {
    names.map(|n| ui.painter().layout_no_wrap(n.into(), FontId::proportional(12.5), Color32::PLACEHOLDER).size().x + 8.0).fold(least, f32::max)
}

/// A name at the left of a row, as wide as the others.
fn column(ui: &mut Ui, text: &str, size: Vec2) {
    let (r, label) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, text, FontId::proportional(12.5), colors().text);
    label.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
}

pub fn waiting(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(14.0).color(colors().accent));
        ui.label(dim(text));
    });
}

pub fn line(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, colors().line));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Toggle,
    Pause,
}

/// R13. The two shortcuts that work in every app.
#[derive(Default)]
struct GlobalKeys {
    /// The one that gets new keys now.
    waiting: Option<Which>,
    /// Since when this window has not had the keyboard.
    away: Option<Instant>,
    /// To the thread that talks to the bar.
    talk: Option<Sender<Word>>,
    heard: Shared<Heard>,
    wrong: Option<String>,
}

#[derive(Default)]
struct Heard {
    way: Option<Way>,
    wrong: Option<String>,
}

/// What this window has to say about the shortcuts.
#[derive(Clone, Copy, PartialEq)]
enum Word {
    /// How do they work?
    Look,
    /// Someone presses new keys, so the old ones must come here as well.
    Free,
    Take,
    /// The same with new keys.
    Changed,
    AddToGnome,
    RemoveFromGnome,
}

/// Talks to the bar and to GNOME, which both take a moment.
fn talk(inbox: &Receiver<Word>, heard: &Shared<Heard>, ctx: &egui::Context) {
    let mut free = false;
    loop {
        // The bar takes the keys back unless it hears this again and again.
        let word = if free { inbox.recv_timeout(Duration::from_secs(1)) } else { inbox.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        let word = match word {
            Ok(w) => w,
            Err(RecvTimeoutError::Timeout) => Word::Free,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        free = word == Word::Free;
        if free {
            let _ = send(Who::App, "free-keys");
            continue;
        }
        let result = match word {
            Word::RemoveFromGnome => gnome::remove(),
            Word::Changed if on_x11() || !gnome::added() => Ok(()),
            Word::Changed | Word::AddToGnome => {
                let s = Settings::load();
                gnome::add(&s.toggle_key, &s.pause_key)
            }
            _ => Ok(()),
        };
        // Without an open bar, nobody has taken them yet.
        let told = send(Who::App, if word == Word::Look { "keys" } else { "take-keys" });
        let way = told.map_or_else(|_| Some(shortcuts::expected()), |v| serde_json::from_value(v["way"].clone()).ok());
        *lock(heard) = Heard { way, wrong: result.err().map(|e| why(&e)) };
        ctx.request_repaint();
    }
    if free {
        let _ = send(Who::App, "take-keys");
    }
}

impl GlobalKeys {
    fn say(&mut self, ctx: &egui::Context, word: Word) {
        let talk = self.talk.get_or_insert_with(|| {
            let (tx, rx) = channel();
            let (heard, ctx) = (self.heard.clone(), ctx.clone());
            std::thread::spawn(move || talk(&rx, &heard, &ctx));
            tx
        });
        let _ = talk.send(word);
    }

    /// Nobody chooses new keys any more.
    fn leave(&mut self, ctx: &egui::Context) {
        if self.waiting.take().is_some() {
            self.say(ctx, Word::Take);
        }
    }

    fn show(&mut self, ui: &mut Ui, settings: &Shared<Settings>) {
        let ctx = ui.ctx().clone();
        if self.talk.is_none() {
            self.say(&ctx, Word::Look);
        }
        let (toggle, pause) = {
            let s = lock(settings);
            (s.toggle_key.clone(), s.pause_key.clone())
        };
        let wide = widest(ui, 130.0, [w().toggle, w().pause].into_iter());
        for (which, name, keys) in [(Which::Toggle, w().toggle, &toggle), (Which::Pause, w().pause, &pause)] {
            ui.horizontal(|ui| {
                column(ui, name, vec2(wide, 32.0));
                let waiting = self.waiting == Some(which);
                let text = if waiting { RichText::new(w().press_keys).color(colors().accent) } else { RichText::new(numbers().keys(keys)) };
                let b = ui.add(egui::Button::new(text).min_size(vec2(130.0, 32.0))).on_hover_text(w().click_to_change);
                if b.clicked() && waiting {
                    self.leave(&ctx);
                } else if b.clicked() {
                    (self.waiting, self.wrong, self.away) = (Some(which), None, None);
                    self.say(&ctx, Word::Free);
                }
            });
        }
        if let Some(which) = self.waiting {
            return self.wait(ui, which, settings);
        }
        let yellow = |ui: &mut Ui, text: &str| drop(ui.add(Label::new(RichText::new(text).color(colors().yellow)).wrap()));
        let (way, wrong) = {
            let h = lock(&self.heard);
            (h.way.clone(), h.wrong.clone())
        };
        if let Some(e) = self.wrong.as_ref().or(wrong.as_ref()) {
            yellow(ui, e);
        }
        match way {
            // It takes only a moment. Words that come and go would disturb.
            None => drop(ui.label(dim(" "))),
            Some(Way::Working) => drop(ui.label(dim(w().works))),
            Some(Way::InGnome) => drop(ui.horizontal(|ui| {
                ui.label(dim(w().in_gnome));
                if ui.small_button(w().remove).clicked() {
                    self.say(&ctx, Word::RemoveFromGnome);
                }
            })),
            Some(Way::AddToGnome) => {
                ui.add(Label::new(dim(w().add_about)).wrap());
                if button(ui, w().add).clicked() {
                    self.say(&ctx, Word::AddToGnome);
                }
            }
            Some(Way::ByHand) => {
                ui.add(Label::new(dim(w().by_hand)).wrap());
                copy_command(ui, &format!("\"{}\" record toggle", lasting_command().display()), w().copy);
            }
            Some(Way::Failed(why)) => yellow(ui, &why),
        }
    }

    fn wait(&mut self, ui: &mut Ui, which: Which, settings: &Shared<Settings>) {
        // Without the keyboard, no key can come. Between two windows, nobody has
        // it for a moment.
        if ui.input(|i| i.focused) {
            self.away = None;
        } else if self.away.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(1) {
            return self.leave(ui.ctx());
        }
        ui.ctx().request_repaint_after(Duration::from_millis(500));
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                // Ctrl, Alt and Shift alone are only the start of a shortcut.
                egui::Event::Key { key, pressed: true, modifiers, .. } if !is_held(*key) => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, m)) = pressed else { return };
        // This press belongs to the shortcut, so Escape must not close anything.
        ui.input_mut(|i| i.events.clear());
        self.waiting = None;
        if key == Key::Escape {
            return self.say(ui.ctx(), Word::Take);
        }
        let held: String = [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")].into_iter().filter(|h| h.0).map(|h| h.1).collect();
        let keys = held + key.name();
        let mut s = lock(settings);
        let other = Keys::parse(if which == Which::Toggle { &s.pause_key } else { &s.toggle_key }).ok();
        let new = Keys::parse(&keys).and_then(|k| if other == Some(k) { Err(anyhow::anyhow!(w().same_keys)) } else { Ok(k) });
        let saved = match new {
            Ok(k) => s.change(|s| *(if which == Which::Toggle { &mut s.toggle_key } else { &mut s.pause_key }) = k.to_string()).map_err(|e| (w().not_saved)(&why(&e))),
            Err(e) => Err((w().not_keys)(&numbers().keys(&keys), &words::why_not(&e))),
        };
        drop(s);
        self.wrong = saved.err();
        self.say(ui.ctx(), if self.wrong.is_none() { Word::Changed } else { Word::Take });
    }
}

/// Whether this key only goes with others.
fn is_held(key: Key) -> bool {
    use Key::*;
    matches!(key, ShiftLeft | ShiftRight | ControlLeft | ControlRight | AltLeft | AltRight | SuperLeft | SuperRight)
}

/// What is in one folder: how many, and how many bytes.
struct Kept {
    folder: PathBuf,
    recordings: (usize, u64),
    /// Finished videos.
    videos: (usize, u64),
    free: Option<u64>,
}

struct Found {
    folders: Vec<Kept>,
    /// E21. How large the small copies of recordings are.
    copies: u64,
}

/// Looks through all folders with recordings, which can take a while.
fn count_all(ctx: egui::Context) -> Shared<Option<Found>> {
    let out = Shared::default();
    let found = Shared::clone(&out);
    std::thread::spawn(move || {
        let now = recordings_folder().ok();
        // The other one is of interest only if something is in it.
        let folders = recordings_folders().iter().map(|f| count(f)).filter(|k| k.recordings.0 + k.videos.0 > 0 || Some(&k.folder) == now.as_ref()).collect();
        let copies = cache_folder().map_or(0, |c| swoomo_export::copies_size(&c));
        *lock(&found) = Some(Found { folders, copies });
        ctx.request_repaint();
    });
    out
}

fn count(folder: &Path) -> Kept {
    let mut k = Kept { folder: folder.to_owned(), recordings: (0, 0), videos: (0, 0), free: None };
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = e.path();
        let sum = match path.extension().and_then(|x| x.to_str()) {
            Some("swoomo") => &mut k.recordings,
            Some("mp4") => &mut k.videos,
            _ => continue,
        };
        *sum = (sum.0 + 1, sum.1 + bytes(&path));
    }
    // It is made with the first recording.
    let disk = folder.ancestors().find(|f| f.is_dir()).and_then(|f| rustix::fs::statvfs(f).ok());
    k.free = disk.map(|d| d.f_bavail * d.f_frsize);
    k
}

/// Of a file, or of all files in a folder.
fn bytes(path: &Path) -> u64 {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| bytes(&e.path())).sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

/// "3.4 GB", as file managers write it.
pub fn amount(bytes: u64) -> String {
    let n = numbers();
    match bytes as f64 {
        b if b >= 99.95e9 => n.gigabytes(b, 0),
        b if b >= 0.9995e9 => n.gigabytes(b, 1),
        b if b >= 1e6 => n.megabytes(b, 0),
        b => n.kilobytes(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u3_sizes_read_as_in_a_file_manager() {
        let all = [0, 900, 1_500_000, 999_400_000, 999_600_000, 3_440_000_000, 119_000_000_000];
        assert_eq!(all.map(amount), ["0 kB", "1 kB", "2 MB", "999 MB", "1.0 GB", "3.4 GB", "119 GB"]);
    }

    #[test]
    fn u7_the_change_log_begins_with_this_version() {
        let mut titles = include_str!("../../../CHANGELOG.md").lines().filter_map(|l| l.strip_prefix("## "));
        assert_eq!(titles.next(), Some("Next"), "what comes into the next version is written there");
        let all: Vec<&str> = titles.map(|t| t.split_once(" (").expect("a number and a day").0).collect();
        assert_eq!(all[0], env!("CARGO_PKG_VERSION"), "scripts/version.py changes both");
        let numbers: Vec<Vec<u32>> = all.iter().map(|n| n.split('.').map(|p| p.parse().unwrap()).collect()).collect();
        assert!(numbers.iter().all(|n| n.len() == 3) && numbers.windows(2).all(|n| n[0] > n[1]), "the newest one comes first: {all:?}");
    }

    #[test]
    fn u3_recordings_and_videos_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Swoomo");
        let k = count(&folder);
        assert!(k.recordings == (0, 0) && k.free.is_some(), "a folder that is made later has a disk already");
        for (name, size) in [("a.swoomo/recording.json", 10), ("a.swoomo/media/screen.mkv", 1000), ("b.swoomo/recording.json", 5), ("a.mp4", 300), ("notes.txt", 7)] {
            let f = folder.join(name);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, vec![0; size]).unwrap();
        }
        let k = count(&folder);
        assert_eq!((k.recordings, k.videos), ((2, 1015), (1, 300)));
    }

    #[test]
    fn u3_folders_have_short_names() {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        assert_eq!(place_name(&home.join("Videos/Swoomo")), "Videos / Swoomo");
        assert_eq!(place_name(Path::new("/media/stick/a")), "/media/stick/a");
        assert_eq!(place_name(&home), "Home folder");
    }
}

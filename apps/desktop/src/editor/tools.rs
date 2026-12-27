//! What the tools do, and the keys for all of them. The buttons are in
//! `buttons.rs`.

use super::{Editor, Message, item, note, title};
use super::buttons::CLOSER;
use super::camera::views;
use super::chosen::{Chosen, Thing};
use super::crop::Cropping;
use super::item::New;
use super::timeline::{Lane, in_row};
use super::zoom;
use crate::manage::Naming;
use crate::theme::steered;
use crate::words::editor as w;
use eframe::egui::{self, Event, Key, Modifiers, Popup};
use std::mem::discriminant;
use swoomo_motion::LEAD;
use swoomo_export::{Added, title_whole};
use swoomo_project::{Cuts, Item, Kind, Marker, NoteKind, Row, ZoomPart};

/// One picture, and one second.
pub(super) const PICTURE: i64 = 16_666_667;
pub(super) const SECOND: i64 = 1_000_000_000;
/// The speeds that [ and ] go through.
const SPEEDS: [f32; 9] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 8.0];

/// The last moment before `now`, or the first one after it. While it plays, one
/// that has only just gone by does not count: it would come again and again, and
/// nobody could get past it.
fn beside(all: impl Iterator<Item = i64>, now: i64, playing: bool, back: bool) -> Option<i64> {
    let gone = now - if playing { SECOND } else { SECOND / 1000 };
    if back { all.filter(|t| *t < gone).max() } else { all.filter(|t| *t > now + SECOND / 1000).min() }
}

/// E22. The marker before or after `now`, and its moment in the video. One that
/// was cut out with its place does not count.
pub(super) fn marker_beside(markers: &[Marker], cuts: &Cuts, now: i64, playing: bool, back: bool) -> Option<(usize, i64)> {
    let at = |m: &Marker| cuts.video(m.t);
    let to = beside(markers.iter().filter_map(at), now, playing, back)?;
    markers.iter().position(|m| at(m) == Some(to)).map(|i| (i, to))
}

impl Editor {
    /// U1. Whether this row is locked. Then it also says so.
    pub(super) fn locked(&mut self, lane: Lane) -> bool {
        let locked = lane.of(&self.edit.rows).locked;
        if locked {
            self.message = Some(Message::note((w().is_locked)(lane.name())));
        }
        locked
    }

    /// U1. After a click on an eye or a lock.
    pub(super) fn set_row(&mut self, lane: Lane, row: Row) {
        *lane.of_mut(&mut self.edit.rows) = row;
        if row.locked {
            // R17. A8. In a video of another program, new voices are in the row of its own
            // sound.
            let lane = if lane == Lane::Own { Lane::Microphone } else { lane };
            self.timeline.chosen.retain(|t| t.lane() != Some(lane));
        }
    }

    /// The row that the tools for cutting work on.
    pub(super) fn strip(&self) -> Lane {
        if self.timeline.strip == Lane::Camera && self.lanes.contains(&Lane::Camera) { Lane::Camera } else { Lane::Video }
    }

    /// What a key means: all that is chosen, or else what is under the white
    /// line in the row that was clicked last.
    pub(super) fn meant(&self) -> Chosen {
        let mut all = self.timeline.chosen.clone();
        if let Some(o) = self.open.as_ref().filter(|_| all.is_empty()) {
            let part = self.part().filter(|_| self.strip() == Lane::Camera);
            all.set(part.map_or(Thing::Clip(o.cuts.at(o.transport.now())), Thing::Part));
        }
        all
    }

    /// L5. The camera part that was chosen last, or the one under the white
    /// line.
    pub(super) fn part(&self) -> Option<usize> {
        let o = self.open.as_ref().filter(|o| o.movie.has_camera())?;
        match self.timeline.chosen.last() {
            Some(Thing::Part(i)) if i < self.edit.camera.parts.len() => Some(i),
            _ => Some(self.edit.camera.at(o.at())),
        }
    }

    /// Cuts the row that was clicked last at the white line.
    pub(super) fn cut(&mut self) {
        let lane = self.strip();
        if self.locked(lane) {
            return;
        }
        let Some(o) = &self.open else { return };
        let now = o.transport.now();
        if lane == Lane::Camera {
            // The next keys are for what comes from here on.
            if let Some(i) = self.edit.camera.cut(o.cuts.recording_start(now.min(o.cuts.length() - 1))) {
                self.timeline.chosen.set(Thing::Part(i));
            }
            return;
        }
        let mut c = (*o.cuts).clone();
        if c.cut(now) {
            self.timeline.chosen.clear();
            self.set_cuts(c);
        } else if c.card_at(now).is_some() {
            self.message = Some(Message::note(w().title_whole));
        }
    }

    /// E1. Cuts the row that was clicked last at these moments of the
    /// recording.
    pub(super) fn cut_there(&mut self, at: &[i64]) {
        let lane = self.strip();
        if self.locked(lane) {
            return;
        }
        let Some(o) = &self.open else { return };
        let mut cuts = (*o.cuts).clone();
        let done = if lane == Lane::Camera {
            let camera = &mut self.edit.camera;
            at.iter().filter(|t| cuts.video(**t).is_some() && camera.cut(**t).is_some()).count()
        } else {
            at.iter().filter(|t| cuts.cut_there(**t)).count()
        };
        if done == 0 {
            self.message = Some(Message::note(if at.len() == 1 { w().is_cut } else { w().is_cut_at_markers }));
            return;
        }
        // The others have new numbers now.
        self.timeline.chosen.retain(|t| matches!(t, Thing::Marker(_)));
        self.set_cuts(cuts);
    }

    pub(super) fn cut_at_markers(&mut self) {
        let all: Vec<i64> = self.edit.markers.iter().map(|m| m.t).collect();
        if all.is_empty() {
            self.message = Some(Message::note(w().no_markers));
            return;
        }
        self.cut_there(&all);
    }

    /// E17. Deletes all that is chosen, in one step.
    pub(super) fn delete_chosen(&mut self) {
        let (what, zooms) = (self.meant(), self.zooms());
        // What is chosen is never locked, but what is under the white line can be.
        if what.last().and_then(Thing::lane).is_some_and(|l| self.locked(l)) {
            return;
        }
        let Some(o) = &self.open else { return };
        let mut cuts = (*o.cuts).clone();
        if !what.delete(&mut self.edit, &mut cuts, &zooms) {
            self.message = Some(Message::note(if cuts.segments() == 1 { w().only_segment } else { w().one_stays }));
            return;
        }
        // A camera part is still there, only hidden. A key can bring it back. So is
        // a shortcut.
        self.timeline.chosen.retain(|t| matches!(t, Thing::Part(_) | Thing::Key(_)));
        what.numbers(Thing::Key).into_iter().for_each(|i| self.hide_key(i, true));
        self.set_cuts(cuts);
    }

    /// C10. Hides a shortcut, or shows it again, with all presses that show as one.
    pub(super) fn hide_key(&mut self, number: usize, hidden: bool) {
        let all = self.pressed();
        let (Some(o), Some(k)) = (&self.open, all.iter().find(|k| k.number == number)) else { return };
        for (i, _) in &k.presses {
            self.edit.pressed.change(o.movie.presses()[*i].t, |k| k.hidden = hidden);
        }
    }

    /// E17. All segments, or all in the row of what was chosen last.
    fn choose_all(&mut self) {
        let like = self.timeline.chosen.last().unwrap_or(Thing::Clip(0));
        if like.lane().is_some_and(|l| self.locked(l)) {
            return;
        }
        let (zooms, Some(o)) = (self.zooms(), &self.open) else { return };
        let parts = if o.movie.has_camera() { &self.edit.camera.parts[..] } else { &[] };
        let row = in_row(like, &o.cuts, &zooms, [&self.written(), &self.items(), &o.spoken(&self.edit)], &self.pressed(), &self.edit.markers, parts);
        self.timeline.chosen.clear();
        self.timeline.chosen.add(row.into_iter().map(|r| r.0));
    }

    /// Z1. Whether there are automatic zooms, also hidden ones.
    pub(super) fn has_automatic(&self) -> bool {
        self.edit.zooms.as_ref().map_or(self.auto.as_ref().is_some_and(|a| !a.1.is_empty()), |z| z.iter().any(|z| z.auto))
    }

    /// Z1. Hides all automatic zooms, or brings the same ones back.
    pub(super) fn automatic(&mut self) {
        if self.locked(Lane::Zoom) {
            return;
        }
        if !self.has_automatic() {
            // R17, C1. Without a pointer there never were any, and none can come.
            let had = self.edit.zooms.is_some() && self.knows_pointer;
            self.message = Some(Message::note(if had { w().no_automatic_any_more } else { w().no_automatic }));
            return;
        }
        self.edit.auto_zoom = !self.edit.auto_zoom;
        // Hidden zooms are not chosen any more.
        let zooms = self.zooms();
        self.timeline.chosen.retain(|t| !matches!(t, Thing::Zoom(i) if zooms.all.get(i).is_none_or(|z| z.auto && !zooms.auto)));
    }

    /// Z3. Adds a zoom that starts `lead` before this moment of the video.
    pub(super) fn add_zoom(&mut self, t: i64, lead: i64) {
        if self.locked(Lane::Zoom) {
            return;
        }
        let (zooms, Some(o)) = (self.zooms(), &self.open) else { return };
        if self.edit.rows.zoom.hidden {
            self.message = Some(Message::note((w().is_hidden)(Lane::Zoom.name())));
        }
        // After a title card, and not before it.
        let (t, on_card) = (t.min(o.cuts.length() - 1), o.cuts.card_at(t).is_some());
        let (t, lead) = if on_card { (o.cuts.wait(o.cuts.run(t)), 0) } else { (t, lead) };
        if let Some(i) = zooms.at(t) {
            self.timeline.chosen.set(Thing::Zoom(i));
            return;
        }
        let Some(place) = zooms.free(t, lead, &o.cuts) else {
            self.message = Some(Message::note(w().no_room));
            return;
        };
        let (mut all, i) = zooms.with_new(&place, &o.cuts);
        // R17, C1. There is no pointer that it could follow.
        all[i].stay = !o.movie.knows_pointer();
        let there = zoom::arrives(&place, &o.cuts);
        let waits = !o.transport.playing() && o.transport.now() < there;
        self.set_zooms(all, Some(i));
        self.timeline.chosen.set(Thing::Zoom(i));
        // One should see it.
        if waits || lead == 0 {
            self.jump(there);
        }
    }

    /// E9, E10, Z5. Adds a highlight, a mask or a glass in the middle of what shows, and stops
    /// there, because the next step is to pull it to its place.
    pub(super) fn add_item(&mut self, kind: Kind, now: i64) {
        if self.locked(Lane::Items) {
            return;
        }
        let Some(o) = &self.open else { return };
        if self.edit.rows.items.hidden {
            self.message = Some(Message::note((w().is_hidden)(Lane::Items.name())));
        }
        o.transport.pause();
        let New { time, there, later } = item::new_place(kind, now, &o.cuts);
        self.pen = None;
        let looks_at = self.looks_at().unwrap_or(((0.5, 0.5), 1.0));
        let new = if kind == Kind::Magnify { item::glass(looks_at.0, o.movie.has_pointer()) } else { Item { kind, ..item::in_view(looks_at) } };
        self.edit.items.push(Item { start: time.start, end: time.end, ..new });
        self.timeline.chosen.clear();
        self.timeline.chosen.set(Thing::Item(self.edit.items.len() - 1));
        if later {
            self.jump(there);
        }
    }

    /// E18, E19. Adds a text or a shape in the middle of what shows. `own` is a
    /// picture that is in the project already.
    pub(super) fn add_note(&mut self, kind: NoteKind, now: i64, own: Option<Added>) {
        if self.locked(Lane::Notes) {
            return;
        }
        let looks_at = self.looks_at();
        let Some(o) = &mut self.open else { return };
        if self.edit.rows.notes.hidden {
            self.message = Some(Message::note((w().is_hidden)(Lane::Notes.name())));
        }
        o.transport.pause();
        let New { time, there, later } = item::new_place(Kind::Highlight, now, &o.cuts);
        let (shape, canvas) = (o.movie.shape(None), o.movie.canvas(&self.edit));
        let (looks_at, level) = looks_at.unwrap_or(((0.5, 0.5), 1.0));
        // The recorded picture is there again after a title card.
        let level = self.held.map(|h| h.level / o.movie.closer(&self.edit)).or(o.cuts.card_at(now).map(|_| level));
        let mut n = note::new(kind, level, looks_at, shape, canvas, &self.edit.notes);
        (n.start, n.end) = (time.start, time.end);
        if let Some(own) = own {
            let field = if n.moves { shape } else { canvas };
            let wide = n.height * own.shape * field.1 / field.0;
            // A very wide one gets less high instead.
            let by = (0.5 / wide).min(1.0);
            (n.width, n.height, n.file, n.corners) = (wide * by, n.height * by, own.file, 0.0);
        }
        self.edit.notes.push(n);
        o.panel.writing = kind == NoteKind::Text;
        self.pen = None;
        self.timeline.chosen.clear();
        self.timeline.chosen.set(Thing::Note(self.edit.notes.len() - 1));
        if later {
            self.jump(there);
        }
    }

    /// E20. Adds a title card at the white line. The next letters are its words.
    pub(super) fn add_title(&mut self, now: i64) {
        if self.locked(Lane::Video) {
            return;
        }
        let Some(o) = &mut self.open else { return };
        o.transport.pause();
        let mut cuts = (*o.cuts).clone();
        let i = cuts.add_title(now, title::new(&self.edit, &cuts, now));
        o.panel.writing = true;
        self.pen = None;
        self.timeline.chosen.clear();
        self.timeline.strip = Lane::Video;
        self.timeline.chosen.set(Thing::Clip(i));
        let there = title_whole(&cuts, i).start;
        self.set_cuts(cuts);
        self.jump(there);
    }

    /// E19. From now on, the mouse draws on the picture, or not any more.
    pub(super) fn draw(&mut self, on: bool) {
        self.pen = None;
        if !on || self.locked(Lane::Notes) {
            return;
        }
        if self.edit.rows.notes.hidden {
            self.message = Some(Message::note((w().is_hidden)(Lane::Notes.name())));
        }
        if let Some(o) = &self.open {
            o.transport.pause();
            // E20. Beside a title card, where there is a picture to draw on.
            let now = o.transport.now();
            self.jump(o.cuts.wait(o.cuts.run(now)));
        }
        self.pen = Some(note::Pen::default());
    }

    /// The drawing that gets the next line of the pen, if there is one yet.
    pub(super) fn drawing(&self) -> Option<usize> {
        let Some(Thing::Note(i)) = self.timeline.chosen.only() else { return None };
        self.edit.notes.get(i).filter(|n| n.kind == NoteKind::Drawing).map(|_| i)
    }

    /// Z3. A zoom gets other settings.
    pub(super) fn change_zoom(&mut self, i: usize, mut new: ZoomPart) {
        let (zooms, Some(o)) = (self.zooms(), &self.open) else { return };
        let Some(was) = zooms.all.get(i).copied() else { return };
        // It stays with what shows right now, if it is there.
        if new.stay && !was.stay
            && let Some((spot, level)) = self.looks_at
            && level > zooms.times(&was) * 0.98
            && zooms.at(o.transport.now()) == Some(i)
        {
            (new.x, new.y) = spot;
        }
        let mut all = zooms.all;
        all[i] = new;
        self.set_zooms(all, (was.stay && !new.stay).then_some(i));
    }

    /// Each of the chosen segments, or the one under the white line, gets the
    /// next speed.
    fn other_speed(&mut self, faster: bool) {
        if self.locked(Lane::Video) {
            return;
        }
        let Some(o) = &self.open else { return };
        let mut c: Cuts = (*o.cuts).clone();
        let mut which = self.timeline.chosen.numbers(Thing::Clip);
        if which.is_empty() {
            which.push(c.at(o.transport.now()));
        }
        which.retain(|i| *i < o.cuts.clips().len());
        if !which.is_empty() && which.iter().all(|i| c.clips()[*i].is_card()) {
            self.message = Some(Message::note(w().title_speed));
            return;
        }
        for i in which {
            let now = c.clips()[i].speed;
            let to = if faster { SPEEDS.into_iter().find(|s| *s > now + 0.01) } else { SPEEDS.into_iter().rev().find(|s| *s < now - 0.01) };
            if let Some(to) = to {
                c.set_speed(i, to);
            }
        }
        self.set_cuts(c);
    }

    /// Sets a marker at the white line, or takes away the one there.
    pub(super) fn marker(&mut self, name_it: bool) {
        let Some(o) = &mut self.open else { return };
        let t = o.cuts.recording_start(o.transport.now().min(o.cuts.length() - 1));
        let all = &mut self.edit.markers;
        if let Some(i) = all.iter().position(|m| (m.t - t).abs() < PICTURE) {
            all.remove(i);
            self.timeline.chosen.clear();
            return;
        }
        let i = all.partition_point(|m| m.t < t);
        all.insert(i, Marker { t, name: String::new() });
        self.timeline.chosen.set(Thing::Marker(i));
        if name_it {
            o.panel.name_marker(i);
        }
    }

    pub(super) fn crop(&mut self) {
        let Some(o) = &self.open else { return };
        o.transport.pause();
        self.timeline.chosen.clear();
        self.pen = None;
        self.cropping = Some(Cropping::new(self.edit.crop));
    }

    /// Undo and redo.
    pub(super) fn step(&mut self, back: bool) {
        let kinds = [Thing::Clip(0), Thing::Marker(0), Thing::Zoom(0), Thing::Part(0), Thing::Item(0), Thing::Note(0), Thing::Key(0), Thing::Take(0)];
        let before = kinds.map(|k| self.many(k));
        if if back { self.history.undo(&mut self.edit) } else { self.history.redo(&mut self.edit) } {
            if let Some(cuts) = self.open.as_ref().map(|o| o.movie.cuts(&self.edit)) {
                self.set_cuts(cuts);
            }
            // The settings of what is chosen stay open, unless some have come or
            // gone. The numbers are others then.
            let now = kinds.map(|k| self.many(k));
            self.timeline.chosen.retain(|t| (0..kinds.len()).any(|k| before[k] == now[k] && discriminant(&kinds[k]) == discriminant(&t)));
        }
    }

    /// How many there are of a kind.
    fn many(&mut self, like: Thing) -> usize {
        match like {
            Thing::Clip(_) => self.open.as_ref().map_or(0, |o| o.cuts.clips().len()),
            Thing::Marker(_) => self.edit.markers.len(),
            Thing::Zoom(_) => self.zooms().all.len(),
            Thing::Part(_) => self.edit.camera.parts.len(),
            Thing::Item(_) => self.edit.items.len(),
            Thing::Note(_) => self.edit.notes.len(),
            Thing::Take(_) => self.edit.takes.len(),
            // Always the same ones, and hidden ones stay.
            Thing::Key(_) => 0,
        }
    }

    /// Goes to the cut or marker before or after the white line.
    fn next_edge(&mut self, back: bool) {
        let (zooms, items, written, keys, Some(o)) = (self.zooms(), self.items(), self.written(), self.pressed(), &self.open) else { return };
        let c = &o.cuts;
        let all = (0..c.clips().len()).map(|i| c.place(i).end).chain([0]).chain(self.edit.markers.iter().filter_map(|m| c.video(m.t)));
        let parts = self.edit.camera.parts.iter().filter(|_| o.movie.has_camera()).filter_map(|v| c.video(v.start));
        let spoken = o.spoken(&self.edit);
        let all = all.chain(parts).chain(zooms.shown.iter().map(|z| z.1.start)).chain(items.shown.iter().chain(&written.shown).chain(&spoken.shown).map(|i| i.1.start)).chain(keys.iter().filter(|k| !k.hidden).map(|k| k.place.start));
        if let Some(t) = beside(all, o.transport.now(), o.transport.playing(), back) {
            self.jump(t);
        }
    }

    /// E22. Goes to the marker before or after the white line. If a marker is
    /// chosen, that one is chosen then, so one can name them one by one.
    pub(super) fn next_marker(&mut self, back: bool) {
        let Some(o) = &self.open else { return };
        let Some((i, t)) = marker_beside(&self.edit.markers, &o.cuts, o.transport.now(), o.transport.playing(), back) else { return };
        if let Some(Thing::Marker(_)) = self.timeline.chosen.only() {
            self.timeline.chosen.set(Thing::Marker(i));
        }
        self.jump(t);
    }

    /// Whether something is in front of the editor, or takes the keys itself.
    pub(super) fn covered(&self, ctx: &egui::Context) -> bool {
        self.export.is_open() || self.own.is_open() || self.deleting || self.naming.is_some() || self.look_gone.is_some() || self.help || self.settings_window.is_some() || ctx.text_edit_focused() || Popup::is_any_open(ctx)
    }

    /// On a busy computer several keys can come at once. They count one by one,
    /// in their order.
    pub(super) fn keys(&mut self, ctx: &egui::Context) {
        // A text field needs its keys and letters in their order.
        if self.covered(ctx) {
            return;
        }
        let is_key = |e: &mut Event| matches!(e, Event::Key { pressed: true, .. });
        let all: Vec<Event> = ctx.input_mut(|i| i.events.extract_if(.., is_key).collect());
        for e in all {
            ctx.input_mut(|i| i.events.push(e));
            // What nobody takes stays there for the rest of the window.
            self.key(ctx);
        }
    }

    fn key(&mut self, ctx: &egui::Context) {
        if self.covered(ctx) {
            return;
        }
        let with = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let pressed = |k: Key| with(Modifiers::NONE, k);
        if with(Modifiers::COMMAND, Key::Slash) {
            self.help = true;
        }
        if self.can_rename() && pressed(Key::F2) {
            self.naming = Some(Naming::new(self.project.dir()));
        }
        // Before any button that has the focus gets it.
        if pressed(Key::Space) || pressed(Key::K) {
            self.play_or_pause();
        }
        let Some((now, length)) = self.open.as_ref().map(|o| (o.transport.now(), o.cuts.length())) else { return };
        // U1. Not those that move what has the focus.
        let steered = steered(ctx);
        let (along, up) = (steered.is_some(), steered.is_some_and(|s| !s.1));
        for (key, by, own) in [(Key::ArrowLeft, -SECOND, along), (Key::ArrowRight, SECOND, along), (Key::Comma, -PICTURE, false), (Key::Period, PICTURE, false)] {
            if !own && pressed(key) {
                self.jump(now + by);
            }
        }
        for (key, back) in [(Key::ArrowUp, true), (Key::ArrowDown, false)] {
            // The longer one first, see below.
            if with(Modifiers::SHIFT, key) {
                self.next_marker(back);
            }
            if !up && pressed(key) {
                self.next_edge(back);
            }
        }
        if pressed(Key::Home) {
            self.jump(0);
        }
        if pressed(Key::End)
            && let Some(o) = self.open.as_ref().filter(|_| !self.speaks())
        {
            o.transport.stop(length);
        }
        let close = self.timeline.closeness(length);
        // Plus needs Shift on many keyboards, and has its own key on some.
        if pressed(Key::Plus) || with(Modifiers::SHIFT, Key::Plus) || pressed(Key::Equals) || with(Modifiers::SHIFT, Key::Equals) {
            self.timeline.set_closeness(close + CLOSER, length, now);
        }
        if pressed(Key::Minus) {
            self.timeline.set_closeness(close - CLOSER, length, now);
        }
        if pressed(Key::F) {
            self.timeline.set_closeness(0.0, length, now);
        }
        // The rest changes the recording, and nobody could see how while the
        // crop tool is open. A8. Nor can that be while someone speaks.
        if self.speak.is_some() && pressed(Key::Escape) {
            if self.speaks() { self.throw_voice() } else { self.speak = None }
        }
        if self.is_busy() {
            return;
        }
        // The longer one first: Ctrl+Z also matches while Shift is held.
        if with(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || with(Modifiers::COMMAND, Key::Y) {
            self.step(false);
        }
        if with(Modifiers::COMMAND, Key::Z) {
            self.step(true);
        }
        // These two before the plain keys, for the same reason.
        if with(Modifiers::SHIFT, Key::C) {
            self.cut_at_markers();
        }
        if with(Modifiers::SHIFT, Key::Z) {
            self.automatic();
        }
        if with(Modifiers::SHIFT, Key::T) {
            self.add_title(now);
            // The next letter belongs into its words already.
            return;
        }
        if with(Modifiers::COMMAND, Key::A) {
            self.choose_all();
        }
        if pressed(Key::C) {
            self.cut();
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) || pressed(Key::X) {
            self.delete_chosen();
        }
        if pressed(Key::M) {
            self.marker(false);
        }
        if pressed(Key::Z) {
            self.add_zoom(now, LEAD);
        }
        if pressed(Key::T) {
            self.add_note(NoteKind::Text, now, None);
            // The next letter belongs into the text already.
            return;
        }
        for (key, kind) in [(Key::H, Kind::Highlight), (Key::B, Kind::Blur), (Key::G, Kind::Magnify)] {
            if pressed(key) {
                self.add_item(kind, now);
            }
        }
        // L5.
        for (key, (view, ..)) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4].into_iter().zip(views()) {
            if pressed(key) && self.part().is_some() && !self.locked(Lane::Camera) {
                let chosen = self.timeline.chosen.numbers(Thing::Part);
                let meant = if chosen.is_empty() { self.part().into_iter().collect() } else { chosen };
                meant.into_iter().for_each(|i| self.edit.camera.parts[i].view = view);
            }
        }
        for (key, faster) in [(Key::OpenBracket, false), (Key::CloseBracket, true)] {
            if pressed(key) {
                self.other_speed(faster);
            }
        }
        // In a text field, it only ends the typing.
        if pressed(Key::Escape) && !self.typing && self.pen.take().is_none() {
            self.timeline.chosen.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::Title;

    #[test]
    fn e22_from_marker_to_marker() {
        const S: i64 = SECOND;
        let markers = [2, 5, 8].map(|t| Marker { t: t * S, name: String::new() });
        let mut cuts = Cuts::new(&[], 10 * S);
        let go = |cuts: &Cuts, now: i64, playing, back| marker_beside(&markers, cuts, now, playing, back);
        assert_eq!(go(&cuts, 0, false, false), Some((0, 2 * S)));
        assert_eq!(go(&cuts, 2 * S, false, false), Some((1, 5 * S)), "not the one that shows already");
        assert_eq!(go(&cuts, 5 * S, false, true), Some((0, 2 * S)));
        assert_eq!((go(&cuts, 2 * S, false, true), go(&cuts, 8 * S, false, false)), (None, None));
        // While it plays, the second click on "back" must get past the marker
        // that the first one went to.
        let soon = 5 * S + S / 3;
        assert_eq!(go(&cuts, soon, false, true), Some((1, 5 * S)));
        assert_eq!(go(&cuts, soon, true, true), Some((0, 2 * S)));
        assert_eq!(go(&cuts, soon, true, false), Some((2, 8 * S)));
        // One that was cut out with its place does not count, and the others
        // are where they are in the video.
        assert!(cuts.cut_there(4 * S) && cuts.cut_there(6 * S) && cuts.remove(1));
        cuts.add_title(3 * S, Title { length: 3 * S, ..Title::default() });
        assert_eq!(go(&cuts, 2 * S, false, false), Some((2, 9 * S)));
        assert_eq!(go(&cuts, 9 * S, false, true), Some((0, 2 * S)));
    }
}

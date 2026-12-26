//! A8. Speaking while the video plays. The page for it takes the place of the
//! settings. `mic.rs` records, and the new voice takes the place of the old one there,
//! see `swoomo_project::Take`.
//!
//! While someone speaks, nothing else can be changed. The other sounds are silent:
//! without headphones, the microphone would hear them too.

use super::chosen::Thing;
use super::mic::Mic;
use super::panel::{Ask, body, thing_head};
use super::rail::Group;
use super::sound::volume;
use super::timeline::{Grown, Lane, Plan, clock, length};
use super::{Editor, Message, Open};
use crate::bar::part;
use crate::engine::{Shared, lock};
use crate::icons::{Icon, icon};
use crate::settings::Settings;
use crate::theme::{ON_PICTURE, STOP, choice, colors, cut_off, digits, dim, focus_ring, heading, labelled_wide, list_of, medium, named, segments, strong, switch, wide};
use crate::words::{bar, editor as w, why};
use eframe::egui::{self, Align2, Color32, Rect, RichText, Sense, Ui, ViewportCommand, pos2, vec2};
use std::ops::Range;
use std::time::{Duration, Instant};
use swoomo_audio::{Audio, Device, now_ns};
use swoomo_project::{ClickSound, Cuts, Edit, Take};

const COUNTDOWN: Duration = Duration::from_secs(3);
/// Whoever stops this soon has clicked by mistake.
const SHORT: i64 = 300_000_000;
/// The usual length of one part, and the shortest one.
const USUAL: i64 = 5_000_000_000;
pub(super) const LEAST: i64 = 500_000_000;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Ready,
    /// It counts down since then.
    Counting(Instant),
    Speaking,
    Saving,
}

pub struct Speak {
    stage: Stage,
    /// Only one part of the video. Otherwise it goes on from the white line.
    one: bool,
    part: Range<i64>,
    /// What is being spoken.
    place: Range<i64>,
    /// How loud the new voice will be: as loud as the one it takes the place of.
    volume: f32,
    mic: Mic,
    /// None is the microphone of the desktop.
    id: Option<String>,
    /// Why nothing can be heard.
    problem: Option<String>,
    devices: Shared<Vec<Device>>,
    /// The window closes as soon as the voice is saved.
    closing: bool,
}

/// What a button on the page asks for.
#[derive(Debug, PartialEq)]
enum Go {
    Back,
    Record,
    Stop,
    Again,
    /// Another microphone.
    Listen(Option<String>),
}

/// The other sounds while someone speaks. The old voices are never among them.
fn heard(edit: &Edit, others: bool) -> Edit {
    let mut e = edit.clone();
    e.rows.microphone.hidden = true;
    if !others {
        (e.rows.system.hidden, e.rows.music.hidden, e.click.sound) = (true, true, ClickSound::None);
    }
    e
}

fn look_for(devices: &Shared<Vec<Device>>, ctx: &egui::Context) {
    let (to, ctx) = (devices.clone(), ctx.clone());
    std::thread::spawn(move || {
        if let Ok(all) = Audio::connect().and_then(|a| a.microphones()) {
            *lock(&to) = all;
            ctx.request_repaint();
        }
    });
}

impl Speak {
    fn new(part: Range<i64>, one: bool, volume: f32, id: Option<String>, ctx: &egui::Context) -> Self {
        let devices = Shared::default();
        look_for(&devices, ctx);
        Self { stage: Stage::Ready, one, place: part.clone(), part, volume, mic: Mic::start(id.clone(), ctx.clone()), id, problem: None, devices, closing: false }
    }

    /// It counts down, records or saves. Nothing else can happen then.
    pub fn runs(&self) -> bool {
        self.stage != Stage::Ready
    }

    /// Where the new voice goes, if the white line is at `now`.
    fn planned(&self, now: i64, length: i64) -> Range<i64> {
        if self.runs() {
            self.place.clone()
        } else if self.one {
            self.part.clone()
        } else {
            // At the end: from the start, as when it plays.
            (if now >= length - SHORT { 0 } else { now })..length
        }
    }

    /// The ends of the part, after one was pulled.
    pub fn plan(&mut self, part: Range<i64>) {
        self.part = part;
    }

    /// For the timeline.
    pub fn shown(&self, now: i64, length: i64) -> Plan {
        let grown = (self.stage == Stage::Speaking || self.stage == Stage::Saving).then(|| self.mic.seen(|s| Grown { to: now.clamp(self.place.start, self.place.end), first: s.first, wave: s.wave.clone() }));
        Plan { place: self.planned(now, length), pulls: self.stage == Stage::Ready && self.one, grown }
    }

    /// How loud it is, in blocks.
    fn meter(&self, ui: &mut Ui) {
        const BLOCK: f32 = 5.5;
        let c = colors();
        let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
        let level = if self.mic.is_awake() { part(self.mic.seen(|s| s.level)) } else { 0.0 };
        b.widget_info(|| egui::WidgetInfo { value: Some(f64::from(level)), ..egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, w().speak_level) });
        let count = (r.width() / BLOCK).floor();
        let each = r.width() / count;
        for i in 0..count as u32 {
            let k = (i as f32 + 0.5) / count;
            let color = if level < k { c.track } else if k > 0.96 { c.red } else if k > 0.85 { c.yellow } else { c.green };
            ui.painter().rect_filled(Rect::from_min_size(pos2(r.left() + i as f32 * each, r.top()), vec2(each - 2.0, r.height())), 1.5, color);
        }
    }

    /// Which microphone it is, with a list of all of them.
    fn microphone(&self, ui: &mut Ui) -> Option<Go> {
        let list = lock(&self.devices).clone();
        let main = list.iter().find(|d| d.is_default).map_or(bar().like_desktop.into(), |d| (bar().like_desktop_now)(&d.name));
        // One that is not plugged in has no name.
        let now = self.id.as_ref().map_or(list.iter().find(|d| d.is_default).map_or(main.clone(), |d| d.name.clone()), |id| list.iter().find(|d| d.id == *id).map_or(bar().microphone.into(), |d| d.name.clone()));
        let c = colors();
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        ui.painter().rect_filled(rect, 9.0, c.under(&r));
        icon(ui.painter(), Icon::Microphone, rect.left_center() + vec2(18.0, 0.0), 17.0, c.text);
        let name = cut_off(ui, &now, medium(12.5), c.text, rect.width() - 70.0);
        ui.painter().galley(rect.left_center() + vec2(33.0, -name.size().y / 2.0), name, c.text);
        icon(ui.painter(), Icon::Down, rect.right_center() - vec2(18.0, 0.0), 14.0, c.text);
        named(&r, &(bar().chosen)(bar().microphone, &now), None);
        focus_ring(ui, &r, 9);
        if r.clicked() {
            look_for(&self.devices, ui.ctx());
        }
        let around = ui.spacing().menu_margin.sum().x;
        list_of(ui, &r, 5.0, |ui| {
            ui.set_width(rect.width() - around);
            ui.spacing_mut().item_spacing.y = 1.0;
            let mut go = None;
            if choice(ui, &main, self.id.is_none()).clicked() {
                go = Some(Go::Listen(None));
            }
            for d in &list {
                if choice(ui, &d.name, self.id.as_ref() == Some(&d.id)).clicked() {
                    go = Some(Go::Listen(Some(d.id.clone())));
                }
            }
            go
        }).flatten()
    }

    /// Before it begins.
    fn ready(&mut self, ui: &mut Ui, now: i64, whole: i64, others: &mut bool) -> Option<Go> {
        let mut go = self.microphone(ui);
        self.meter(ui);
        if let Some(why) = &self.problem {
            ui.add(egui::Label::new(RichText::new(why).color(colors().red)).wrap());
        }
        ui.add_space(2.0);
        heading(ui, w().speak_where);
        segments(ui, &mut self.one, &[(false, w().speak_line), (true, w().speak_part)]);
        let place = self.planned(now, whole);
        ui.label(dim(if self.one { (w().speak_between)(&clock(place.start), &clock(place.end)) } else { (w().speak_from)(&clock(place.start)) }));
        switch(ui, others, w().speak_others);
        ui.label(dim(w().speak_others_hint));
        ui.add_space(2.0);
        if ui.add_enabled_ui(self.mic.is_awake(), |ui| wide(ui, Some(Icon::Dot), w().speak_record, colors().on_accent, colors().accent)).inner.clicked() {
            go = Some(Go::Record);
        }
        ui.label(dim(w().speak_about));
        go
    }

    /// While it counts down, while someone speaks, and shortly after that.
    fn running(&self, ui: &mut Ui, now: i64) -> Option<Go> {
        let c = colors();
        let mut go = None;
        let counting = if let Stage::Counting(since) = self.stage { Some(left(since)) } else { None };
        let font = strong(30.0);
        let text = counting.map_or_else(|| clock(now.clamp(self.place.start, self.place.end) - self.place.start), |n| n.to_string());
        let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        // Digits of one width, or it would tremble.
        let wide_ = digits(&ui.painter().with_clip_rect(Rect::NOTHING), r.min, &text, &font, c.text);
        digits(ui.painter(), pos2(r.center().x - wide_ / 2.0, r.center().y), &text, &font, c.text);
        named(&b, &text, None);
        let about = match self.stage {
            Stage::Saving => w().speak_saving.to_owned(),
            Stage::Counting(_) => w().speak_soon.to_owned(),
            _ => (w().speak_left)(&length((self.place.end - now).clamp(0, self.place.end - self.place.start))),
        };
        ui.vertical_centered(|ui| ui.add(egui::Label::new(dim(about)).wrap()));
        self.meter(ui);
        ui.add_space(2.0);
        ui.add_enabled_ui(self.stage != Stage::Saving, |ui| {
            if wide(ui, Some(Icon::Stop), bar().stop, Color32::WHITE, STOP).clicked() {
                go = Some(Go::Stop);
            }
            if wide(ui, None, w().speak_again, c.text, c.raised).clicked() {
                go = Some(Go::Again);
            }
        });
        ui.label(dim(w().speak_keys));
        go
    }
}

/// How many seconds of the countdown are left.
fn left(since: Instant) -> u64 {
    (COUNTDOWN.saturating_sub(since.elapsed()).as_millis() as u64).div_ceil(1000).max(1)
}

impl Editor {
    /// A8. Opens the page: for this take, or for something new.
    pub(super) fn open_speak(&mut self, again: Option<usize>, ctx: &egui::Context) {
        let lane = if self.lanes.contains(&Lane::Own) { Lane::Own } else { Lane::Microphone };
        if self.locked(lane) {
            return;
        }
        let Some(o) = &self.open else { return };
        o.transport.pause();
        let (cuts, whole) = (&o.cuts, o.cuts.length());
        let old = again.and_then(|i| self.edit.takes.get(i));
        let place = old.map(|t| t.place(cuts)).filter(|p| !p.is_empty());
        let part = place.clone().unwrap_or_else(|| {
            let start = o.transport.now().min(whole - LEAST).max(0);
            start..(start + USUAL).min(whole)
        });
        if place.is_some() {
            o.transport.stop(part.start);
        }
        let id = lock(&self.settings).microphone_id.clone();
        self.speak = Some(Speak::new(part, place.is_some(), old.map_or(1.0, |t| t.volume), id, ctx));
        self.timeline.chosen.clear();
        self.pen = None;
        self.group = Group::Sound;
    }

    /// Whether someone speaks now, or is just about to.
    pub(super) fn speaks(&self) -> bool {
        self.speak.as_ref().is_some_and(Speak::runs)
    }

    /// Nothing about the video can be changed now.
    pub(super) fn is_busy(&self) -> bool {
        self.cropping.is_some() || self.speak.is_some()
    }

    /// The page. True if it is open.
    pub(super) fn speak_page(&mut self, ui: &mut Ui) -> bool {
        let (Some(s), Some(o)) = (&mut self.speak, &self.open) else { return false };
        let (now, whole) = (o.transport.now(), o.cuts.length());
        let mut go = ui.add_enabled_ui(!s.runs(), |ui| thing_head(ui, Icon::Microphone, colors().microphone, w().speak, None, true)).inner.map(|_| Go::Back);
        // Each has its own place: whoever speaks sees the time first, not the end of the page.
        body(ui, ("speak", s.runs()), |ui| go = if s.runs() { s.running(ui, now) } else { s.ready(ui, now, whole, &mut self.others) }.or(go.take()));
        match go {
            Some(Go::Back) => self.speak = None,
            Some(Go::Record) => self.begin_speaking(),
            Some(Go::Again) => {
                s.mic.throw();
                self.begin_speaking();
            }
            Some(Go::Stop) => self.stop_speaking(),
            Some(Go::Listen(id)) => {
                (s.mic, s.id, s.problem) = (Mic::start(id.clone(), ui.ctx().clone()), id.clone(), None);
                let done = lock(&self.settings).change(|s: &mut Settings| s.microphone_id = id);
                if let Err(e) = done {
                    self.message = Some(Message::error((w().settings_not_saved)(&why(&e))));
                }
            }
            None => {}
        }
        true
    }

    /// Counts down. The microphone records already, so that not even the first sound
    /// can be missing.
    fn begin_speaking(&mut self) {
        let (Some(s), Some(o)) = (&mut self.speak, &self.open) else { return };
        s.place = s.planned(o.transport.now(), o.cuts.length());
        o.transport.stop(s.place.start);
        s.mic.begin(self.project.voice(), o.transport.watch());
        s.stage = Stage::Counting(Instant::now());
    }

    /// What was said until now is kept.
    pub(super) fn stop_speaking(&mut self) {
        let (Some(s), Some(o)) = (&mut self.speak, &self.open) else { return };
        if s.stage == Stage::Saving {
            return;
        }
        let video = if s.stage == Stage::Speaking { o.transport.now().clamp(s.place.start, s.place.end) } else { s.place.start };
        // It is only looked at once for each picture, so the end is long past.
        let at = o.transport.when(video).unwrap_or_else(now_ns);
        if video - s.place.start < SHORT {
            return self.throw_voice();
        }
        o.transport.stop(video);
        s.place.end = video;
        s.mic.end(at, video, s.place.clone());
        s.stage = Stage::Saving;
    }

    /// What was said is gone, and the page is as before.
    pub(super) fn throw_voice(&mut self) {
        let (Some(s), Some(o)) = (&mut self.speak, &self.open) else { return };
        if !matches!(s.stage, Stage::Counting(_) | Stage::Speaking) {
            return;
        }
        s.mic.throw();
        o.transport.stop(s.place.start);
        s.stage = Stage::Ready;
    }

    /// The window is to be closed. False if that has to wait for a voice.
    pub(super) fn may_close(&mut self) -> bool {
        if matches!(self.speak, Some(Speak { stage: Stage::Speaking | Stage::Saving, .. })) {
            self.stop_speaking();
            if let Some(s) = self.speak.as_mut().filter(|s| s.stage == Stage::Saving) {
                s.closing = true;
                return false;
            }
        }
        true
    }

    /// What is heard while someone speaks.
    pub(super) fn sounds_now(&self) -> Edit {
        heard(&self.edit, self.others)
    }

    /// Does what the time asks for: play after the countdown, stop at the end, and put
    /// the voice into the video once it is saved.
    pub(super) fn follow_speak(&mut self, ctx: &egui::Context) {
        let (Some(s), Some(o)) = (&mut self.speak, &self.open) else { return };
        // Somebody has plugged in another one, or this one has gone.
        if let Some(why) = s.mic.seen(|m| m.error.clone()) {
            s.problem = Some((w().speak_failed)(&why));
        } else if s.mic.is_deaf() {
            s.problem = Some(w().speak_silent.into());
        } else if s.mic.is_awake() {
            s.problem = None;
        }
        let deaf = s.mic.is_deaf();
        match s.stage {
            Stage::Ready => {
                if deaf {
                    s.mic = Mic::start(s.id.clone(), ctx.clone());
                }
                ctx.request_repaint_after(Duration::from_secs(1));
            }
            Stage::Counting(_) if deaf => {
                self.throw_voice();
            }
            Stage::Counting(since) => {
                if since.elapsed() >= COUNTDOWN {
                    s.stage = Stage::Speaking;
                    let (from, sounds) = (s.place.start, heard(&self.edit, self.others));
                    o.play(from, &sounds);
                }
                ctx.request_repaint_after(Duration::from_millis(30));
            }
            Stage::Speaking => {
                if o.transport.now() >= s.place.end {
                    self.stop_speaking();
                } else if deaf {
                    self.message = Some(Message::error(w().speak_lost.into()));
                    self.stop_speaking();
                }
                ctx.request_repaint();
            }
            Stage::Saving => {
                match s.mic.done() {
                    Some(Ok(file)) => self.put_voice(file, ctx),
                    Some(Err(why)) => {
                        (s.stage, s.closing) = (Stage::Ready, false);
                        self.message = Some(Message::error((w().speak_failed)(&why)));
                    }
                    None => ctx.request_repaint_after(Duration::from_millis(30)),
                }
            }
        }
    }

    /// The new voice takes its place, and is chosen.
    fn put_voice(&mut self, file: String, ctx: &egui::Context) {
        let (Some(s), Some(o)) = (self.speak.take(), &self.open) else { return };
        let new = Take { volume: s.volume, ..Take::new(file, &s.place, &o.cuts) };
        let i = self.edit.add_take(new, &o.cuts);
        let row = &mut self.edit.rows.microphone;
        if row.hidden {
            // Nobody wanted to hear the recorded one, but this one must be heard.
            row.hidden = false;
            self.edit.sound.recorded = false;
        }
        o.transport.stop(s.place.start);
        self.timeline.chosen.set(Thing::Take(i));
        self.changed = Some(Instant::now());
        if s.closing {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        ctx.request_repaint();
    }

    /// Over the picture: the countdown, or that it records.
    pub(super) fn speak_over(&self, ui: &Ui, picture: Rect) {
        let Some(s) = &self.speak else { return };
        let p = ui.painter();
        match s.stage {
            Stage::Counting(since) => {
                p.circle_filled(picture.center(), 54.0, ON_PICTURE);
                p.text(picture.center(), Align2::CENTER_CENTER, left(since).to_string(), strong(54.0), Color32::WHITE);
            }
            Stage::Speaking => {
                let g = p.layout(w().speak_runs.into(), medium(12.5), Color32::WHITE, picture.width() - 60.0);
                let r = Align2::CENTER_TOP.anchor_size(pos2(picture.center().x, picture.top() + 10.0), g.size() + vec2(42.0, 12.0));
                p.rect_filled(r, r.height().min(30.0) / 2.0, ON_PICTURE);
                p.circle_filled(r.left_center() + vec2(16.0, 0.0), 4.0, STOP);
                p.galley(pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
            }
            _ => {}
        }
    }
}

/// The settings of a voice that was recorded afterwards.
pub(super) fn settings(ui: &mut Ui, edit: &mut Edit, cuts: &Cuts, i: usize, instead: bool, gone: bool) -> Option<Ask> {
    let mut ask = thing_head(ui, Icon::Microphone, colors().microphone, w().spoken, Some(w().delete_spoken), true);
    let t = &mut edit.takes[i];
    body(ui, ("take", i), |ui| {
        let place = t.place(cuts);
        ui.label(dim((w().spoken_from)(&clock(place.start), &clock(place.end))));
        if gone {
            ui.add(egui::Label::new(RichText::new(w().spoken_gone).color(colors().red)).wrap());
        }
        volume(ui, w().volume, &mut t.volume, None);
        if labelled_wide(ui, Icon::Swap, w().spoken_again).clicked() {
            ask = Some(Ask::Speak(Some(i)));
        }
        ui.label(dim(if instead { w().spoken_hint } else { w().spoken_alone }));
    });
    ask
}

impl Open {
    /// A8. Where all voices stand that were recorded afterwards.
    pub(super) fn spoken(&self, edit: &Edit) -> super::Items {
        let place = |(i, t): (usize, &Take)| Some((i, t.place(&self.cuts), 0)).filter(|p| !p.1.is_empty());
        super::Items { shown: edit.takes.iter().enumerate().filter_map(place).collect(), lines: 1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a8_nobody_hears_the_old_voice_while_speaking() {
        let mut e = Edit::default();
        e.click.sound = ClickSound::Soft;
        let quiet = heard(&e, false);
        assert!(quiet.rows.microphone.hidden && quiet.rows.system.hidden && quiet.rows.music.hidden && quiet.click.sound == ClickSound::None);
        let loud = heard(&e, true);
        assert!(loud.rows.microphone.hidden && !loud.rows.system.hidden && loud.click.sound == ClickSound::Soft);
    }
}

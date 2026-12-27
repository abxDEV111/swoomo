//! The editor: one window for one recording, in a process of its own.

mod background;
mod behind;
mod buttons;
mod camera;
mod chosen;
mod crop;
mod export;
mod hearing;
mod history;
mod item;
mod keys;
mod little;
mod looks;
mod mic;
mod music;
mod note;
mod own;
mod panel;
mod play;
mod press;
mod preview;
mod rail;
mod sizes;
mod sound;
mod speak;
mod thing;
mod thumbs;
mod timeline;
mod title;
mod tools;
mod zoom;

use crate::engine::{Shared, lock};
use crate::icons::Icon;
use crate::manage::{self, Naming, why_not};
use crate::settings::{self, NewLook, Settings};
use crate::settings_window::{self, Page, SettingsWindow};
use crate::shelf::Shelf;
use crate::update::Updates;
use crate::theme::{self, button, colors, dim, icon_button, pulled, quiet, sheet, steers, title};
use crate::words::{self, editor as w, why};
use background::Background;
use chosen::Thing;
use crop::{Cropping, Done};
use eframe::egui::{self, Color32, CursorIcon, Label, Margin, Rect, Response, RichText, Sense, Stroke, Ui, Vec2, ViewportCommand, pos2, vec2};
use export::Export;
use hearing::Hearing;
use history::History;
use item::{Items, New};
pub use background::{Recorder, be_nice};
pub use keys::key_table;
use little::Little;
use looks::{Memory, Sending};
use music::Songs;
use own::{Got, Purpose};
use panel::{Ask, Panel, Video};
use play::Transport;
use preview::{Ahead, Card, Preview, Screen, Want};
use rail::{Go, Group};
use speak::Speak;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use swoomo_export::{Course, Held, Hold, Movie, No, Quieter, Shortcut, Sounds, clear_music, clear_takes, click_alone, folder, title_whole};
use swoomo_project::{CameraLook, ClickEffect, ClickSound, Clip, Crop, CursorSource, Cuts, Edit, Effect, Kind, Motion, Note, NoteKind, Project, Row, Rows, Section, Sound, Title, Track as Heard, View, Wall, ZoomPart, voiced};
use swoomo_render::Area;
use timeline::{Act, Given, Lane, Said, Song, Timeline, Track};
use zoom::Zooms;

pub const SIZE: Vec2 = vec2(1280.0, 860.0);
/// U4. Down to here, nothing is cut off and everything can be reached.
pub const LEAST_SIZE: Vec2 = vec2(720.0, 480.0);
/// What the bars of the desktop and the title of the window may take at a screen.
const BARS: Vec2 = vec2(16.0, 90.0);
/// The heights of the row at the top and of the row of tools.
const TOP: f32 = 48.0;
const TOOLS: f32 = 46.0;
/// How wide the settings can be, and their usual width in a small window and
/// in a large one. In the narrowest, all words still fit in all languages.
const PANEL: std::ops::RangeInclusive<f32> = 284.0..=480.0;
const PANEL_USUAL: [f32; 2] = [284.0, 300.0];
/// The picture never gets smaller than this, whatever is pulled.
const PICTURE: Vec2 = vec2(320.0, 170.0);
/// One frame of a usual screen.
const DESKTOP: i64 = 16_666_667;
/// Pictures that wait for the screen while a graphics card draws. Measured
/// with `scripts/real-test.sh`, because nothing tells the program.
const QUEUE: i64 = 2;
/// Settings are saved once they have been left alone for this long.
const SAVE: Duration = Duration::from_millis(300);

/// U4. What a window of this size has room for.
#[derive(Clone, Copy)]
struct Fit {
    /// Tools and rows show their names.
    names: bool,
    /// Some things are only in the menu at the top.
    tiny: bool,
}

impl Fit {
    fn of(size: Vec2) -> Self {
        Self { names: size.x >= 1180.0, tiny: size.x < 1040.0 || size.y < 640.0 }
    }
}

/// What exists once the recording is open.
struct Open {
    movie: Arc<Movie>,
    transport: Transport,
    panel: Panel,
    /// `edit.clips`, ready to use.
    cuts: Arc<Cuts>,
    /// A3, A8. Who speaks when, and the waves of new voices.
    hearing: Hearing,
    /// A3.
    songs: Songs,
    background: Background,
    /// E21. It makes the small copy, and the preview uses it.
    copy: bool,
    /// E6. As soon as the small copy can be used.
    little: Option<Little>,
}

impl Open {
    /// The white line's moment in the recording.
    fn at(&self) -> i64 {
        self.cuts.recording(self.transport.now().min(self.cuts.length() - 1))
    }

    /// A1. How it sounds now.
    fn sounds(&self, edit: &Edit) -> Sounds {
        Sounds::new(&self.movie, edit, &self.cuts, self.quieter(edit))
    }

    /// A3. When the music gets quieter.
    fn quieter(&self, edit: &Edit) -> Option<Arc<Quieter>> {
        self.songs.quieter(&self.movie, edit, &self.cuts, &self.hearing.talks())
    }

    fn play(&self, t: i64, edit: &Edit) {
        self.transport.play(t, &self.cuts, self.sounds(edit));
    }

    /// Shows this moment, and goes on playing if it did.
    fn go_to(&self, t: i64, edit: &Edit) {
        if self.transport.playing() { self.play(t, edit) } else { self.transport.stop(t) }
    }

}

/// What decides the automatic zooms: the crop, the margin and the edge. L3: in
/// every shape of the video, they are the same.
type Around = (Option<Crop>, Option<(f32, f32)>);

pub struct Editor {
    project: Project,
    edit: Edit,
    history: History,
    timeline: Timeline,
    /// The rows that there is something for.
    lanes: Vec<Lane>,
    /// R17. Another program made the video.
    import: bool,
    /// C1. Whether it is known where the pointer was.
    knows_pointer: bool,
    /// The group of settings that shows while nothing is chosen.
    group: Group,
    /// While the crop tool is open.
    cropping: Option<Cropping>,
    /// A8. While the page to speak is open, and whether the other sounds are heard then.
    speak: Option<Speak>,
    others: bool,
    /// A8. Once: voices that were taken out the last time can go.
    tidy: bool,
    /// The list of keys is open.
    help: bool,
    /// The settings of the app, and their window while it is open.
    settings: Shared<Settings>,
    settings_window: Option<SettingsWindow>,
    /// U9. Only for the settings: nothing disturbs in the editor.
    updates: Updates,
    /// What the preview shows.
    look: Arc<Edit>,
    preview: Preview,
    screen: Screen,
    open: Option<Open>,
    /// The automatic zooms, and what they depend on.
    auto: Option<(Around, Vec<ZoomPart>)>,
    /// Z2. The zoom whose spot is being chosen in the picture.
    aiming: Option<usize>,
    /// What the picture on the screen looks at.
    looks_at: Option<((f32, f32), f32)>,
    /// Where the recorded picture stands in it.
    held: Option<Held>,
    /// E19. While the mouse draws.
    pen: Option<note::Pen>,
    /// E19, L1, L13. While someone looks for a picture or a look.
    own: own::Own,
    /// L13. While a look is saved as a file.
    sending: Sending,
    /// L13. Asks before this look is deleted.
    look_gone: Option<String>,
    /// R20.
    memory: Memory,
    export: Export,
    /// Size to draw in, and since when the window has wanted another one.
    size: Option<(u32, u32)>,
    resized: Option<Instant>,
    ahead: Ahead,
    /// The picture on the screen.
    shown: u64,
    /// A text field had the keyboard before this picture.
    typing: bool,
    /// The camera part in the settings.
    part_shown: Option<usize>,
    /// Goes on after the timeline is let go.
    resume: bool,
    changed: Option<Instant>,
    message: Option<Message>,
    /// Asks before deleting.
    deleting: bool,
    /// U8. Nobody else moves the project while it is open here.
    hold: Option<Hold>,
    /// While its name is being changed.
    naming: Option<Naming>,
    /// Where the white line goes once the recording is open again.
    back_to: Option<i64>,
    card: Option<Card>,
    /// The window has been made to fit the screen.
    placed: bool,
    stats: Option<Stats>,
}

/// What it says over the picture. An error stays until someone closes it, and a
/// note goes by itself.
struct Message {
    text: String,
    until: Option<Instant>,
    /// U10. Something went wrong that others may want to know.
    report: bool,
}

impl Message {
    fn error(text: String) -> Self {
        Self { text, until: None, report: true }
    }

    /// Nobody needs a report about a name that is taken.
    fn refused(no: &No, name: &str, new: &str) -> Self {
        Self { report: matches!(no, No::Failed(_)), ..Self::error(why_not(no, name, new)) }
    }

    /// It stays long enough to be read.
    fn note(text: impl Into<String>) -> Self {
        let text = text.into();
        let long = Duration::from_millis(3000 + 60 * text.chars().count() as u64);
        Self { until: Some(Instant::now() + long), text, report: false }
    }
}

/// Counts pictures for tests, with SWOOMO_STATS set.
struct Stats {
    since: Instant,
    last: u64,
    frames: u32,
    longest: Duration,
    at: Instant,
}

impl Stats {
    fn count(&mut self, number: u64, ahead: i64) {
        if number != self.last {
            self.longest = self.longest.max(self.at.elapsed());
            (self.last, self.at) = (number, Instant::now());
            self.frames += 1;
        }
        if self.since.elapsed() >= Duration::from_secs(1) {
            println!("preview: {:.1} pictures a second, longest wait {:.0} ms, asked {} ms ahead", self.frames as f32 / self.since.elapsed().as_secs_f32(), self.longest.as_secs_f32() * 1000.0, ahead / 1_000_000);
            (self.since, self.frames, self.longest) = (Instant::now(), 0, Duration::ZERO);
        }
    }
}

/// The settings as the preview needs them. Markers, locks and all about sounds
/// change no picture, and to crop or to choose the spot of a zoom, one has to see
/// everything. L3: also what a video of another shape leaves out.
fn shown(e: &Edit, cropping: bool, aiming: bool) -> Edit {
    let hidden = |r: Row| Row { hidden: r.hidden, locked: false };
    let rows = Rows { zoom: hidden(e.rows.zoom), camera: hidden(e.rows.camera), items: hidden(e.rows.items), notes: hidden(e.rows.notes), keys: hidden(e.rows.keys), ..Rows::default() };
    let shape = e.shape.filter(|_| !(cropping || aiming && e.fill));
    let clips = e.clips.iter().map(|c| Clip { volume: 1.0, ..c.clone() }).collect();
    let e = Edit { rows, shape, clips, sound: Sound::default(), takes: vec![], music: None, click: ClickEffect { sound: ClickSound::None, volume: 0.0, ..e.click }, markers: vec![], zooms: if cropping || aiming { Some(vec![]) } else { e.zooms.clone() }, ..e.clone() };
    if !cropping {
        return e;
    }
    // E20. Without the title cards, the video counts in running time.
    let (camera, clips) = (CameraLook::hidden(), e.clips.iter().filter(|c| !c.is_card()).cloned().collect::<Vec<Clip>>());
    let rows = Rows { keys: Row { hidden: true, locked: false }, ..e.rows };
    Edit { rows, crop: None, frame: None, camera, clips, items: vec![], notes: vec![], click: ClickEffect { kind: Effect::None, ..e.click }, ..e }
}

/// U1. What stands between two parts of the window. It can be pulled, and shows
/// this with a short line in its middle.
fn border(ui: &Ui, place: Rect, look: CursorIcon, name: &str) -> Response {
    let r = ui.interact(place, ui.scope_id().with(name), Sense::click_and_drag()).on_hover_cursor(look);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, name));
    let long = if place.width() > place.height() { vec2(44.0, 4.0) } else { vec2(4.0, 44.0) };
    ui.painter().rect_filled(Rect::from_center_size(place.center(), long), 2.0, if r.hovered() || r.dragged() { colors().dim } else { colors().track });
    if r.dragged() { r } else { r.on_hover_text(name) }
}

impl Editor {
    pub fn new(cc: &eframe::CreationContext, path: &Path) -> anyhow::Result<Self> {
        let settings: Shared<Settings> = Arc::new(Mutex::new(Settings::load()));
        theme::style(&cc.egui_ctx, lock(&settings).theme);
        crate::places::watch(&cc.egui_ctx);
        let (mine, ctx) = (settings.clone(), cc.egui_ctx.clone());
        settings::watch(move |s| {
            *lock(&mine) = s;
            ctx.request_repaint();
        });
        let project = Project::open(path)?;
        // Broken settings must not lock anyone out of a recording.
        let (edit, message) = match project.load_edit() {
            Ok(e) => (e, None),
            Err(e) => (Edit::default(), Some(Message::error((w().broken_settings)(&why(&e))))),
        };
        // Until the recording is open. Then nothing jumps.
        let (notes, items) = (!edit.notes.is_empty(), !edit.items.is_empty());
        let (lanes, import, knows_pointer) = project.load().map_or((vec![], false, true), |r| {
            let has = |what: fn(&Section) -> bool| r.sections.iter().any(what);
            let import = r.import.is_some();
            (timeline::lanes(notes, items, r.keys, has(|s| s.camera.is_some()), has(|s| s.microphone.is_some()), has(|s| s.system.is_some()), import), import, r.cursor == CursorSource::Separate)
        });
        let card = cc.wgpu_render_state.as_ref().map(|g| (g.device.clone(), g.queue.clone()));
        let preview = Preview::start(project.clone(), card.clone(), cc.egui_ctx.clone());
        let hold = swoomo_export::hold(project.dir());
        // A3. Music that was taken out the last time is large. With broken settings,
        // nobody knows which one that is.
        if message.is_none() && hold.is_some() {
            let (folder, used) = (project.music(), edit.music.as_ref().map(|m| m.file.clone()));
            std::thread::spawn(move || clear_music(&folder, used.as_deref()));
        }
        let tidy = message.is_none() && hold.is_some();
        let now = Instant::now();
        let memory = Memory::start(Shelf::open(), &project.pictures(), &edit, import);
        Ok(Self {
            look: Arc::new(shown(&edit, false, false)),
            history: History::new(edit.clone()),
            timeline: Timeline::default(),
            lanes,
            import,
            knows_pointer,
            group: Group::default(),
            cropping: None,
            speak: None,
            others: false,
            tidy,
            help: false,
            settings,
            settings_window: None,
            updates: Updates::start(&cc.egui_ctx, None, None),
            project,
            edit,
            preview,
            screen: Screen::default(),
            open: None,
            auto: None,
            aiming: None,
            looks_at: None,
            held: None,
            pen: None,
            own: own::Own::default(),
            sending: Sending::default(),
            look_gone: None,
            memory,
            export: Export::default(),
            size: None,
            resized: None,
            ahead: Ahead::default(),
            shown: 0,
            typing: false,
            part_shown: None,
            resume: false,
            changed: None,
            message,
            deleting: false,
            hold,
            naming: None,
            back_to: None,
            card,
            placed: false,
            stats: std::env::var_os("SWOOMO_STATS").map(|_| Stats { since: now, last: 0, frames: 0, longest: Duration::ZERO, at: now }),
        })
    }

    fn name(&self) -> String {
        self.project.dir().file_stem().unwrap_or_default().to_string_lossy().into_owned()
    }

    /// The spot in the middle of what shows, and how much larger it is than all
    /// of the recording would be. For new things in the picture.
    fn looks_at(&self) -> Option<((f32, f32), f32)> {
        let (o, (spot, level)) = (self.open.as_ref()?, self.looks_at?);
        Some((spot, level / o.movie.closer(&self.edit)))
    }

    /// U8. Whether the project can get another name now.
    fn can_rename(&self) -> bool {
        self.open.is_some() && !self.is_busy() && !self.export.is_open()
    }

    /// U8. Gives the project's folder another name, and opens the recording again
    /// from there. Everything else stays as it is, also what can be undone.
    fn rename(&mut self, new: &str, ctx: &egui::Context) {
        self.save();
        self.hold = None;
        let done = manage::rename(self.project.dir(), new);
        match done {
            Ok(p) => {
                self.project = p;
                (self.naming, self.message) = (None, None);
                self.back_to = self.open.take().map(|o| o.transport.now());
                self.preview = Preview::start(self.project.clone(), self.card.clone(), ctx.clone());
                self.memory.finish();
                self.memory = Memory::start(Shelf::open(), &self.project.pictures(), &self.edit, self.import);
                ctx.send_viewport_cmd(ViewportCommand::Title(format!("{} - Swoomo", self.name())));
            }
            Err(no) => {
                self.message = Some(Message::refused(&no, &self.name(), new));
                if let Some(n) = &mut self.naming {
                    n.refuse();
                }
            }
        }
        self.hold = swoomo_export::hold(self.project.dir());
    }

    /// U8. To the trash, or for good if there is none. Then the window closes.
    fn throw_away(&mut self, ctx: &egui::Context) {
        // It can come back from there, with all changes.
        self.save();
        self.speak = None;
        self.hold = None;
        let done = match manage::throw_away(self.project.dir()) {
            Ok(Some(_)) => Ok(()),
            Ok(None) => crate::engine::delete(self.project.dir()).map_err(|e| why(&e)),
            Err(no) => Err(why_not(&no, &self.name(), "")),
        };
        match done {
            Ok(()) => {
                self.changed = None;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Err(why) => {
                self.message = Some(Message::error(why));
                self.hold = swoomo_export::hold(self.project.dir());
            }
        }
    }

    fn save(&mut self) {
        if self.changed.take().is_none() {
            return;
        }
        if let Err(e) = self.project.save_edit(&self.edit) {
            self.message = Some(Message::error((w().not_saved)(&why(&e))));
        }
        self.memory.follow(&self.edit);
    }

    fn open_settings(&mut self) {
        self.settings_window = Some(SettingsWindow::new(Page::General, self.updates.clone()));
    }

    fn play_or_pause(&mut self) {
        if self.speaks() {
            return self.stop_speaking();
        }
        let Some(o) = &self.open else { return };
        if o.transport.playing() {
            return o.transport.pause();
        }
        let now = o.transport.now();
        // At the end: from the start.
        o.play(if now >= o.cuts.length() - 50_000_000 { 0 } else { now }, &self.edit);
    }

    /// Shows another moment, and goes on playing if it did.
    fn jump(&self, t: i64) {
        // A8. Whoever speaks needs the video as it goes.
        if let Some(o) = self.open.as_ref().filter(|_| !self.speaks()) {
            o.go_to(t.clamp(0, o.cuts.length()), &self.edit);
        }
    }

    /// Uses other cuts. The same moment stays on the screen.
    fn set_cuts(&mut self, cuts: Cuts) {
        let Some(o) = &mut self.open else { return };
        self.edit.clips = cuts.to_clips();
        if cuts == *o.cuts {
            return;
        }
        let (at, same) = (cuts.follow(&o.cuts, o.transport.now()), cuts.same_times(&o.cuts));
        o.cuts = Arc::new(cuts);
        // A1, E20. Another look of a title card must not interrupt the sound, and
        // neither must another volume.
        if !same {
            o.go_to(at, &self.edit);
        }
    }

    /// E20. Shows all of this title card, after a change. Not while it plays.
    fn show_title(&self, i: usize) {
        if let Some(o) = self.open.as_ref().filter(|o| !o.transport.playing() && o.cuts.clips().get(i).is_some_and(Clip::is_card)) {
            let whole = title_whole(&o.cuts, i);
            self.jump(o.transport.now().clamp(whole.start, whole.end));
        }
    }

    /// Z3. All zooms as they are now.
    fn zooms(&mut self) -> Zooms {
        let Some(o) = &self.open else { return Zooms::default() };
        let closer = o.movie.closer(&self.edit);
        if let Some(z) = &self.edit.zooms {
            return Zooms { closer, ..Zooms::new(z.clone(), self.edit.auto_zoom, &o.cuts) };
        }
        let e = &self.edit;
        let around = (e.crop, e.frame.as_ref().map(|f| (f.padding, f.inset)));
        if self.auto.as_ref().is_none_or(|a| a.0 != around) {
            self.auto = Some((around, o.movie.zooms(e)));
        }
        Zooms { closer, ..Zooms::new(self.auto.as_ref().map_or(vec![], |a| a.1.clone()), e.auto_zoom, &o.cuts) }
    }

    /// Z3. From here on, all zooms are as someone left them. If one starts at
    /// another moment, the camera first looks at where the pointer is then.
    fn set_zooms(&mut self, mut all: Vec<ZoomPart>, moved: Option<usize>) {
        if let (Some(i), Some(o)) = (moved, &self.open)
            && let Some(place) = Zooms::new(all.clone(), self.edit.auto_zoom, &o.cuts).place(i)
            && !all[i].stay
            && let Some(spot) = o.movie.pointer_at(o.cuts.recording(zoom::arrives(place, &o.cuts)))
        {
            (all[i].x, all[i].y) = spot;
        }
        self.edit.zooms = Some(all);
    }

    /// Z2. The chosen zoom, if it stays at a spot and shows at the white line.
    fn aims(&mut self, playing: bool) -> Option<usize> {
        let Some(Thing::Zoom(i)) = self.timeline.chosen.only() else { return None };
        if playing || self.cropping.is_some() || self.edit.rows.zoom.hidden {
            return None;
        }
        let zooms = self.zooms();
        let (o, stays) = (self.open.as_ref()?, zooms.all.get(i)?.stay);
        // E20. Under a title card, nobody could see it.
        let now = Some(o.transport.now()).filter(|t| o.cuts.card_at(*t).is_none())?;
        zooms.place(i).filter(|r| stays && r.start <= now && now <= r.end).map(|_| i)
    }

    /// E9, E10. Where highlights and masks stand in the video.
    fn items(&self) -> Items {
        self.open.as_ref().map_or_else(Items::default, |o| Items::new(&self.edit.items, &o.cuts))
    }

    /// E18, E19. Where texts and shapes stand in the video.
    fn written(&self) -> Items {
        self.open.as_ref().map_or_else(Items::default, |o| Items::of(self.edit.notes.iter().map(|n| (n.start, n.end)), &o.cuts))
    }

    /// C10. Where the pressed shortcuts stand in the video, also hidden ones.
    fn pressed(&self) -> Vec<Shortcut> {
        self.open.as_ref().map_or_else(Vec::new, |o| swoomo_export::shortcuts(o.movie.presses(), &self.edit, &o.cuts))
    }

    /// C10. Presses that show as one can become two, or the other way round. What
    /// is chosen follows.
    fn follow_keys(&mut self, all: &[Shortcut]) {
        let now = |i: usize| all.iter().find(|k| k.presses.iter().any(|p| p.0 == i)).map(|k| k.number);
        let is = |i: usize| all.iter().any(|k| k.number == i);
        if self.timeline.chosen.numbers(Thing::Key).into_iter().all(is) {
            return;
        }
        let was = std::mem::take(&mut self.timeline.chosen);
        let follow = |t| if let Thing::Key(i) = t { now(i).map(Thing::Key) } else { Some(t) };
        self.timeline.chosen.add(was.all().filter_map(follow));
    }

    /// U1. They have a row as soon as there is one.
    fn follow_items(&mut self) {
        // A8. A recording without a microphone gets a row as soon as someone speaks.
        if let Some(o) = &self.open {
            let voice = !self.edit.takes.is_empty() || self.speak.is_some();
            let there = self.lanes.iter().any(|l| matches!(l, Lane::Microphone | Lane::Own));
            if voice && !there {
                let at = self.lanes.iter().position(|l| matches!(l, Lane::Sound | Lane::Music)).unwrap_or(self.lanes.len());
                self.lanes.insert(at, Lane::Microphone);
            } else if !voice && !o.movie.has_sound(Heard::Microphone) {
                self.lanes.retain(|l| *l != Lane::Microphone);
            }
        }
        // A3. The music is below everything else.
        self.lanes.retain(|l| *l != Lane::Music);
        if self.edit.music.is_some() {
            self.lanes.push(Lane::Music);
        }
        // The highlights first, so that the texts come above them.
        for (lane, wanted) in [(Lane::Items, !self.edit.items.is_empty()), (Lane::Notes, !self.edit.notes.is_empty())] {
            match self.lanes.iter().position(|l| *l == lane) {
                Some(i) if !wanted => drop(self.lanes.remove(i)),
                None if wanted => {
                    let after = self.lanes.iter().position(|l| *l == Lane::Zoom).map_or(0, |i| i + 1);
                    let after = after + usize::from(lane == Lane::Items && self.lanes.contains(&Lane::Notes));
                    self.lanes.insert(after, lane);
                }
                _ => {}
            }
        }
    }

    /// E18, E19. Whether texts and shapes can be changed in the picture.
    fn can_write(&self) -> bool {
        let row = self.edit.rows.notes;
        !self.is_busy() && !row.hidden && !row.locked && self.open.as_ref().is_some_and(|o| !o.transport.playing())
    }

    /// E18, E19. Texts and shapes in the picture: drawing, moving the chosen one,
    /// and choosing another with a click. True if they took the click.
    fn write_over(&mut self, ui: &mut Ui, place: Rect, canvas: &Response, movie: &Movie, notes: &[(usize, Rect)]) -> bool {
        if !self.can_write() {
            self.pen = None;
            return false;
        }
        let on = note::On { place, held: self.held.as_ref(), canvas: movie.canvas(&self.edit) };
        let chosen = self.drawing();
        if let Some(pen) = &mut self.pen {
            // Something else was chosen meanwhile.
            if chosen.is_none() && !self.timeline.chosen.is_empty() {
                self.pen = None;
                return false;
            }
            let look = chosen.map_or_else(|| Note::new(NoteKind::Drawing, 1.0), |i| self.edit.notes[i].clone());
            let moves = chosen.map_or(on.held.is_some(), |_| look.moves);
            let line = pen.over(ui, &on, look.color, look.line * if moves { on.held.map_or(1.0, |h| h.level) } else { 1.0 });
            let (Some(line), Some(field)) = (line, on.field(moves)) else { return true };
            let i = chosen.unwrap_or_else(|| {
                let Some(o) = &self.open else { return 0 };
                let New { time, later, .. } = item::new_place(Kind::Highlight, o.transport.now(), &o.cuts);
                // What was just drawn must be there at once.
                let comes = if later { Motion::None } else { Motion::Fade };
                self.edit.notes.push(Note { start: time.start, end: time.end, moves, x: 0.0, y: 0.0, width: 0.0, height: 0.0, comes, ..look });
                self.edit.notes.len() - 1
            });
            note::add_line(&mut self.edit.notes[i], &line, field);
            self.timeline.chosen.set(Thing::Note(i));
            return true;
        }
        let mut write = false;
        if let Some(Thing::Note(i)) = self.timeline.chosen.only()
            && let Some((_, drawn)) = notes.iter().find(|n| n.0 == i)
            && let Some(n) = self.edit.notes.get_mut(i)
        {
            write = note::over(ui, &on, n, *drawn) && n.kind == NoteKind::Text;
        }
        for (i, r) in notes {
            if let Some(n) = self.edit.notes.get(*i) {
                theme::named(&ui.interact(*r, ui.scope_id().with(("note there", i)), Sense::hover()), &(w().note_there)(&note::look(n).1), None);
            }
        }
        let over = canvas.hover_pos().and_then(|p| note::at(&self.edit.notes, notes, &on, p));
        if over.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let hit = over.filter(|_| canvas.clicked());
        if let Some(i) = hit {
            self.timeline.chosen.clear();
            self.timeline.chosen.set(Thing::Note(i));
        }
        if let Some(o) = self.open.as_mut().filter(|_| write || hit.is_some() && canvas.double_clicked()) {
            o.panel.writing = true;
        }
        hit.is_some()
    }

    /// E20. The same for the words of the title card that shows, in `drawn`.
    fn write_title(&mut self, ui: &mut Ui, place: Rect, canvas: &Response, movie: &Movie, i: usize, drawn: Rect) -> bool {
        let Some(o) = self.open.as_ref().filter(|o| !o.transport.playing() && !self.edit.rows.video.locked) else { return false };
        // The picture may be one from before the last change.
        let Some(was) = o.cuts.clips().get(i).and_then(|c| c.title.clone()) else { return false };
        let on = note::On { place, held: None, canvas: movie.canvas(&self.edit) };
        let (mut new, mut cuts, mut write) = (was.clone(), (*o.cuts).clone(), false);
        if self.timeline.chosen.only() == Some(Thing::Clip(i)) {
            write = note::over(ui, &on, &mut new.text, drawn);
        }
        theme::named(&ui.interact(drawn, ui.scope_id().with(("title there", i)), Sense::hover()), &(w().note_there)(&new.text.words), None);
        let hit = canvas.hover_pos().is_some_and(|p| drawn.contains(p));
        if hit {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let hit = hit && canvas.clicked();
        if hit {
            self.timeline.chosen.clear();
            self.timeline.chosen.set(Thing::Clip(i));
        }
        if new != was {
            cuts.set_title(i, new);
            self.set_cuts(cuts);
        }
        if let Some(o) = self.open.as_mut().filter(|_| write || hit && canvas.double_clicked()) {
            o.panel.writing = true;
        }
        hit
    }

    /// E9, E10. The chosen one, if it is there at the white line and can be
    /// changed in the picture.
    fn places(&self) -> Option<usize> {
        let (Some(Thing::Item(i)), Some(o)) = (self.timeline.chosen.only(), &self.open) else { return None };
        let row = self.edit.rows.items;
        if o.transport.playing() || row.hidden || row.locked || i >= self.edit.items.len() {
            return None;
        }
        let now = o.transport.now();
        self.items().place(i).filter(|r| r.start <= now && now <= r.end).map(|_| i)
    }

    /// U1. Names of the rows that would be in the video if they were not hidden,
    /// and of those that are muted.
    fn left_out(&mut self) -> [Vec<String>; 2] {
        let (zooms, items, notes) = (!self.zooms().shown.is_empty(), !self.items().shown.is_empty(), !self.written().shown.is_empty());
        let keys = self.pressed().iter().any(|k| !k.hidden);
        let e = &self.edit;
        let there = |l: &Lane| match l {
            Lane::Zoom => zooms,
            Lane::Items => items,
            Lane::Notes => notes,
            Lane::Keys => keys,
            Lane::Camera => e.camera.parts.iter().any(|p| p.view != View::Screen),
            _ => true,
        };
        let (muted, hidden): (Vec<&Lane>, _) = self.lanes.iter().filter(|l| l.of(&e.rows).hidden && there(l)).partition(|l| l.is_sound());
        [hidden, muted].map(|all| all.into_iter().map(|l| l.name().into()).collect())
    }

    fn canvas(&mut self, ui: &mut Ui, frame: &eframe::Frame, tiny: bool) {
        let area = ui.available_rect_before_wrap().shrink(if tiny { 10.0 } else { 16.0 });
        let movie = match self.preview.movie() {
            Some(Ok(m)) => m,
            Some(Err(why)) => return middle(ui, area, colors().red, &(w().recording_broken)(&why)),
            None => return drop(ui.put(Rect::from_center_size(area.center(), Vec2::splat(28.0)), egui::Spinner::new().size(28.0).color(colors().accent))),
        };
        let (width, height) = movie.size(&self.look, None);
        let k = (area.width() / width as f32).min(area.height() / height as f32);
        let ppp = ui.ctx().pixels_per_point();
        // Whole pixels, so the picture is not blurred by half of one.
        let whole = |v: f32| (v * ppp / 2.0).round() * 2.0 / ppp;
        let size = vec2(whole(width as f32 * k), whole(height as f32 * k));
        let corner = area.center() - size / 2.0;
        let place = Rect::from_min_size(pos2((corner.x * ppp).round() / ppp, (corner.y * ppp).round() / ppp), size);
        let pixels = ((size.x * ppp).round() as u32, (size.y * ppp).round() as u32);
        let uncropped = movie.shape(None);
        self.follow_size(ui.ctx(), pixels);

        let copy = lock(&self.settings).small_copy;
        let o = self.open.get_or_insert_with(|| {
            self.lanes = timeline::lanes(!self.edit.notes.is_empty(), !self.edit.items.is_empty(), !movie.presses().is_empty(), movie.has_camera(), movie.has_sound(Heard::Microphone), movie.has_sound(Heard::System), movie.is_import());
            let background = Background::start(movie.clone(), copy, ui.ctx().clone());
            // E18. Looking for all fonts takes a moment.
            let notes = movie.notes().clone();
            std::thread::spawn(move || notes.prepare());
            if std::mem::take(&mut self.tidy) {
                let (movie, voices, takes) = (movie.clone(), self.project.voice(), self.edit.takes.clone());
                std::thread::spawn(move || {
                    let copies = swoomo_control::cache_folder().ok().and_then(|c| folder(&movie, &c));
                    clear_takes(&voices, copies.as_deref(), &takes);
                });
            }
            let o = Open {
                transport: Transport::new(movie.clone()),
                panel: Panel::new(ui.ctx(), &movie, &self.edit, self.project.pictures()),
                cuts: Arc::new(movie.cuts(&self.edit)),
                hearing: Hearing::start(movie.clone(), ui.ctx().clone()),
                songs: Songs::default(),
                movie: movie.clone(),
                background,
                copy,
                little: None,
            };
            // Plays by itself in tests without a keyboard.
            if std::env::var_os("SWOOMO_STATS").is_some_and(|v| v == "play") {
                o.play(0, &self.edit);
            }
            if let Some(t) = self.back_to.take() {
                o.transport.stop(t);
            }
            o
        });
        // Switched on or off in the settings.
        if o.copy != copy {
            (o.background, o.copy, o.little) = (Background::start(movie.clone(), copy, ui.ctx().clone()), copy, None);
        }
        o.background.tell(o.at(), o.transport.playing() || self.export.is_working());
        o.hearing.tell(&self.edit);
        o.songs.follow(&movie, &self.edit, ui.ctx());
        if o.little.is_none()
            && let Some(small) = o.background.small()
        {
            self.preview.use_small(copy.then(|| small.clone()));
            o.little = Some(Little::start(movie.clone(), small, ui.ctx().clone()));
        }
        let now = o.transport.now();
        let mut t = now;
        if o.transport.playing() {
            let end = o.cuts.length();
            if t >= end {
                // A8. Whoever speaks is stopped by `follow_speak`.
                if !self.speak.as_ref().is_some_and(Speak::runs) {
                    o.transport.stop(end);
                }
                t = end;
            } else {
                t = (t + self.ahead.ns).min(end);
            }
            ui.ctx().request_repaint();
        }
        let t = t.min(o.cuts.length() - 1);
        let asked = if self.cropping.is_some() { o.cuts.run_under(t) } else { t };
        // L3. The frame of a zoom then has the shape of the video.
        let through = self.edit.shape.filter(|_| self.aiming.is_some() && self.look.shape.is_none());
        self.preview.ask(Want { edit: self.look.clone(), through, size: self.size.unwrap_or(pixels), t: asked, playing: o.transport.playing() });
        let (mut small, mut ground, mut held, mut notes, mut title) = (None, None, None, vec![], None);
        if let Some(d) = self.preview.picture() {
            (small, ground, held, self.looks_at) = (d.small, d.ground, d.held, Some(d.looks_at));
            let there = |(i, a): &(usize, Area)| (*i, Rect::from_min_size(place.min + vec2(a.x, a.y) * size, vec2(a.width, a.height) * size));
            notes = d.notes.iter().map(there).collect();
            title = d.title.as_ref().map(there);
            if let Some(id) = self.screen.texture(&d, ui.ctx(), frame) {
                egui::Image::new((id, size)).paint_at(ui, place);
            }
            if d.number != self.shown
                && t > now
                && let Some(since) = d.asked
            {
                // It leaves this window one frame from now, and the desktop
                // needs one more to put all windows together.
                let one = (ui.input(|i| i.stable_dt).min(0.1) * 1e9) as i64;
                let queue = if frame.wgpu_render_state().is_some() { QUEUE * one.min(DESKTOP) } else { 0 };
                self.ahead.learn(since.elapsed().as_nanos() as i64 + one + queue + DESKTOP);
            }
            self.shown = d.number;
            if let Some(s) = &mut self.stats {
                s.count(d.number, self.ahead.ns);
            }
        }
        self.held = held;
        if let Some(why) = self.preview.error() {
            middle(ui, area, colors().red, &(w().preview_stopped)(&why));
        }
        if let Some(c) = &mut self.cropping {
            return c.over(ui, place, uncropped);
        }
        let canvas = ui.interact(place, ui.scope_id().with("canvas"), Sense::click());
        if self.speak.is_some() {
            // A click would be a mistake while someone speaks.
            if canvas.clicked() && !self.speaks() {
                self.play_or_pause();
            }
            return self.speak_over(ui, place);
        }
        if let Some(i) = self.aiming {
            let Some(z) = self.edit.zooms.as_mut().and_then(|z| z.get_mut(i)) else { return };
            // Until the picture shows everything.
            let Some(g) = ground else { return };
            let before = *z;
            zoom::over(ui, place, &canvas, &g, z);
            if *z != before {
                z.auto = false;
                self.changed = Some(Instant::now());
                ui.ctx().request_repaint();
            }
            return;
        }
        // The box was drawn after the picture, so it gets the mouse first.
        let before = self.edit.camera.clone();
        let part = self.edit.camera.at(o.at());
        let on_box = small.filter(|_| !self.edit.rows.camera.locked).is_some_and(|s| camera::over(ui, place, &movie, &mut self.edit, part, s));
        // And one that was chosen before the camera.
        let (was, words) = (self.edit.items.clone(), self.edit.notes.clone());
        if let (Some(i), Some(h)) = (self.places(), &held) {
            item::over(ui, place, h, uncropped, &mut self.edit.items[i]);
        }
        let clips = self.edit.clips.clone();
        let on_note = match title {
            Some((i, r)) => self.write_title(ui, place, &canvas, &movie, i, r),
            None => self.write_over(ui, place, &canvas, &movie, &notes),
        };
        if self.edit.camera != before || self.edit.items != was || self.edit.notes != words || self.edit.clips != clips {
            self.changed = Some(Instant::now());
            ui.ctx().request_repaint();
        }
        if canvas.clicked() && !on_note || on_box {
            self.play_or_pause();
        }
    }

    /// Waits until the window has its new size, and stretches meanwhile.
    fn follow_size(&mut self, ctx: &egui::Context, now: (u32, u32)) {
        const REST: Duration = Duration::from_millis(150);
        let same = self.size.is_none_or(|s| s == now);
        if same || self.resized.get_or_insert_with(Instant::now).elapsed() > REST {
            (self.size, self.resized) = (Some(now), None);
        } else {
            ctx.request_repaint_after(REST);
        }
    }

    /// The row of tools and the timeline.
    fn bottom(&mut self, ui: &mut Ui, fit: Fit) {
        let Some((movie, playing)) = self.open.as_ref().map(|o| (o.movie.clone(), o.transport.playing())) else { return };
        let all = ui.max_rect();
        let tools = all.with_max_y(all.top() + TOOLS);
        ui.scope_builder(egui::UiBuilder::new().max_rect(tools.shrink2(vec2(if fit.tiny { 8.0 } else { 14.0 }, 0.0))), |ui| self.tools(ui, playing, fit.names));
        ui.painter().hline(all.x_range(), tools.bottom(), Stroke::new(1.0, colors().line));
        // The buttons may have changed something.
        self.follow_items();
        let (zooms, items, written) = (self.zooms(), self.items(), self.written());
        let (automatic, pressed) = (self.has_automatic(), self.pressed());
        self.follow_keys(&pressed);
        let Some(o) = &self.open else { return };
        let (cuts, now, frozen) = (o.cuts.clone(), o.transport.now(), self.is_busy());
        let filmed = movie.filmed(i64::from(self.edit.camera.delay) * 1_000_000);
        let camera = movie.has_camera().then_some(Track { parts: &self.edit.camera.parts, filmed: &filmed });
        let song = self.edit.music.as_ref().map(|m| Song { course: Course::of(m, &cuts, o.quieter(&self.edit)), volume: m.volume, tune: o.songs.tune() });
        let spoken = o.spoken(&self.edit);
        let said = Said {
            pieces: voiced(&self.edit.takes, &cuts),
            rooms: (0..self.edit.takes.len()).map(|i| self.edit.take_room(i, &cuts)).collect(),
            waves: self.edit.takes.iter().map(|t| o.hearing.take_wave(&t.file)).collect(),
            recorded: movie.has_sound(Heard::Microphone),
            plan: self.speak.as_ref().map(|s| s.shown(now, cuts.length())),
        };
        let given = Given { song, spoken: &spoken, takes: &self.edit.takes, said: &said, cuts: &cuts, now: now.min(cuts.length()), playing, zooms: &zooms, items: &items, kinds: &self.edit.items, written: &written, notes: &self.edit.notes, keys: &pressed, presses: movie.presses(), clicks: movie.clicks(), markers: &self.edit.markers, camera, lanes: &self.lanes, rows: self.edit.rows, automatic, little: o.little.as_ref(), shape: movie.shape(self.edit.crop), waves: o.background.waves(), sound: self.edit.sound, small: !fit.names, frozen };
        let act = ui.scope_builder(egui::UiBuilder::new().max_rect(all.with_min_y(tools.bottom() + 1.0)), |ui| self.timeline.show(ui, &given)).inner;
        if let Some(l) = &o.little {
            l.finish(self.edit.crop);
        }
        if let Some(Act::Sound(_)) = act {
            self.group = Group::Sound;
        }
        if self.speaks() {
            return;
        }
        match act {
            Some(Act::To(t, true)) => {
                self.resume |= o.transport.playing();
                o.transport.stop(t);
            }
            Some(Act::To(t, false) | Act::Sound(t)) => {
                if std::mem::take(&mut self.resume) || o.transport.playing() {
                    o.play(t.clamp(0, cuts.length()), &self.edit);
                } else {
                    o.transport.stop(t);
                }
            }
            Some(Act::AddZoom(t)) => self.add_zoom(t, 0),
            Some(Act::Zooms(all, moved)) => self.set_zooms(all, moved),
            Some(Act::Item(i, to)) => {
                // Only the end that moved. The other one may lie in a cut.
                if let Some(was) = items.place(i) {
                    let v = &mut self.edit.items[i];
                    if to.start != was.start {
                        v.start = cuts.recording_start(to.start);
                    }
                    if to.end != was.end {
                        v.end = cuts.recording_end(to.end);
                    }
                }
            }
            Some(Act::Note(i, to)) => {
                if let Some(was) = written.place(i) {
                    let n = &mut self.edit.notes[i];
                    if to.start != was.start {
                        n.start = cuts.recording_start(to.start);
                    }
                    if to.end != was.end {
                        n.end = cuts.recording_end(to.end);
                    }
                }
            }
            Some(Act::Key(i, to)) => {
                if let Some(was) = pressed.iter().find(|k| k.number == i).map(|k| &k.place) {
                    self.edit.pressed.change(movie.presses()[i].t, |k| {
                        if to.start != was.start {
                            k.start = Some(cuts.recording_start(to.start));
                        }
                        if to.end != was.end {
                            k.end = Some(cuts.recording_end(to.end));
                        }
                    });
                }
            }
            Some(Act::Take(i, to)) => {
                if let Some(t) = self.edit.takes.get_mut(i) {
                    t.put(&to, &cuts);
                }
            }
            Some(Act::Plan(to, at)) => {
                if let Some(s) = &mut self.speak {
                    s.plan(to);
                }
                o.transport.stop(at);
            }
            Some(Act::Music(to)) => {
                if let Some(m) = &mut self.edit.music {
                    m.put(&to, &cuts);
                }
            }
            Some(Act::Row(lane, row)) => self.set_row(lane, row),
            Some(Act::NextMarker(back)) => self.next_marker(back),
            Some(Act::Automatic) => self.automatic(),
            Some(Act::Edge { clip, start, to }) => {
                let mut c = (*cuts).clone();
                if start { c.set_start(clip, to) } else { c.set_end(clip, to) }
                // The picture right at the edge that moves.
                let at = if start { c.place(clip).start } else { c.place(clip).end - 1_000_000 };
                o.transport.stop(now);
                self.set_cuts(c);
                self.jump(at);
            }
            Some(Act::BringBack(i)) => {
                let mut c = (*cuts).clone();
                c.bring_back(i);
                self.timeline.chosen.clear();
                self.set_cuts(c);
            }
            Some(Act::TitleLength(i, length)) => {
                let mut c = (*cuts).clone();
                if let Some(title) = c.clips()[i].title.clone() {
                    c.set_title(i, Title { length, ..title });
                }
                o.transport.stop(now);
                self.set_cuts(c);
                self.jump(title_whole(self.open.as_ref().map_or(&cuts, |o| &o.cuts), i).start);
            }
            Some(Act::MoveTitle(i, t)) => {
                let mut c = (*cuts).clone();
                let i = c.move_title(i, t);
                let there = title_whole(&c, i).start;
                self.set_cuts(c);
                self.timeline.chosen.set(Thing::Clip(i));
                if !playing {
                    self.jump(there);
                }
            }
            Some(Act::Marker(i, t)) => self.edit.markers[i].t = t,
            Some(Act::Part { before, i, to }) => {
                let now = self.edit.camera.move_start(before, i, to);
                // Parts in between have gone, so the numbers are others.
                if now != i {
                    self.timeline.chosen.clear();
                }
            }
            None => {}
        }
    }

    /// U1. The settings: of what is chosen, or else one group of them.
    fn side(&mut self, ui: &mut Ui) {
        let (zooms, items, written, pressed) = (self.zooms(), self.items(), self.written(), self.pressed());
        let (part, keys) = (self.part_shown, !self.covered(ui.ctx()));
        let new_look = lock(&self.settings).new_look.clone();
        if self.speak_page(ui) {
            return;
        }
        let Some(o) = &mut self.open else { return };
        if let Some(c) = &mut self.cropping {
            if let Some(done) = c.controls(ui, o.movie.shape(None), keys) {
                if let Done::Keep(crop) = done {
                    self.edit.crop = crop;
                }
                self.cropping = None;
            }
            return;
        }
        let (width, height) = o.movie.canvas(&self.edit);
        let upright = width < height;
        if self.timeline.chosen.is_empty() {
            let (w, h) = o.movie.shape(self.edit.crop);
            let video = Video { movie: &o.movie, cuts: &o.cuts, part, upright, own: w / h, new_look: &new_look, songs: &o.songs, reading: self.own.reads(Purpose::Music), lanes: &self.lanes };
            if let Some(ask) = o.panel.group(ui, self.group, &mut self.edit, &video) {
                self.answer(ui.ctx(), ask);
            }
            return;
        }
        let (mut cuts, parts) = ((*o.cuts).clone(), self.edit.camera.parts.len());
        let about = thing::About { zooms: &zooms, items: &items, written: &written, keys: &pressed, presses: o.movie.presses(), note: note::About { notes: o.movie.notes(), held: self.held.as_ref(), drawing: self.pen.is_some() }, upright, shape: o.movie.shape(None), pointer: o.movie.has_pointer(), sound: [Heard::Microphone, Heard::System].into_iter().any(|t| o.movie.has_sound(t)), voice: o.movie.has_sound(Heard::Microphone), hearing: &o.hearing };
        let ask = thing::show(ui, &mut o.panel, &self.timeline.chosen, &mut self.edit, &mut cuts, &about);
        // The numbers are others now.
        if self.edit.camera.parts.len() != parts {
            self.timeline.chosen.retain(|t| !matches!(t, Thing::Part(_)));
        }
        if cuts != *o.cuts {
            self.set_cuts(cuts);
            if let Some(Thing::Clip(i)) = self.timeline.chosen.only() {
                self.show_title(i);
            }
        }
        if let Some(ask) = ask {
            self.answer(ui.ctx(), ask);
        }
    }

    /// Does what a button in the settings asks for.
    fn answer(&mut self, ctx: &egui::Context, ask: Ask) {
        match ask {
            Ask::Back => self.timeline.chosen.clear(),
            Ask::Delete => self.delete_chosen(),
            Ask::Cut(t) => self.cut_there(&[t]),
            Ask::CutAtMarkers => self.cut_at_markers(),
            Ask::Draw(on) => self.draw(on),
            Ask::HideKey(i, hidden) => self.hide_key(i, hidden),
            Ask::Settings(page) => self.settings_window = Some(SettingsWindow::new(page, self.updates.clone())),
            Ask::Zoom(i, new) => self.change_zoom(i, new),
            Ask::Click => play::once(click_alone(self.edit.click.sound, self.edit.click.volume)),
            Ask::Speak(again) => self.open_speak(again, ctx),
            Ask::ChooseBehind | Ask::OpenLook | Ask::ChooseMusic => {
                let what = match ask {
                    Ask::OpenLook => Purpose::Look,
                    Ask::ChooseMusic => Purpose::Music,
                    _ => Purpose::Behind,
                };
                if let Some(o) = &self.open {
                    self.own.choose(what, &o.movie, ctx);
                }
            }
            Ask::SendLook(name) => self.sending.start(&Shelf::open(), name, ctx),
            Ask::DeleteLook(name) => self.look_gone = Some(name),
            Ask::NewLook(l) => {
                let done = lock(&self.settings).change(|s| s.new_look = l);
                if let Err(e) = done {
                    self.message = Some(Message::error((w().settings_not_saved)(&why(&e))));
                }
            }
            Ask::Failed(why) => self.message = Some(Message::error((w().look_failed)(&why))),
        }
    }

    /// U1. Both borders that can be pulled: beside the settings, and above the
    /// timeline. `picture` is what is left between them.
    fn borders(&mut self, ui: &Ui, picture: Rect, [least, most]: [f32; 2]) {
        let all = ui.max_rect();
        let beside = border(ui, Rect::from_x_y_ranges(picture.right() - 4.0..=picture.right() + 4.0, picture.y_range()), CursorIcon::ResizeHorizontal, w().panel_border);
        let above = border(ui, Rect::from_x_y_ranges(all.x_range(), picture.bottom() - 4.0..=picture.bottom() + 4.0), CursorIcon::ResizeVertical, w().timeline_border);
        let width = pulled(&beside, pos2(picture.right(), 0.0)).map(|p| all.right() - rail::WIDTH - p.x);
        let height = pulled(&above, pos2(0.0, picture.bottom())).map(|p| (all.bottom() - TOOLS - p.y).clamp(least, most));
        let mut s = lock(&self.settings);
        if let Some(v) = width {
            let most = PANEL.end().min(all.width() - rail::WIDTH - PICTURE.x);
            s.panel_width = Some(v.clamp(*PANEL.start(), most.max(*PANEL.start())).round());
        }
        if let Some(v) = height {
            s.timeline_height = Some(v.round());
        }
        // Saved once it is let go. A double click brings the usual size back.
        let mut saved = Ok(());
        let let_go = |r: &Response, moved: bool| r.drag_stopped() || moved && !r.dragged();
        if let_go(&beside, width.is_some()) || beside.double_clicked() {
            let v = s.panel_width.filter(|_| !beside.double_clicked());
            saved = s.change(|s| s.panel_width = v);
        } else if let_go(&above, height.is_some()) || above.double_clicked() {
            let v = s.timeline_height.filter(|_| !above.double_clicked());
            saved = s.change(|s| s.timeline_height = v);
        }
        drop(s);
        if let Err(e) = saved {
            self.message = Some(Message::error((w().settings_not_saved)(&why(&e))));
        }
        if width.is_some() || height.is_some() {
            ui.ctx().request_repaint();
        }
    }

    /// E19, L1, L13, A3. A picture, a look or music that was chosen, or dropped on
    /// the window.
    fn follow_own(&mut self, ctx: &egui::Context) {
        let Some(o) = &self.open else { return };
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped.filter(|_| !self.is_busy() && !self.export.is_open()) {
            // Where one chooses a background, it is meant as one.
            let behind = self.timeline.chosen.is_empty() && self.group == Group::Background && self.edit.frame.is_some() && o.panel.behind.wants_picture();
            let what = Purpose::of(&path).unwrap_or(if behind { Purpose::Behind } else { Purpose::Note });
            if what == Purpose::Note {
                o.transport.pause();
            }
            self.own.take(what, &o.movie, ctx, path);
        }
        match self.own.follow(&o.movie, ctx) {
            Some(Ok(Got::Picture(Purpose::Behind, a))) => self.edit.frame.get_or_insert_default().wall = Some(Wall::Own(a.file)),
            Some(Ok(Got::Picture(_, a))) => {
                let now = o.transport.now();
                self.add_note(NoteKind::Picture, now, Some(a));
            }
            Some(Ok(Got::Look(name))) => self.wear(&name),
            Some(Ok(Got::Music(new))) => {
                music::put(&mut self.edit, new, &o.cuts);
                self.group = Group::Sound;
                self.timeline.chosen.clear();
            }
            Some(Err((what, why))) => {
                let say = match what {
                    Purpose::Look => w().look_failed,
                    Purpose::Music => w().music_failed,
                    Purpose::Note | Purpose::Behind => w().picture_failed,
                };
                self.message = Some(Message::error(say(&why)));
                return;
            }
            None => return,
        }
        // The rest of this picture has looked for changes already.
        self.changed = Some(Instant::now());
        ctx.request_repaint();
    }

    /// L13. Gives the video a look that has just come from a file, and shows where
    /// it is now.
    fn wear(&mut self, name: &str) {
        let Some(o) = &mut self.open else { return };
        self.group = Group::Looks;
        self.timeline.chosen.clear();
        o.panel.looks.changed(&o.panel.behind.shelf);
        if let Err(e) = o.panel.looks.wear(name, &mut self.edit, &o.panel.behind) {
            self.message = Some(Message::error((w().look_failed)(&why(&e))));
        }
    }

    /// L13. Asks before a look is deleted, and says where one was saved.
    fn follow_looks(&mut self, ctx: &egui::Context) {
        match self.sending.follow() {
            Some(Ok(to)) => self.message = Some(Message::note((w().look_saved_as)(&settings_window::place_name(&to)))),
            Some(Err(why)) => self.message = Some(Message::error((w().look_failed)(&why))),
            None => {}
        }
        let Some(name) = self.look_gone.clone() else { return };
        let m = egui::Modal::new(egui::Id::unique("delete look")).frame(sheet(ctx)).show(ctx, |ui| {
            ui.set_width(340.0);
            title(ui, &name);
            ui.label(dim(w().delete_look_sure));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let gone = ui.add(egui::Button::new(RichText::new(w().delete).color(colors().red)).min_size(vec2(0.0, 32.0))).clicked();
                if gone || button(ui, w().keep).clicked() {
                    self.look_gone = None;
                }
                gone
            }).inner
        });
        if m.inner {
            self.delete_look(&name);
        }
        if m.should_close() {
            self.look_gone = None;
        }
    }

    fn delete_look(&mut self, name: &str) {
        let shelf = Shelf::open();
        let mut done = shelf.delete(name);
        // R20. New recordings would have the usual look now, and nobody chose that.
        if done.is_ok() {
            let mut s = lock(&self.settings);
            if s.new_look == NewLook::Named(name.into()) {
                done = s.change(|s| s.new_look = NewLook::Last);
            }
        }
        if let Some(o) = &mut self.open {
            o.panel.looks.changed(&shelf);
        }
        if let Err(e) = done {
            self.message = Some(Message::error((w().look_failed)(&why(&e))));
        }
    }

    fn delete(&mut self, ctx: &egui::Context) {
        let m = egui::Modal::new(egui::Id::unique("delete")).frame(sheet(ctx)).show(ctx, |ui| {
            ui.set_width(340.0);
            let (p, trash) = (words::projects(), swoomo_export::has_trash(self.project.dir()));
            let (sure, about, delete) = if self.import { (w().remove_sure, w().remove_about, w().remove) } else { (w().delete_sure, w().delete_exports, w().delete) };
            // U8.
            let (sure, delete) = if trash { (if self.import { p.trash_video } else { p.trash_recording }, p.to_trash) } else { (sure, delete) };
            title(ui, sure);
            ui.add(Label::new(dim(about)).wrap());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add(egui::Button::new(RichText::new(delete).color(colors().red)).min_size(vec2(0.0, 32.0))).clicked() {
                    self.deleting = false;
                    self.throw_away(ctx);
                }
                if button(ui, w().keep).clicked() {
                    self.deleting = false;
                }
            });
        });
        if m.should_close() {
            self.deleting = false;
        }
    }

    /// U4. Once at the start: a window as large as the screen would end below it.
    fn fit_screen(&mut self, ctx: &egui::Context) {
        let (monitor, full) = ctx.input(|i| (i.viewport().monitor_size, i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true)));
        // A large window fits. It has another size once someone makes it smaller.
        let Some(monitor) = monitor.filter(|_| !self.placed && !full) else { return };
        self.placed = true;
        let (size, most) = (ctx.content_rect().size(), (monitor - BARS).max(LEAST_SIZE));
        if size.min(most) != size {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(SIZE.min(most)));
        }
    }

    /// Over the picture, so that all settings can still be reached.
    fn say(&mut self, ctx: &egui::Context, picture: Rect) {
        // Nothing opens in front of somebody who speaks.
        let may = self.speak.is_none();
        let Some(m) = &mut self.message else { return };
        let color = if m.until.is_none() { colors().red } else { colors().yellow };
        let at = pos2(picture.center().x, picture.top() + 10.0);
        let shown = egui::Area::new(egui::Id::unique("message")).order(egui::Order::Tooltip).pivot(egui::Align2::CENTER_TOP).fixed_pos(at).show(ctx, |ui| {
            egui::Frame::new().fill(colors().raised).stroke(Stroke::new(1.0, color)).corner_radius(11.0).inner_margin(Margin { left: 14, right: 6, top: 5, bottom: 5 }).show(ui, |ui| {
                // The button needs its place beside a long text.
                let room = (picture.width() - 20.0).min(560.0) - 20.0 - 40.0;
                let text = ui.painter().layout(m.text.clone(), egui::FontId::proportional(12.5), colors().text, room);
                ui.spacing_mut().interact_size.y = text.size().y.max(32.0);
                ui.horizontal(|ui| {
                    let report = ui.vertical(|ui| {
                        ui.label(text);
                        m.report && may && quiet(ui, words::settings().report).clicked()
                    }).inner;
                    (icon_button(ui, Icon::Close, w().close_message).clicked(), report)
                }).inner
            }).inner
        });
        if let Some(until) = &mut m.until {
            // Nobody reads faster because the mouse is on it.
            if shown.response.contains_pointer() {
                *until = (*until).max(Instant::now() + Duration::from_secs(2));
            }
            ctx.request_repaint_after(until.saturating_duration_since(Instant::now()));
        }
        let (close, report) = shown.inner;
        if close || report || m.until.is_some_and(|t| t <= Instant::now()) {
            self.message = None;
        }
        if report {
            self.settings_window = Some(SettingsWindow::new(Page::Report, self.updates.clone()));
        }
    }
}

fn middle(ui: &Ui, area: Rect, color: Color32, text: &str) {
    let g = ui.painter().layout(text.into(), egui::FontId::proportional(14.0), color, area.width().min(560.0));
    ui.painter().galley(area.center() - g.size() / 2.0, g, color);
}

impl eframe::App for Editor {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let (theme, language) = {
            let s = lock(&self.settings);
            (s.theme, s.language)
        };
        theme::follow(ctx, theme);
        if words::follow(language) {
            ctx.request_repaint();
        }
        if let Some(t) = self.changed {
            if t.elapsed() >= SAVE { self.save() } else { ctx.request_repaint_after(SAVE) }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.export.is_working() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.message = Some(Message::note(w().still_exporting));
            } else if self.may_close() {
                self.save();
            } else {
                // A8. It closes as soon as the voice is saved.
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let before = self.edit.clone();
        self.fit_screen(&ctx);
        self.follow_speak(&ctx);
        self.keys(&ctx);
        self.follow_items();
        let size = ui.max_rect().size();
        let fit = Fit::of(size);
        let (width, height) = { let s = lock(&self.settings); (s.panel_width, s.timeline_height) };
        let width = width.unwrap_or(PANEL_USUAL[usize::from(!fit.tiny)]).min(size.x - rail::WIDTH - PICTURE.x).clamp(*PANEL.start(), *PANEL.end());
        let [least, usual, most] = timeline::heights(&self.lanes, (self.written().lines, self.items().lines), !fit.names);
        let most = most.min(size.y - TOP - TOOLS - PICTURE.y).max(least);
        let height = height.unwrap_or(usual.min(size.y * 0.42)).clamp(least, most);

        let part = |side: i8| egui::Frame::new().fill(colors().panel).inner_margin(Margin::symmetric(side, 0));
        egui::Panel::top("top").exact_size(TOP).frame(part(if fit.tiny { 8 } else { 14 })).show(ui, |ui| self.top(ui, fit.tiny));
        egui::Panel::bottom("bottom").exact_size(TOOLS + height).frame(part(0)).show(ui, |ui| self.bottom(ui, fit));
        // While it plays, the settings stay with one part, or they would jump.
        let playing = self.open.as_ref().is_some_and(|o| o.transport.playing());
        if !playing {
            self.part_shown = self.part();
        }
        let still = self.cropping.is_some() || self.speaks();
        let lit = (self.timeline.chosen.is_empty() && self.cropping.is_none()).then_some(self.group);
        // The crop tool shows the plain recording, so no other setting would.
        // Its line is drawn inside, because egui would take the place for it from
        // the icons.
        let go = egui::Panel::right("rail").exact_size(rail::WIDTH).resizable(false).show_separator_line(false).frame(part(0)).show(ui, |ui| ui.add_enabled_ui(!still, |ui| rail::show(ui, &self.lanes, self.import, self.knows_pointer, lit)).inner).inner;
        egui::Panel::right("side").exact_size(width).resizable(false).frame(part(0)).show(ui, |ui| self.side(ui));
        match go {
            Some(Go::Group(g)) => {
                self.group = g;
                self.timeline.chosen.clear();
                self.speak = None;
            }
            Some(Go::Keys) => self.help = true,
            Some(Go::Settings) => self.open_settings(),
            None => {}
        }

        if self.edit != before {
            self.changed = Some(Instant::now());
            ctx.request_repaint_after(SAVE);
        }
        let busy = ctx.input(|i| i.pointer.any_down()) || ctx.text_edit_focused() || steers(&ctx).is_some();
        if !busy && !self.edit.markers.is_sorted_by_key(|m| m.t) {
            // One was pulled past another. What is chosen stays chosen.
            let mut all: Vec<_> = std::mem::take(&mut self.edit.markers).into_iter().enumerate().collect();
            all.sort_by_key(|m| m.1.t);
            self.timeline.chosen.renumber(|t| match t {
                Thing::Marker(i) => Thing::Marker(all.iter().position(|m| m.0 == i).unwrap_or(i)),
                other => other,
            });
            self.edit.markers = all.into_iter().map(|m| m.1).collect();
        }
        self.aiming = self.aims(playing);
        let look = shown(&self.edit, self.cropping.is_some(), self.aiming.is_some());
        if *self.look != look {
            self.look = Arc::new(look);
        }
        self.history.note(&self.edit, busy);
        // A1, U1. All changes to the sound can be heard at once.
        if let Some(o) = self.open.as_ref().filter(|o| o.transport.playing()) {
            if self.speaks() { o.transport.hear(o.sounds(&self.sounds_now())) } else { o.transport.hear(o.sounds(&self.edit)) }
        }

        let picture = egui::CentralPanel::default().frame(egui::Frame::new().fill(colors().ground)).show(ui, |ui| {
            let place = ui.max_rect();
            self.canvas(ui, frame, fit.tiny);
            place
        }).inner;
        self.borders(ui, picture, [least, most]);
        if self.export.is_open() {
            let [hidden, muted] = self.left_out();
            if let Some(o) = &self.open && self.export.show(&ctx, &self.project, &o.movie, &self.edit, [&hidden, &muted]) {
                self.settings_window = Some(SettingsWindow::new(Page::Report, self.updates.clone()));
            }
        }
        self.follow_own(&ctx);
        self.follow_looks(&ctx);
        if self.deleting {
            self.delete(&ctx);
        }
        if self.help {
            self.help = !keys::help(&ctx);
        }
        settings_window::modal(&ctx, &mut self.settings_window, &self.settings);
        self.say(&ctx, picture);
        self.typing = ctx.text_edit_focused();
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save();
        self.memory.finish();
    }
}

/// For the bar and the tray: opens the editor in a process of its own.
pub fn open(project: &Path) -> anyhow::Result<()> {
    use anyhow::Context;
    use std::os::unix::process::CommandExt;
    let mut c = crate::desktop::this_app().arg("--edit").arg(project).process_group(0).spawn().context("cannot open the editor")?;
    std::thread::spawn(move || c.wait());
    Ok(())
}

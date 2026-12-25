//! The tray icon. Speaks the StatusNotifierItem and menu protocols directly.
//! GNOME shows it only with an extension, which Ubuntu includes. So it is
//! never the only way to stop a recording.

use crate::desktop::call;
use crate::engine::{Do, Handle, Shared, Stage, View, lock};
use crate::logo::{self, Ground};
use crate::words::bar as w;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use zbus::{Connection, block_on};
use zbus::{ObjectPath, OwnedVariant, Str, Structure, Variant};

const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/StatusNotifierItem/menu";

/// What it says and does. Grey if there is nothing to do.
type Entry = (&'static str, Option<Do>);

pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

/// First the recording, then the app. So short that it needs no lines.
fn menu(stage: &Stage) -> Vec<Entry> {
    let mut m = match stage {
        Stage::Recording { paused } => vec![(w().stop_recording, Some(Do::Stop)), (if *paused { w().resume } else { w().pause }, Some(Do::TogglePause))],
        Stage::Opening | Stage::Countdown(_) | Stage::Importing(_) => vec![(w().cancel, Some(Do::Cancel))],
        Stage::Saving => vec![(w().saving, None)],
        Stage::Ready | Stage::Done(_) => vec![(w().start_recording, Some(Do::Toggle))],
    };
    m.push((w().open, Some(Do::Show)));
    // Without this app, nothing would show that a recording goes on.
    if !matches!(stage, Stage::Recording { .. } | Stage::Saving) {
        m.push((w().quit_short, Some(Do::Quit)));
    }
    m
}

#[derive(Default)]
struct State {
    /// With their numbers.
    entries: Vec<(i32, Entry)>,
    recording: bool,
    title: String,
}

impl State {
    /// Returns true if the menu is another one now. Then all its entries get
    /// numbers that were never used before: GNOME's extension knows an entry by
    /// its number, and makes a mix of the old and the new one otherwise. It also
    /// never moves an entry that it knows.
    fn fill(&mut self, entries: Vec<Entry>) -> bool {
        if self.entries.iter().map(|e| &e.1).eq(&entries) {
            return false;
        }
        let first = self.entries.last().map_or(1, |e| e.0 + 1);
        self.entries = (first..).zip(entries).collect();
        true
    }

    fn entry(&self, id: i32) -> Option<&Entry> {
        self.entries.iter().find(|e| e.0 == id).map(|e| &e.1)
    }
}

struct Item(Shared<State>, Handle);

type Pixmap = (i32, i32, Vec<u8>);

/// The logo, or a red dot while recording. 32-bit ARGB, high byte first. Panels
/// can be dark or light, so the logo brings its own tile.
fn icon(recording: bool) -> Vec<Pixmap> {
    let all = [22u32, 44].map(|size| {
        let data = if recording { dot(size) } else { logo::draw(size, Ground::Tile).as_chunks::<4>().0.iter().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect() };
        (size as i32, size as i32, data)
    });
    all.into()
}

fn dot(size: u32) -> Vec<u8> {
    let (c, r) = (size as f32 / 2.0 - 0.5, size as f32 * 0.4);
    let alpha = |x: u32, y: u32| (1.0 - ((x as f32 - c).hypot(y as f32 - c) - r).clamp(0.0, 1.0)) * 255.0;
    (0..size * size).flat_map(|i| [alpha(i % size, i / size) as u8, 255, 82, 82]).collect()
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        "swoomo"
    }
    #[zbus(property)]
    fn title(&self) -> String {
        lock(&self.0).title.clone()
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        icon(lock(&self.0).recording)
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(MENU)
    }
    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        (String::new(), vec![], lock(&self.0).title.clone(), String::new())
    }
    fn activate(&self, _x: i32, _y: i32) {
        self.1.ask(Do::Show);
    }
    fn secondary_activate(&self, _x: i32, _y: i32) {
        self.1.ask(Do::Toggle);
    }
    fn context_menu(&self, _x: i32, _y: i32) {}
    fn scroll(&self, _delta: i32, _orientation: &str) {}
    #[zbus(signal)]
    async fn new_icon(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_title(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;
}

struct Menu(Shared<State>, Handle, Arc<AtomicU32>);

type Properties = HashMap<String, OwnedVariant>;
type Layout = (i32, Properties, Vec<OwnedVariant>);

fn owned<'a>(v: impl Into<Variant<'a>>) -> Option<OwnedVariant> {
    v.into().try_to_owned().ok()
}

fn properties((text, action): &Entry) -> Properties {
    let all = [("type", owned(Str::from("standard"))), ("label", owned(Str::from(*text))), ("enabled", owned(action.is_some()))];
    all.into_iter().filter_map(|(k, v)| Some((k.into(), v?))).collect()
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }
    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        vec![]
    }

    fn get_layout(&self, parent: i32, _depth: i32, _names: Vec<String>) -> (u32, Layout) {
        let mut children = vec![];
        if parent == 0 {
            for (id, e) in &lock(&self.0).entries {
                let item = Structure::builder().add_field(*id).add_field(properties(e)).add_field(Vec::<OwnedVariant>::new()).build();
                children.extend(item.ok().and_then(owned));
            }
        }
        let mut p = Properties::new();
        if let Some(v) = owned(Str::from("submenu")) {
            p.insert("children-display".into(), v);
        }
        (self.2.load(Relaxed), (parent, p, children))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Properties)> {
        let wanted = |id: &i32| ids.is_empty() || ids.contains(id);
        lock(&self.0).entries.iter().filter(|e| wanted(&e.0)).map(|(id, e)| (*id, properties(e))).collect()
    }

    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<OwnedVariant> {
        let found = lock(&self.0).entry(id).and_then(|e| properties(e).remove(name));
        found.ok_or_else(|| zbus::fdo::Error::InvalidArgs("no such property".into()))
    }

    fn event(&self, id: i32, kind: &str, _data: Variant<'_>, _time: u32) {
        let entry = lock(&self.0).entry(id).cloned();
        if let (true, Some((_, Some(action)))) = (kind == "clicked", entry) {
            self.1.ask(action);
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        for (id, kind, data, time) in events {
            self.event(id, &kind, data.into(), time);
        }
        vec![]
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (vec![], vec![])
    }

    #[zbus(signal)]
    async fn layout_updated(emitter: &zbus::object_server::SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;
}

pub struct Tray {
    bus: Connection,
    state: Shared<State>,
    revision: Arc<AtomicU32>,
}

impl Tray {
    /// `None` when this desktop shows no tray icons.
    pub fn start(me: Handle) -> Option<Self> {
        let mut first = State { title: "Swoomo".into(), ..State::default() };
        first.fill(menu(&Stage::Ready));
        let state = Shared::new(first.into());
        let revision = Arc::new(AtomicU32::new(1));
        let build = zbus::connection::Builder::session()
            .serve_at(ITEM, Item(state.clone(), me.clone()))
            .serve_at(MENU, Menu(state.clone(), me, revision.clone()));
        let bus = block_on(build.build()).ok()?;
        let name = bus.unique_name()?.to_string();
        let watcher = "org.kde.StatusNotifierWatcher";
        call(&bus, watcher, "/StatusNotifierWatcher", watcher, "RegisterStatusNotifierItem", &(name,))?;
        // The library answers the desktop only while a thread waits inside it.
        std::thread::Builder::new().name("tray".into()).spawn(|| block_on(std::future::pending::<()>())).ok()?;
        Some(Self { bus, state, revision })
    }

    pub fn update(&self, v: &View) {
        let recording = matches!(v.stage, Stage::Recording { .. });
        let title = match v.stage {
            Stage::Recording { paused: false } => (w().now_recording)(&clock(v.seconds)),
            Stage::Recording { paused: true } => (w().now_paused)(&clock(v.seconds)),
            _ => "Swoomo".into(),
        };
        let (icon_changed, title_changed, menu_changed);
        {
            let mut s = lock(&self.state);
            icon_changed = std::mem::replace(&mut s.recording, recording) != recording;
            title_changed = s.title != title;
            s.title = title;
            menu_changed = s.fill(menu(&v.stage));
        }
        let emit = |path: &str, interface: &str, name: &str| drop(block_on(self.bus.emit_signal(None::<&str>, path, interface, name, &())));
        if icon_changed {
            emit(ITEM, "org.kde.StatusNotifierItem", "NewIcon");
        }
        if title_changed {
            emit(ITEM, "org.kde.StatusNotifierItem", "NewTitle");
            emit(ITEM, "org.kde.StatusNotifierItem", "NewToolTip");
        }
        if menu_changed {
            let n = self.revision.fetch_add(1, Relaxed) + 1;
            let _ = block_on(self.bus.emit_signal(None::<&str>, MENU, "com.canonical.dbusmenu", "LayoutUpdated", &(n, 0i32)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Stage; 7] = [Stage::Ready, Stage::Opening, Stage::Countdown(2.0), Stage::Recording { paused: false }, Stage::Recording { paused: true }, Stage::Saving, Stage::Importing(0.5)];

    #[test]
    fn r16_the_menu_follows_the_recording() {
        let texts = |stage| menu(&stage).into_iter().map(|e| e.0).collect::<Vec<_>>();
        assert_eq!(texts(Stage::Ready), ["Start recording", "Open Swoomo", "Quit"]);
        assert_eq!(texts(Stage::Countdown(2.0)), ["Cancel", "Open Swoomo", "Quit"]);
        assert_eq!(texts(Stage::Recording { paused: false }), ["Stop recording", "Pause", "Open Swoomo"]);
        assert_eq!(texts(Stage::Recording { paused: true }), ["Stop recording", "Resume", "Open Swoomo"]);
        assert_eq!(menu(&Stage::Saving)[0].1, None);
        assert_eq!(clock(3725.9), "1:02:05");
        assert_eq!(clock(65.0), "01:05");
        for (size, _, data) in icon(true).into_iter().chain(icon(false)) {
            assert_eq!(data.len(), (size * size * 4) as usize);
        }
    }

    /// GNOME's extension keeps every entry by its number, and changes only what
    /// it is told about it. So Pause once was a line that nobody could click.
    #[test]
    fn r16_no_entry_of_an_old_menu_comes_back() {
        let mut state = State::default();
        let mut desktop = HashMap::<i32, Properties>::new();
        // From every stage to every other one.
        for (from, to) in ALL.iter().flat_map(|a| ALL.iter().map(move |b| (a, b))) {
            for stage in [from, to] {
                let (before, wanted) = (state.entries.clone(), menu(stage));
                let is_new = state.fill(wanted.clone());
                assert_eq!(is_new, !before.iter().map(|e| &e.1).eq(&wanted), "{from:?} to {to:?}");
                for (id, e) in &state.entries {
                    assert!(!is_new || !desktop.contains_key(id), "the number {id} was used before");
                    desktop.entry(*id).or_default().extend(properties(e));
                    assert_eq!(desktop[id], properties(e));
                    assert_eq!(state.entry(*id), Some(e));
                }
                // A late click on an old entry does nothing.
                assert!(!is_new || before.iter().all(|e| state.entry(e.0).is_none()));
            }
        }
        let known = ["type", "label", "enabled"];
        assert!(desktop.values().all(|p| p.len() == known.len() && known.iter().all(|k| p.contains_key(*k))), "every entry says everything about itself");
    }
}

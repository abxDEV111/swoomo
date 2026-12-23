//! The tray icon. Speaks the StatusNotifierItem and menu protocols directly.
//! GNOME shows it only with an extension, which Ubuntu includes. So it is
//! never the only way to stop a recording.

use crate::engine::{Do, Handle, Shared, Stage, View, lock};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use swoomo_control::recordings_folders;
use crate::desktop::call;
use crate::logo::{self, Ground};
use crate::words::bar as w;
use zbus::{Connection, block_on};
use zbus::{ObjectPath, OwnedVariant, Str, Structure, Variant};

const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/StatusNotifierItem/menu";

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    text: String,
    /// Nothing happens for titles, and an empty text is a separator.
    action: Option<Do>,
}

fn entry(text: impl Into<String>, action: Do) -> Entry {
    Entry { text: text.into(), action: Some(action) }
}

fn separator() -> Entry {
    Entry { text: String::new(), action: None }
}

pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

fn menu(v: &View, recent: &[PathBuf]) -> Vec<Entry> {
    let mut m = vec![];
    match &v.stage {
        Stage::Recording { paused } => {
            m.push(entry(w().stop_recording, Do::Stop));
            m.push(entry(if *paused { w().resume } else { w().pause }, Do::TogglePause));
        }
        Stage::Opening | Stage::Countdown(_) => m.push(entry(w().cancel, Do::Cancel)),
        Stage::Saving => m.push(Entry { text: w().saving.into(), action: None }),
        Stage::Ready | Stage::Done(_) => m.push(entry(w().start_recording, Do::Toggle)),
    }
    m.extend([separator(), entry(w().open, Do::Show)]);
    if matches!(v.stage, Stage::Ready | Stage::Done(_)) && !recent.is_empty() {
        m.extend([separator(), Entry { text: w().recent.into(), action: None }]);
        for p in recent {
            let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            // An underscore would mark a keyboard letter in menus.
            m.push(entry(name.replace('_', "__"), Do::Edit(p.clone())));
        }
    }
    // Without this app, nothing would show that a recording goes on.
    if !matches!(v.stage, Stage::Recording { .. } | Stage::Saving) {
        m.extend([separator(), entry(w().quit_short, Do::Quit)]);
    }
    m
}

/// The newest projects first, from all folders with recordings.
pub fn recent() -> Vec<PathBuf> {
    let mut all: Vec<_> = recordings_folders()
        .iter()
        .filter_map(|f| std::fs::read_dir(f).ok())
        .flat_map(Iterator::flatten)
        .filter(|e| e.path().extension().is_some_and(|x| x == "swoomo"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    all.sort_by_key(|i| std::cmp::Reverse(i.0));
    all.into_iter().take(5).map(|e| e.1).collect()
}

struct State {
    entries: Vec<Entry>,
    recording: bool,
    title: String,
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

fn properties(e: &Entry) -> Properties {
    let mut p = Properties::new();
    let mut set = |k: &str, v: Option<OwnedVariant>| drop(v.map(|v| p.insert(k.into(), v)));
    if e.text.is_empty() {
        set("type", owned(Str::from("separator")));
    } else {
        set("label", owned(Str::from(e.text.as_str())));
        set("enabled", owned(e.action.is_some()));
    }
    p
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
            for (i, e) in lock(&self.0).entries.iter().enumerate() {
                let item = Structure::builder().add_field(i as i32 + 1).add_field(properties(e)).add_field(Vec::<OwnedVariant>::new()).build();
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
        let s = lock(&self.0);
        let all = s.entries.iter().enumerate().map(|(i, e)| (i as i32 + 1, properties(e)));
        all.filter(|(i, _)| ids.is_empty() || ids.contains(i)).collect()
    }

    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<OwnedVariant> {
        let s = lock(&self.0);
        let found = usize::try_from(id - 1).ok().and_then(|i| s.entries.get(i)).and_then(|e| properties(e).remove(name));
        found.ok_or_else(|| zbus::fdo::Error::InvalidArgs("no such property".into()))
    }

    fn event(&self, id: i32, kind: &str, _data: Variant<'_>, _time: u32) {
        let action = usize::try_from(id - 1).ok().and_then(|i| lock(&self.0).entries.get(i)?.action.clone());
        if let (true, Some(a)) = (kind == "clicked", action) {
            self.1.ask(a);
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
        let state = Shared::new(State { entries: menu(&View::default(), &recent()), recording: false, title: "Swoomo".into() }.into());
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
        let entries = menu(v, &if recording { vec![] } else { recent() });
        let (icon_changed, title_changed, menu_changed);
        {
            let mut s = lock(&self.state);
            icon_changed = s.recording != recording;
            title_changed = s.title != title;
            menu_changed = s.entries != entries;
            *s = State { entries, recording, title };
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

    #[test]
    fn r16_the_menu_follows_the_recording() {
        let texts = |stage| {
            let v = View { stage, ..View::default() };
            menu(&v, &["/x/My_talk.swoomo".into()]).into_iter().map(|e| e.text).collect::<Vec<_>>()
        };
        assert_eq!(texts(Stage::Ready), ["Start recording", "", "Open Swoomo", "", "Recent recordings", "My__talk", "", "Quit"]);
        assert_eq!(texts(Stage::Recording { paused: false }), ["Stop recording", "Pause", "", "Open Swoomo"]);
        assert_eq!(texts(Stage::Recording { paused: true })[1], "Resume");
        assert_eq!(clock(3725.9), "1:02:05");
        assert_eq!(clock(65.0), "01:05");
        for (size, _, data) in icon(true).into_iter().chain(icon(false)) {
            assert_eq!(data.len(), (size * size * 4) as usize);
        }
    }
}

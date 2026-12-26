//! What the user chose last time. The bar and each editor are programs of their
//! own, so every one of them notices when another one changes the file.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use std::path::PathBuf;
use swoomo_control::config_folder;
use swoomo_project::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Screen,
    Window,
    Area,
}

/// U2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// U5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    System,
    English,
    German,
    French,
    Italian,
    Russian,
    /// With simplified characters.
    Chinese,
}

/// R20. What a new recording looks like.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewLook {
    /// Like the video that someone changed last.
    #[default]
    Last,
    /// As Swoomo looks by itself.
    Usual,
    /// L13. This look, or the usual one if it is gone.
    Named(String),
}

/// U8. The order of the projects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    #[default]
    Newest,
    Name,
    Longest,
    Largest,
}

/// An area, and the size of the screen it was chosen on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub rect: Rect,
    pub screen: (u32, u32),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub source: Source,
    /// X11 only: Wayland desktops ask and remember by themselves.
    pub monitor: Option<String>,
    pub area: Option<Area>,
    pub microphone: bool,
    /// `None` follows the desktop's default.
    pub microphone_id: Option<String>,
    pub system: bool,
    /// R5.
    pub camera: bool,
    /// `None` is the first one.
    pub camera_name: Option<String>,
    /// R8. In seconds, 0 for none.
    #[serde(deserialize_with = "seconds")]
    pub countdown: u32,
    /// C10. Save pressed shortcuts, and also the few keys that write nothing.
    pub keys: bool,
    pub keys_alone: bool,
    pub toggle_key: String,
    pub pause_key: String,
    pub setup_seen: bool,
    /// U9. Ask once a day whether there is a newer version.
    pub look_for_versions: bool,
    pub theme: Theme,
    #[serde(deserialize_with = "known")]
    pub language: Language,
    /// Where recordings go. `None` is Swoomo in the folder for videos. The
    /// recorder reads this too, in `swoomo_control::recordings_folder`.
    pub folder: Option<PathBuf>,
    /// Z1. New recordings start with automatic zooms.
    pub auto_zoom: bool,
    #[serde(deserialize_with = "known")]
    pub new_look: NewLook,
    /// E21. The editor makes a small copy of a recording, and uses it.
    pub small_copy: bool,
    /// U1. In the editor, in points. `None` is the usual size.
    pub panel_width: Option<f32>,
    pub timeline_height: Option<f32>,
    /// U8. The projects are a list, not cards with large pictures.
    pub projects_list: bool,
    #[serde(deserialize_with = "known")]
    pub projects_order: Order,
}

/// It used to be on or off, and on meant three seconds.
fn seconds<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Old {
        On(bool),
        Seconds(u32),
    }
    Ok(match Old::deserialize(d)? {
        Old::On(on) => if on { 3 } else { 0 },
        Old::Seconds(s) => s.min(60),
    })
}

/// A newer Swoomo may know more of them. All other settings must stay then.
fn known<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            source: Source::Screen,
            monitor: None,
            area: None,
            microphone: true,
            microphone_id: None,
            system: true,
            camera: false,
            camera_name: None,
            countdown: 3,
            keys: false,
            keys_alone: false,
            toggle_key: "Ctrl+Alt+R".into(),
            pause_key: "Ctrl+Alt+P".into(),
            setup_seen: false,
            look_for_versions: true,
            theme: Theme::System,
            language: Language::System,
            folder: None,
            auto_zoom: true,
            new_look: NewLook::Last,
            small_copy: true,
            panel_width: None,
            timeline_height: None,
            projects_list: false,
            projects_order: Order::Newest,
        }
    }
}

fn file() -> anyhow::Result<PathBuf> {
    Ok(config_folder()?.join("settings.json"))
}

impl Settings {
    /// Falls back to the defaults, also when the file is damaged.
    pub fn load() -> Self {
        file().and_then(|f| Ok(serde_json::from_slice(&std::fs::read(f)?)?)).unwrap_or_default()
    }

    /// Every program sees it at once, and never half of it. Another thread waits
    /// for the disk, which can take a second while something large is written.
    fn save(&self) -> anyhow::Result<()> {
        let f = file()?;
        std::fs::create_dir_all(config_folder()?)?;
        let new = f.with_extension("json.tmp");
        std::fs::write(&new, serde_json::to_vec_pretty(self)?)?;
        let written = std::fs::File::open(&new)?;
        std::fs::rename(&new, &f)?;
        std::thread::spawn(move || written.sync_all());
        Ok(())
    }

    /// Changes only this, in the newest file, because another window may have
    /// changed something else. The new settings are in `self` in any case.
    pub fn change(&mut self, f: impl FnOnce(&mut Self)) -> anyhow::Result<()> {
        if file().is_ok_and(|f| f.exists()) {
            *self = Self::load();
        }
        f(self);
        self.save()
    }
}

/// Calls `changed` whenever the file is written, by whatever program.
pub fn watch(changed: impl Fn(Settings) + Send + 'static) {
    watch_file("settings.json", move || changed(Settings::load()));
}

/// The same for any file beside it.
pub fn watch_file(name: &'static str, changed: impl Fn() + Send + 'static) {
    use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
    let ready = || -> anyhow::Result<_> {
        let folder = config_folder()?;
        std::fs::create_dir_all(&folder)?;
        let watcher = inotify::init(CreateFlags::CLOEXEC)?;
        // A finished file is moved to its place.
        inotify::add_watch(&watcher, &folder, WatchFlags::MOVED_TO | WatchFlags::CLOSE_WRITE)?;
        Ok(watcher)
    };
    let watcher = match ready() {
        Ok(w) => w,
        Err(e) => return eprintln!("other windows cannot change the settings of this one: {e:#}"),
    };
    let _ = std::thread::Builder::new().name("settings".into()).spawn(move || {
        let mut room = [std::mem::MaybeUninit::uninit(); 4096];
        let mut events = inotify::Reader::new(watcher, &mut room);
        while let Ok(e) = events.next() {
            if e.file_name().is_some_and(|n| n.to_bytes() == name.as_bytes()) {
                changed();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_files_keep_their_values_and_get_new_defaults() {
        let s: Settings = serde_json::from_str(r#"{"source":"area","system":false,"from_the_future":1}"#).unwrap();
        assert_eq!((s.source, s.system, s.microphone, s.countdown), (Source::Area, false, true, 3));
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), s);
    }

    #[test]
    fn u5_a_language_from_the_future_loses_nothing_else() {
        let read = |language: &str| serde_json::from_str::<Settings>(&format!(r#"{{"theme":"dark","language":{language},"countdown":5}}"#)).unwrap();
        for unknown in [r#""klingon""#, "7", "null"] {
            let s = read(unknown);
            assert_eq!((s.language, s.theme, s.countdown), (Language::System, Theme::Dark, 5), "{unknown}");
        }
        assert_eq!(read(r#""chinese""#).language, Language::Chinese);
    }

    #[test]
    fn r20_the_look_of_new_recordings_is_kept() {
        for look in [NewLook::Last, NewLook::Usual, NewLook::Named("Für ihn".into())] {
            let text = serde_json::to_string(&Settings { new_look: look.clone(), ..Settings::default() }).unwrap();
            assert_eq!(serde_json::from_str::<Settings>(&text).unwrap().new_look, look, "{text}");
        }
        for old in ["{}", r#"{"new_look":"by_chance"}"#, r#"{"new_look":{"of_day":7}}"#] {
            assert_eq!(serde_json::from_str::<Settings>(old).unwrap(), Settings::default(), "{old}");
        }
    }

    #[test]
    fn r8_files_from_phase_1_load_completely() {
        let old = r#"{"source":"window","monitor":"eDP","area":{"rect":{"x":1,"y":2,"width":300,"height":400},"screen":[1920,1080]},
            "microphone":false,"microphone_id":"usb","system":false,"countdown":false,"toggle_key":"Ctrl+Alt+T","pause_key":"Ctrl+Alt+Y","setup_seen":true}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!((s.source, s.monitor.as_deref(), s.microphone, s.microphone_id.as_deref()), (Source::Window, Some("eDP"), false, Some("usb")));
        assert_eq!((s.area.unwrap().rect.width, s.system, s.countdown), (300, false, 0));
        assert_eq!((s.toggle_key.as_str(), s.pause_key.as_str(), s.setup_seen), ("Ctrl+Alt+T", "Ctrl+Alt+Y", true));
        assert_eq!((s.theme, s.folder, s.auto_zoom, s.small_copy, s.panel_width, s.timeline_height), (Theme::System, None, true, true, None, None));
        assert_eq!(serde_json::from_str::<Settings>(r#"{"countdown":true}"#).unwrap().countdown, 3);
        assert_eq!(serde_json::from_str::<Settings>(r#"{"countdown":10}"#).unwrap().countdown, 10);
    }
}

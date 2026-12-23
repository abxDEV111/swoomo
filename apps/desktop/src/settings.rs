//! What the user chose last time.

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
    pub toggle_key: String,
    pub pause_key: String,
    pub setup_seen: bool,
    /// Where the user put the bar: its bottom middle, in screen pixels.
    pub bar_at: Option<(i32, i32)>,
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
            toggle_key: "Ctrl+Alt+R".into(),
            pause_key: "Ctrl+Alt+P".into(),
            setup_seen: false,
            bar_at: None,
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

    pub fn save(&self) -> anyhow::Result<()> {
        let f = file()?;
        std::fs::create_dir_all(config_folder()?)?;
        swoomo_project::write_atomic(&f, &serde_json::to_vec_pretty(self)?)
    }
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
    fn r8_files_from_phase_1_load_completely() {
        let old = r#"{"source":"window","monitor":"eDP","area":{"rect":{"x":1,"y":2,"width":300,"height":400},"screen":[1920,1080]},
            "microphone":false,"microphone_id":"usb","system":false,"countdown":false,"toggle_key":"Ctrl+Alt+T","pause_key":"Ctrl+Alt+Y","setup_seen":true}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!((s.source, s.monitor.as_deref(), s.microphone, s.microphone_id.as_deref()), (Source::Window, Some("eDP"), false, Some("usb")));
        assert_eq!((s.area.unwrap().rect.width, s.system, s.countdown, s.bar_at), (300, false, 0, None));
        assert_eq!((s.toggle_key.as_str(), s.pause_key.as_str(), s.setup_seen), ("Ctrl+Alt+T", "Ctrl+Alt+Y", true));
        assert_eq!(serde_json::from_str::<Settings>(r#"{"countdown":true}"#).unwrap().countdown, 3);
        assert_eq!(serde_json::from_str::<Settings>(r#"{"countdown":10}"#).unwrap().countdown, 10);
    }
}

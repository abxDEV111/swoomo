//! What the user chose last time.

use serde::{Deserialize, Serialize};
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
    pub countdown: bool,
    pub toggle_key: String,
    pub pause_key: String,
    pub setup_seen: bool,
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
            countdown: true,
            toggle_key: "Ctrl+Alt+R".into(),
            pause_key: "Ctrl+Alt+P".into(),
            setup_seen: false,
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
        assert_eq!((s.source, s.system, s.microphone, s.countdown), (Source::Area, false, true, true));
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), s);
    }
}

use crate::versions::{own_command, running_file};
use anyhow::Context;
use std::path::{Path, PathBuf};

/// Videos/Swoomo, in the user's own language.
pub fn default_folder() -> anyhow::Result<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let dirs = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let videos = dirs
        .lines()
        .find_map(|l| l.trim().strip_prefix("XDG_VIDEOS_DIR=\"")?.strip_suffix('"'))
        .map(|v| v.strip_prefix("$HOME/").map_or_else(|| PathBuf::from(v), |rest| home.join(rest)))
        // An unset folder points at the home folder itself.
        .filter(|v| v.is_absolute() && *v != home && *v != home.join(""));
    Ok(videos.unwrap_or_else(|| home.join("Videos")).join("Swoomo"))
}

/// Where new recordings go: the folder from the settings while it is there and
/// can be used, or else the usual one.
pub fn recordings_folder() -> anyhow::Result<PathBuf> {
    chosen_folder().filter(|f| can_be_used(f)).map_or_else(default_folder, Ok)
}

/// The folder from the settings, if it is not there now or cannot be used.
pub fn missing_folder() -> Option<PathBuf> {
    chosen_folder().filter(|f| !can_be_used(f))
}

/// All folders to look for recordings in, the one for new recordings first.
pub fn recordings_folders() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = [recordings_folder(), default_folder()].into_iter().flatten().collect();
    all.dedup();
    all
}

fn chosen_folder() -> Option<PathBuf> {
    folder_in(&config_folder().ok()?.join("settings.json"))
}

fn folder_in(settings: &Path) -> Option<PathBuf> {
    let all: serde_json::Value = serde_json::from_slice(&std::fs::read(settings).ok()?).ok()?;
    Some(PathBuf::from(all.get("folder")?.as_str()?))
}

/// For example not on a stick that was pulled out.
pub fn can_be_used(folder: &Path) -> bool {
    use rustix::fs::{Access, access};
    folder.is_absolute() && folder.is_dir() && access(folder, Access::WRITE_OK | Access::EXEC_OK).is_ok()
}

/// Where Swoomo keeps its own small files.
pub fn config_folder() -> anyhow::Result<PathBuf> {
    own_folder("XDG_CONFIG_HOME", ".config")
}

/// E21. For what can be made again at any time.
pub fn cache_folder() -> anyhow::Result<PathBuf> {
    own_folder("XDG_CACHE_HOME", ".cache")
}

fn own_folder(variable: &str, usual: &str) -> anyhow::Result<PathBuf> {
    // The rules for these variables say that other paths are not valid.
    let set = std::env::var_os(variable).map(PathBuf::from).filter(|v| v.is_absolute());
    let base = match set {
        Some(v) => v,
        None => PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?).join(usual),
    };
    Ok(base.join("swoomo"))
}

/// The `swoomo` command as the desktop should run it, also after this program
/// ends. An AppImage's own folder disappears then, but the file itself stays.
pub fn lasting_command() -> PathBuf {
    own_command("swoomo").or_else(running_file).unwrap_or_else(|| program("swoomo"))
}

/// Another of Swoomo's programs: beside this one, or installed.
pub fn program(name: &str) -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(name)));
    beside.filter(|p| p.is_file()).unwrap_or_else(|| name.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u3_recordings_go_to_the_chosen_folder_while_it_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let (settings, folder) = (dir.path().join("settings.json"), dir.path().join("Aufnahmen für Köln"));
        let write = |v: serde_json::Value| std::fs::write(&settings, v.to_string()).unwrap();
        assert_eq!(folder_in(&settings), None, "no settings yet");
        write(serde_json::json!({ "folder": null, "countdown": 3 }));
        assert_eq!(folder_in(&settings), None);
        write(serde_json::json!({ "folder": folder }));
        assert_eq!(folder_in(&settings), Some(folder.clone()));
        assert!(!can_be_used(&folder), "it is not there");
        std::fs::create_dir(&folder).unwrap();
        assert!(can_be_used(&folder));
        assert!(!can_be_used(Path::new("Videos")), "it would depend on where the program starts");
        std::fs::write(&settings, "{ damaged").unwrap();
        assert_eq!(folder_in(&settings), None);
    }
}

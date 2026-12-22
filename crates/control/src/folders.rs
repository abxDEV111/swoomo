use anyhow::Context;
use std::path::PathBuf;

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

/// Where Swoomo keeps its own small files.
pub fn config_folder() -> anyhow::Result<PathBuf> {
    let set = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = match set {
        Some(v) => v,
        None => PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?).join(".config"),
    };
    Ok(base.join("swoomo"))
}

/// The `swoomo` command as the desktop should run it, also after this program
/// ends. An AppImage's own folder disappears then, but the file itself stays.
pub fn lasting_command() -> PathBuf {
    std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()).map_or_else(|| program("swoomo"), PathBuf::from)
}

/// Another of Swoomo's programs: beside this one, or installed.
pub fn program(name: &str) -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(name)));
    beside.filter(|p| p.is_file()).unwrap_or_else(|| name.into())
}

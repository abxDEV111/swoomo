//! U9. Where Swoomo lies on this computer, and what it knows about new versions.
//! `swoomo update` finds that out and writes it down. The windows only read it, so
//! they never speak with the network themselves.

use crate::config_folder;
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How often it looks by itself, and how long "Later" lasts.
pub const DAY: Duration = Duration::from_secs(24 * 3600);

/// Where people find Swoomo by hand.
const PAGE: &str = "https://github.com/abxDEV111/swoomo/releases/latest";

/// `~/.local/lib/swoomo`: what an installed Swoomo consists of.
///
/// - `Swoomo.AppImage`, and with `.previous` behind it the one before
/// - `unpacked`, only on computers that cannot start the file as it is
/// - `swoomo` and `swoomo-app`, which lead to one of them, whatever is newest
pub fn own_place() -> anyhow::Result<PathBuf> {
    Ok(PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?).join(".local/lib/swoomo"))
}

pub const FILE: &str = "Swoomo.AppImage";

/// The AppImage that this program came out of, if it did.
pub fn running_file() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    file_of(&std::env::current_exe().ok()?, &own_place().ok()?, set("APPDIR").as_deref(), set("APPIMAGE"))
}

/// Other programs may be AppImages too, and leave their names to what they start.
fn file_of(program: &Path, place: &Path, mounted: Option<&Path>, file: Option<PathBuf>) -> Option<PathBuf> {
    let whole = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    if program.starts_with(whole(place)) {
        return Some(place.join(FILE));
    }
    file.filter(|_| mounted.is_some_and(|m| program.starts_with(whole(m))))
}

/// The one that an update replaces: the installed one, or the one that runs.
pub fn own_file() -> Option<PathBuf> {
    let running = running_file()?;
    Some(own_place().ok()?.join(FILE)).filter(|f| f.is_file()).or(Some(running))
}

/// One of the two commands of an installed Swoomo. It leads to the newest one, also
/// for a program that is still an older one.
pub fn own_command(name: &str) -> Option<PathBuf> {
    running_file()?;
    Some(own_place().ok()?.join(name)).filter(|c| c.exists())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Newest {
    pub version: String,
    /// What is new, in every language: a few short lines.
    pub news: BTreeMap<String, Vec<String>>,
    /// Of the download, in bytes.
    pub size: u64,
    /// Where people can read about it, and get it by hand.
    pub page: String,
}

/// A version, and the file that it lies in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub version: String,
    pub file: PathBuf,
}

/// All times are seconds since 1970, because they must outlast a restart.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Versions {
    /// When it last got an answer.
    pub looked: u64,
    pub newest: Option<Newest>,
    /// Quiet about this one.
    pub skipped: String,
    /// When somebody said "Later".
    pub later: u64,
    /// The version before this one, to go back to.
    pub previous: Option<Placed>,
    /// What the last change has put in its place. A window that is still another
    /// version can start again.
    pub ready: Option<Placed>,
}

pub fn seconds_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// "0.24.0" in parts that can be compared. None if it is no version.
pub fn number(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|p| p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok()).flatten());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

/// Whether `a` came after `b`.
pub fn is_newer(a: &str, b: &str) -> bool {
    number(a).is_some_and(|a| number(b).is_none_or(|b| a > b))
}

impl Versions {
    fn path() -> anyhow::Result<PathBuf> {
        Ok(config_folder()?.join("versions.json"))
    }

    /// Nothing, if there is none or it is damaged.
    pub fn load() -> Self {
        Self::path().and_then(|f| Ok(serde_json::from_slice(&std::fs::read(f)?)?)).unwrap_or_default()
    }

    /// Changes only this, in the newest file. A window and `swoomo update` can do it
    /// at the same moment.
    pub fn change(f: impl FnOnce(&mut Self)) -> anyhow::Result<Self> {
        Self::change_in(&Self::path()?, f)
    }

    fn change_in(path: &Path, f: impl FnOnce(&mut Self)) -> anyhow::Result<Self> {
        std::fs::create_dir_all(path.parent().context("path has no folder")?)?;
        // The others wait until this is gone. Some network folders have no locks. A whole
        // update holds `versions.lock`, so this is another one.
        let turn = std::fs::File::create(path.with_extension("turn"))?;
        let _ = turn.lock();
        let mut all: Self = std::fs::read(path).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        f(&mut all);
        let new = path.with_extension("json.new");
        std::fs::write(&new, serde_json::to_vec_pretty(&all)?)?;
        std::fs::rename(new, path)?;
        Ok(all)
    }

    /// A newer one than `mine`, unless someone skipped it.
    pub fn newer(&self, mine: &str) -> Option<&Newest> {
        self.newest.as_ref().filter(|n| is_newer(&n.version, mine) && (self.skipped.is_empty() || is_newer(&n.version, &self.skipped)))
    }

    /// "Later" was long enough ago.
    pub fn has_waited(&self, now: u64) -> bool {
        has_passed(self.later, now)
    }

    pub fn is_time_to_look(&self, now: u64) -> bool {
        has_passed(self.looked, now)
    }

    /// For whoever has to get it by hand.
    pub fn page(&self) -> &str {
        self.newest.as_ref().map(|n| n.page.as_str()).filter(|p| p.starts_with("https://")).unwrap_or(PAGE)
    }

    /// The one before this file, if it is still there.
    pub fn before(&self, file: &Path) -> Option<&Placed> {
        self.previous.as_ref().filter(|p| p.file.parent() == file.parent() && p.file.is_file())
    }
}

/// A day has gone by. A clock that was in the future does not stop it for ever.
fn has_passed(then: u64, now: u64) -> bool {
    then > now || now - then >= DAY.as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u9_versions_are_compared_as_numbers() {
        assert!(is_newer("0.10.0", "0.9.9") && is_newer("1.0.0", "0.99.99") && is_newer("0.23.1", "0.23.0"));
        assert!(!is_newer("0.23.0", "0.23.0") && !is_newer("0.22.9", "0.23.0"));
        for bad in ["", "0.23", "0.23.0.1", "v0.23.0", "0.+1.0", "0.23.0-beta", "0..1", "99999999999.0.0"] {
            assert_eq!(number(bad), None, "{bad}");
            assert!(!is_newer(bad, "0.0.1"), "{bad}");
        }
    }

    #[test]
    fn u9_it_asks_again_after_a_day_and_never_about_a_skipped_one() {
        let newest = |v: &str| Some(Newest { version: v.into(), ..Newest::default() });
        let (day, now) = (DAY.as_secs(), 1_800_000_000);
        let mut v = Versions { looked: now, newest: newest("0.24.0"), ..Versions::default() };
        assert!(v.newer("0.23.0").is_some() && v.newer("0.24.0").is_none() && v.newer("0.25.0").is_none());
        assert!(v.has_waited(now), "nobody said later");
        v.later = now;
        assert!(!v.has_waited(now + day - 1) && v.has_waited(now + day));
        assert!(v.newer("0.23.0").is_some(), "the settings still show it");
        assert!(v.has_waited(now - 10), "the clock was wrong before");
        (v.later, v.skipped) = (0, "0.24.0".into());
        assert!(v.newer("0.23.0").is_none());
        v.newest = newest("0.24.1");
        assert!(v.newer("0.23.0").is_some(), "the next one shows again");
        assert!(!v.is_time_to_look(now + day - 1) && v.is_time_to_look(now + day));
    }

    #[test]
    fn u9_two_changes_at_once_both_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("swoomo/versions.json");
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| (0..50).for_each(|_| drop(Versions::change_in(&path, |v| v.later += 1).unwrap())));
            }
        });
        assert_eq!(Versions::change_in(&path, |_| {}).unwrap().later, 400);
    }

    #[test]
    fn u9_the_file_of_another_program_is_not_ours() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (place, mounted) = (root.join("home/.local/lib/swoomo"), root.join("mounted"));
        let file = Some(PathBuf::from("/downloads/Swoomo-x86_64.AppImage"));
        assert_eq!(file_of(&mounted.join("usr/lib/swoomo/swoomo"), &place, Some(&mounted), file.clone()), file);
        // A terminal that is an AppImage itself has started this one.
        assert_eq!(file_of(Path::new("/usr/lib/swoomo/swoomo"), &place, Some(&mounted), file.clone()), None);
        assert_eq!(file_of(Path::new("/usr/lib/swoomo/swoomo"), &place, None, file), None);
        // Unpacked, also while an update has put it aside.
        for own in ["unpacked", "unpacked.previous"] {
            assert_eq!(file_of(&place.join(own).join("usr/lib/swoomo/swoomo"), &place, None, None), Some(place.join(FILE)));
        }
    }
}

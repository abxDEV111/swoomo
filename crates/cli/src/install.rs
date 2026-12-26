//! U9. Puts Swoomo into the home folder and into the menu, without a password.
//! `packaging/install.sh` calls this after its download, and the window for somebody
//! who has downloaded the file by hand. What lies where is in
//! `swoomo_control::versions::own_place`.

use crate::update::beside;
use anyhow::{Context, bail, ensure};
use std::ffi::OsStr;
use std::fs::Permissions;
use std::io::Read;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use swoomo_control::versions::{FILE, Placed, Versions, is_newer, own_place, running_file};

const COMMANDS: [&str; 2] = ["swoomo", "swoomo-app"];
/// The same ones that the packages have.
const ENTRY: &str = include_str!("../../../packaging/swoomo.desktop");
const ICON: &str = include_str!("../../../packaging/swoomo.svg");
/// The version of this program. scripts/made-up-release.py changes it in the finished
/// file, so the compiler must not work with it.
pub fn mine() -> &'static str {
    std::hint::black_box(env!("CARGO_PKG_VERSION"))
}

/// Even a slow computer starts it in this time.
const PATIENCE: Duration = Duration::from_secs(60);

pub fn install(mut args: lexopt::Parser) -> anyhow::Result<()> {
    use lexopt::prelude::*;
    let mut undo = false;
    while let Some(a) = args.next()? {
        match a {
            Long("undo") => undo = true,
            _ => return Err(a.unexpected().into()),
        }
    }
    let place = own_place()?;
    if undo {
        return remove(&place);
    }
    let from = running_file().context("only the AppImage of Swoomo can be added to the menu")?;
    let to = place.join(FILE);
    if from.canonicalize().ok() != to.canonicalize().ok() || !to.exists() {
        copy(&from, &to)?;
    }
    link(&place)?;
    let bin = home()?.join(".local/bin");
    std::fs::create_dir_all(&bin)?;
    for name in COMMANDS {
        let command = bin.join(name);
        match std::fs::read_link(&command) {
            Ok(old) if old.starts_with(&place) => {}
            // Somebody else's program.
            _ if command.symlink_metadata().is_ok() => eprintln!("{} is another program, so it stays as it is", command.display()),
            _ => symlink(place.join(name), &command).with_context(|| format!("Swoomo cannot write into the folder {}", bin.display()))?,
        }
    }
    let (entry, icon) = menu()?;
    write(&icon, ICON)?;
    write(&entry, &entry_for(&place.join("swoomo-app"), &icon))?;
    println!("Swoomo {} is in the menu now.", mine());
    Ok(())
}

fn home() -> anyhow::Result<PathBuf> {
    Ok(PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?))
}

/// The entry in the menu, and its icon.
fn menu() -> anyhow::Result<(PathBuf, PathBuf)> {
    let set = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|v| v.is_absolute());
    let data = set.map_or_else(|| Ok(home()?.join(".local/share")), anyhow::Ok)?;
    Ok((data.join("applications/swoomo.desktop"), data.join("icons/hicolor/scalable/apps/swoomo.svg")))
}

fn write(to: &Path, text: &str) -> anyhow::Result<()> {
    let folder = to.parent().context("path has no folder")?;
    let new = beside(to, ".new");
    let done = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&new, text)).and_then(|()| std::fs::rename(&new, to));
    done.with_context(|| format!("Swoomo cannot write into the folder {}", folder.display()))
}

/// The entry with the whole path, because not every desktop looks into
/// `~/.local/bin`, and a running one does not notice a new icon.
fn entry_for(app: &Path, icon: &Path) -> String {
    let mut quoted = String::from("\"");
    for c in app.to_string_lossy().chars() {
        match c {
            // Once for the quotes, and once more for the file.
            '\\' => quoted += r"\\\\",
            '"' | '`' | '$' => quoted.extend(['\\', '\\', c]),
            '%' => quoted += "%%",
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    let icon = icon.to_string_lossy().replace('\\', r"\\");
    ENTRY.replace("Exec=swoomo-app", &format!("Exec={quoted}")).replace("Icon=swoomo", &format!("Icon={icon}"))
}

/// From where somebody has put it to where updates find it.
fn copy(from: &Path, to: &Path) -> anyhow::Result<()> {
    let mine = mine();
    let there = to.exists().then(|| version_of(to).ok()).flatten();
    if let Some(v) = there.as_ref().filter(|v| is_newer(v, mine)) {
        bail!("a newer Swoomo is installed already ({v})");
    }
    // The same one is there, and starts. So the version before it stays, too.
    if there.as_deref() == Some(mine) {
        return Ok(());
    }
    let place = to.parent().context("path has no folder")?;
    let new = beside(to, ".new");
    let whole = std::fs::create_dir_all(place).and_then(|()| std::fs::copy(from, &new));
    let done = whole.with_context(|| format!("Swoomo cannot write into the folder {}", place.display())).and_then(|_| put(&new, try_out(&new, mine)?, to));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
        return done;
    }
    let before = there.map(|version| Placed { version, file: beside(to, ".previous") });
    Versions::change(|v| v.previous = before)?;
    Ok(())
}

/// What a Swoomo says when it is asked for its version.
fn asked(program: &Path) -> anyhow::Result<String> {
    // It must not take itself for this one.
    let clean = ["APPIMAGE", "APPDIR", "ARGV0", "OWD", "LD_LIBRARY_PATH"].iter().fold(Command::new(program), |mut c, name| {
        c.env_remove(name);
        c
    });
    let mut c = { clean }.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let since = Instant::now();
    let ended = loop {
        if let Some(e) = c.try_wait()? {
            break e;
        }
        if since.elapsed() > PATIENCE {
            let _ = c.kill();
            let _ = c.wait();
            bail!("it does not answer");
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let mut said = String::new();
    c.stdout.take().context("no answer")?.read_to_string(&mut said)?;
    ensure!(ended.success(), "it does not start");
    Ok(said.trim().strip_prefix("swoomo ").context("it is not Swoomo")?.to_owned())
}

/// Asks the file itself, because a window can be older than its file.
pub fn version_of(file: &Path) -> anyhow::Result<String> {
    let unpacked = file.with_file_name("unpacked").join("AppRun");
    asked(file).or_else(|e| if file.ends_with(Path::new("swoomo").join(FILE)) && unpacked.exists() { asked(&unpacked) } else { Err(e) })
}

/// Starts the new one before anybody relies on it. Some computers lack what an
/// AppImage needs to start (FUSE). There it is unpacked: the folder comes back.
pub fn try_out(new: &Path, version: &str) -> anyhow::Result<Option<PathBuf>> {
    std::fs::set_permissions(new, Permissions::from_mode(0o755))?;
    let right = |said: anyhow::Result<String>| said.is_ok_and(|v| v == version);
    if right(asked(new)) {
        return Ok(None);
    }
    let folder = new.with_file_name("unpacked.new");
    let unpack = || -> anyhow::Result<()> {
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder)?;
        let done = Command::new(new).arg("--appimage-extract").current_dir(&folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
        let starts = done.success() && right(asked(&folder.join("squashfs-root/AppRun")));
        ensure!(starts, "it does not start");
        Ok(())
    };
    let done = unpack();
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&folder);
        bail!("the new version does not start on this computer");
    }
    Ok(Some(folder))
}

/// Whether this is the file of the installed Swoomo.
fn is_installed(file: &Path) -> bool {
    own_place().is_ok_and(|p| file == p.join(FILE))
}

/// Puts the new file in the place of the old one. The old one stays beside it.
pub fn put(new: &Path, unpacked: Option<PathBuf>, file: &Path) -> anyhow::Result<()> {
    let place = file.parent().context("path has no folder")?;
    if file.exists() {
        let before = beside(file, ".previous");
        let _ = std::fs::remove_file(&before);
        // Until the last step, the old one is there under its own name. Some disks
        // cannot give a file two names.
        std::fs::hard_link(file, &before).or_else(|_| std::fs::copy(file, &before).map(drop)).context("the version before cannot be kept")?;
    }
    if is_installed(file) {
        let (now, before) = (place.join("unpacked"), place.join("unpacked.previous"));
        let _ = std::fs::remove_dir_all(&before);
        if now.exists() {
            std::fs::rename(&now, &before)?;
        }
        if let Some(u) = unpacked {
            std::fs::rename(u.join("squashfs-root"), &now)?;
            std::fs::remove_dir_all(u)?;
        }
    } else if let Some(u) = unpacked {
        std::fs::remove_dir_all(u)?;
    }
    std::fs::rename(new, file)?;
    if is_installed(file) {
        link(place)?;
    }
    // The names of files are safe only when their folder is.
    std::fs::File::open(place)?.sync_all()?;
    Ok(())
}

/// The way back. The newer one is gone then.
pub fn put_back(file: &Path) -> anyhow::Result<()> {
    let place = file.parent().context("path has no folder")?;
    if is_installed(file) {
        let (now, before) = (place.join("unpacked"), place.join("unpacked.previous"));
        let _ = std::fs::remove_dir_all(&now);
        if before.exists() {
            std::fs::rename(before, now)?;
        }
    }
    std::fs::rename(beside(file, ".previous"), file).with_context(|| format!("Swoomo cannot write into the folder {}", place.display()))?;
    if is_installed(file) { link(place) } else { Ok(()) }
}

/// Both commands lead to the file, or to what was unpacked.
fn link(place: &Path) -> anyhow::Result<()> {
    let to = if place.join("unpacked/AppRun").exists() { "unpacked/AppRun" } else { FILE };
    for name in COMMANDS {
        let command = place.join(name);
        if std::fs::read_link(&command).is_ok_and(|t| t == OsStr::new(to)) {
            continue;
        }
        let new = beside(&command, ".new");
        let _ = std::fs::remove_file(&new);
        symlink(to, &new)?;
        std::fs::rename(new, command)?;
    }
    Ok(())
}

/// The new version knows best what its entry in the menu looks like.
pub fn renew_entry(file: &Path) -> anyhow::Result<()> {
    if is_installed(file) {
        let done = Command::new(file.with_file_name("swoomo")).arg("install").stdin(Stdio::null()).stdout(Stdio::null()).status();
        if !done.is_ok_and(|d| d.success()) {
            eprintln!("the entry in the menu is still the one before");
        }
    }
    Ok(())
}

/// Takes everything away that `install` has made, and nothing else.
fn remove(place: &Path) -> anyhow::Result<()> {
    ensure!(place.join(FILE).exists(), "Swoomo is not installed here");
    // Shortcuts that lead to it.
    let _ = Command::new(place.join("swoomo-app")).arg("--forget").stdin(Stdio::null()).status();
    let bin = home()?.join(".local/bin");
    for name in COMMANDS {
        if std::fs::read_link(bin.join(name)).is_ok_and(|t| t.starts_with(place)) {
            std::fs::remove_file(bin.join(name))?;
        }
    }
    let (entry, icon) = menu()?;
    for f in [&entry, &icon] {
        let _ = std::fs::remove_file(f);
    }
    for folder in ["unpacked", "unpacked.previous", "unpacked.new"] {
        let _ = std::fs::remove_dir_all(place.join(folder));
    }
    for name in ["swoomo", "swoomo-app", FILE] {
        for end in ["", ".new", ".previous"] {
            let _ = std::fs::remove_file(place.join(format!("{name}{end}")));
        }
    }
    let _ = std::fs::remove_dir(place);
    println!("Swoomo is removed. Your recordings and settings stay.");
    for (path, command) in [("/etc/udev/rules.d/70-swoomo-clicks.rules", "sudo rm"), ("/usr/local/lib/swoomo", "sudo rm -r")] {
        if Path::new(path).exists() {
            println!("You allowed this with your password, and can undo it: {command} {path}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u9_the_entry_in_the_menu_names_whole_paths() {
        let e = entry_for(Path::new("/home/me/.local/lib/swoomo/swoomo-app"), Path::new("/home/me/swoomo.svg"));
        assert!(e.contains("\nExec=\"/home/me/.local/lib/swoomo/swoomo-app\"\n") && e.contains("\nExec=\"/home/me/.local/lib/swoomo/swoomo-app\" --record\n"));
        assert!(e.contains("\nIcon=/home/me/swoomo.svg\n") && !e.contains("Exec=swoomo"));
        let odd = entry_for(Path::new(r#"/home/50% $me/a\b"c"#), Path::new(r"/home/a\b"));
        assert!(odd.contains(r#"Exec="/home/50%% \\$me/a\\\\b\\"c""#) && odd.contains(r"Icon=/home/a\\b"), "{odd}");
    }
}

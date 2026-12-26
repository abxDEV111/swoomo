//! C10. On Wayland, no program may see the keyboard. `sudo swoomo allow-keys`
//! allows it for one of ours, which passes on shortcuts and nothing else.
//!
//! It is copied to a place that only the administrator can change, and gets the
//! group that may read keyboards. The user does not get into that group: then
//! every program could read everything.

use anyhow::{Context, bail, ensure};
use std::ffi::CString;
use std::fs::Permissions;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, chown};
use std::path::Path;
use swoomo_capture::portal::ALLOWED;
use swoomo_control::program;

pub fn allow_keys(mut args: lexopt::Parser) -> anyhow::Result<()> {
    use lexopt::prelude::*;
    let mut undo = false;
    while let Some(a) = args.next()? {
        match a {
            Long("undo") => undo = true,
            _ => return Err(a.unexpected().into()),
        }
    }
    let to = Path::new(ALLOWED);
    let folder = to.parent().context("no folder")?;
    ensure!(rustix::process::geteuid().is_root(), "only the administrator can allow this. Put `sudo` in front");
    if undo {
        match std::fs::remove_file(to) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).with_context(|| format!("cannot delete {ALLOWED}")),
            _ => {}
        }
        let _ = std::fs::remove_dir(folder);
        println!("Swoomo may not see shortcuts any more.");
        return Ok(());
    }
    let from = program("swoomo-keys");
    let helper = std::fs::read(&from).with_context(|| format!("cannot read {}", from.display()))?;
    let group = readers()?;
    std::fs::create_dir_all(folder)?;
    install(&helper, to, group).with_context(|| format!("cannot write {ALLOWED}"))?;
    println!("Swoomo can show your shortcuts now. It passes on nothing that you type.\nTo undo this: sudo swoomo allow-keys --undo");
    Ok(())
}

/// The group that may read keyboards here.
fn readers() -> anyhow::Result<u32> {
    let devices = std::fs::read_dir("/dev/input").context("no keyboard was found")?.flatten();
    let events = devices.filter(|e| e.file_name().to_string_lossy().starts_with("event"));
    match events.filter_map(|e| e.metadata().ok()).find(|m| m.gid() != 0 && m.mode() & 0o040 != 0) {
        Some(m) => Ok(m.gid()),
        None => bail!("on this system, no group may read keyboards"),
    }
}

/// Nobody can start it before it is whole.
fn install(helper: &[u8], to: &Path, group: u32) -> anyhow::Result<()> {
    let new = to.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    f.write_all(helper)?;
    f.sync_all()?;
    drop(f);
    chown(&new, Some(rustix::process::geteuid().as_raw()), Some(group))?;
    // Changing the group takes this mark away, so it comes after that.
    std::fs::set_permissions(&new, Permissions::from_mode(0o2755))?;
    std::fs::rename(&new, to)?;
    // Some disks ignore the mark.
    let path = CString::new(to.as_os_str().as_encoded_bytes())?;
    let about = rustix::fs::statvfs(path.as_c_str())?;
    ensure!(!about.f_flag.contains(rustix::fs::StatVfsMountFlags::NOSUID), "this disk does not let a program have rights of its own");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c10_the_helper_gets_its_group() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("swoomo-keys");
        let own = std::fs::metadata(dir.path()).unwrap().gid();
        // The second one takes the place of the first.
        for text in [&b"one"[..], b"two"] {
            match install(text, &to, own) {
                Ok(()) => {}
                Err(e) => assert!(format!("{e:#}").contains("this disk"), "{e:#}"),
            }
            let m = std::fs::metadata(&to).unwrap();
            assert_eq!((std::fs::read(&to).unwrap(), m.mode() & 0o7777, m.gid()), (text.to_vec(), 0o2755, own));
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

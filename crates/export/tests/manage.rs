//! U8. Renaming projects, throwing them away, and their small pictures.

use std::fs;
use std::path::Path;
use swoomo_export::{No, cover, has_trash, hold, rename, size_of, throw_away};
use swoomo_project::{Backend, Edit, Project, Recording, Source, SourceKind, State};

/// Only what a project needs to be one.
fn project(folder: &Path, name: &str) -> Project {
    let p = Project::create(folder, name).unwrap();
    let mut r = Recording::new(Backend::Fake, Source { kind: SourceKind::Screen, name: "Test".into(), crop: None }, 1000);
    r.state = State::Finished;
    p.save(&r).unwrap();
    p
}

/// The small copy of a project, as `folder` makes it.
fn copy_of(cache: &Path) -> Vec<std::path::PathBuf> {
    fs::read_dir(cache).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

#[test]
fn u8_a_project_gets_another_name() {
    let t = tempfile::tempdir().unwrap();
    let p = project(t.path(), "First");
    let q = rename(&p, "  Für Köln: 10:30  ", None).unwrap();
    assert!(q.dir().ends_with("Für Köln: 10:30.swoomo") && !p.dir().exists(), "{q:?}");
    q.load().unwrap();
    // The same name again changes nothing.
    assert_eq!(rename(&q, "Für Köln: 10:30", None).unwrap().dir(), q.dir());
    let other = project(t.path(), "Other");
    assert!(matches!(rename(&other, "Für Köln: 10:30", None), Err(No::Taken)));
    for bad in ["", "   ", ".hidden", "a/b", "../up", "two\nlines", &"x".repeat(300)] {
        assert!(matches!(rename(&other, bad, None), Err(No::BadName)), "{bad}");
    }
    assert!(other.dir().exists());
    // Names may have points in them.
    assert!(rename(&other, "Version 1.2", None).unwrap().dir().ends_with("Version 1.2.swoomo"));
}

#[test]
fn u8_nobody_moves_a_project_that_is_open_elsewhere() {
    let t = tempfile::tempdir().unwrap();
    let p = project(t.path(), "Open");
    let (first, second) = (hold(p.dir()).unwrap(), hold(p.dir()).unwrap());
    assert!(matches!(rename(&p, "Else", None), Err(No::InUse)));
    drop(first);
    assert!(matches!(throw_away(&p, None), Err(No::InUse)));
    assert!(p.dir().exists());
    drop(second);
    rename(&p, "Else", None).unwrap();
}

/// All in one test, because the place of the trash comes from the environment.
#[test]
fn u8_the_trash_keeps_a_project_until_someone_wants_it_back() {
    let t = tempfile::tempdir().unwrap();
    let (data, cache, videos) = (t.path().join("data"), t.path().join("cache"), t.path().join("My videos"));
    // SAFETY: no other test of this file reads it.
    unsafe { std::env::set_var("XDG_DATA_HOME", &data) };
    fs::create_dir_all(&videos).unwrap();
    let p = project(&videos, "Köln 100 %");
    p.save_edit(&Edit::default()).unwrap();
    assert!(has_trash(p.dir()));
    assert!(!data.exists(), "looking makes nothing");

    let gone = throw_away(&p, Some(&cache)).unwrap().unwrap();
    assert!(!p.dir().exists());
    let info = fs::read_to_string(data.join("Trash/info/Köln 100 %.swoomo.trashinfo")).unwrap();
    let path = videos.display().to_string().replace(' ', "%20") + "/K%C3%B6ln%20100%20%25.swoomo";
    assert!(info.starts_with(&format!("[Trash Info]\nPath={path}\nDeletionDate=20")), "{info}");
    assert!(data.join("Trash/files/Köln 100 %.swoomo/recording.json").is_file());

    // A second one with the same name has room beside it, and the place is taken now.
    let second = project(&videos, "Köln 100 %");
    let also = throw_away(&second, None).unwrap().unwrap();
    assert!(data.join("Trash/files/Köln 100 % 2.swoomo").is_dir());
    also.restore().unwrap();
    assert!(matches!(gone.restore(), Err(No::Taken)));
    rename(&second, "Second", None).unwrap();
    assert_eq!(gone.restore().unwrap().dir(), p.dir());
    assert_eq!(fs::read_dir(data.join("Trash/info")).unwrap().count(), 0);
    assert_eq!(fs::read_dir(data.join("Trash/files")).unwrap().count(), 0);
}

#[test]
fn u8_a_small_copy_follows_its_project() {
    let t = tempfile::tempdir().unwrap();
    let (cache, p) = (t.path().join("cache"), project(t.path(), "First"));
    // Without a picture there is no cover, but its folder is there.
    assert!(cover(&p, 90, Some(&cache)).is_err());
    let [dir] = &copy_of(&cache)[..] else { panic!("one folder") };
    fs::write(dir.join("piece"), [0; 1000]).unwrap();
    let q = rename(&p, "Second", Some(&cache)).unwrap();
    // Otherwise this would delete it.
    swoomo_export::clean(&cache, 1_000_000, None);
    assert!(dir.join("piece").exists());
    assert_eq!(fs::read(dir.join("of")).unwrap(), q.dir().canonicalize().unwrap().as_os_str().as_encoded_bytes());
}

#[test]
fn u8_the_size_counts_everything_inside() {
    let t = tempfile::tempdir().unwrap();
    let p = project(t.path(), "Size");
    let before = size_of(p.dir());
    fs::write(p.media("screen-0001.mkv").unwrap(), vec![0; 5000]).unwrap();
    assert_eq!(size_of(p.dir()), before + 5000);
}

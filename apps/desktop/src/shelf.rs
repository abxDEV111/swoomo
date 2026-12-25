//! L1, L13, R20. What is kept for all videos: looks with a name, favourite
//! backgrounds, and how the last video looked.
//!
//! All of it lies in the folder of the settings. A look is one file with its
//! picture in it, the same that people send to each other. The pictures of the
//! others lie in a folder beside them.

use crate::settings::NewLook;
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use swoomo_control::config_folder;
use swoomo_export::{pack, unpack};
use swoomo_project::{Color, Edit, Look, Sound, Wall, write_atomic};

/// L1. A background that someone likes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Favourite {
    pub colors: (Color, Color),
    #[serde(default)]
    pub wall: Option<Wall>,
}

/// Where everything lies. Tests use another folder.
#[derive(Debug, Clone)]
pub struct Shelf(PathBuf);

/// A name that can also be the name of a file.
fn tidy(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "/\\".contains(c) { '-' } else { c }).collect();
    clean.trim().trim_start_matches('.').trim_start().chars().take(Look::NAME).collect::<String>().trim_end().into()
}

fn read_look(path: &Path) -> anyhow::Result<Look> {
    let mut bytes = vec![];
    std::fs::File::open(path)?.take(Look::MOST + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= Look::MOST, "this is not a look from Swoomo");
    Look::from_bytes(&bytes)
}

impl Shelf {
    pub fn open() -> Self {
        // Without a home there is no such folder, and nothing can be kept.
        Self(config_folder().unwrap_or_else(|_| "/dev/null/swoomo".into()))
    }

    #[cfg(test)]
    pub fn at(dir: &Path) -> Self {
        Self(dir.to_owned())
    }

    #[cfg(test)]
    pub fn nowhere() -> Self {
        Self("/dev/null/swoomo".into())
    }

    fn looks(&self) -> PathBuf {
        self.0.join("looks")
    }

    /// For the pictures of favourites and of the last look.
    pub fn pictures(&self) -> PathBuf {
        self.0.join("pictures")
    }

    fn file(&self, name: &str) -> PathBuf {
        self.looks().join(format!("{}.{}", tidy(name), Look::EXTENSION))
    }

    /// The names of all looks, as people sort them, and when each was written.
    pub fn all(&self) -> Vec<(String, SystemTime)> {
        let files = std::fs::read_dir(self.looks()).into_iter().flatten().flatten().map(|e| e.path());
        let one = |p: PathBuf| Some((p.file_stem()?.to_str()?.to_owned(), p.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH)));
        let mut all: Vec<_> = files.filter(|p| p.extension().is_some_and(|e| e == Look::EXTENSION)).filter_map(one).collect();
        all.sort_by_key(|(n, _)| n.to_lowercase());
        all
    }

    /// Whether anything is left of what was typed.
    pub fn is_name(text: &str) -> bool {
        !tidy(text).is_empty()
    }

    pub fn has(&self, name: &str) -> bool {
        Self::is_name(name) && self.file(name).exists()
    }

    pub fn look(&self, name: &str) -> anyhow::Result<Look> {
        read_look(&self.file(name))
    }

    /// Keeps how a video looks. `pictures` is the folder of its recording. The
    /// name can change a little.
    pub fn keep(&self, name: &str, edit: &Edit, pictures: &Path) -> anyhow::Result<String> {
        self.put(pack(&tidy(name), edit, pictures))
    }

    fn put(&self, look: Look) -> anyhow::Result<String> {
        let bytes = look.to_bytes()?;
        std::fs::create_dir_all(self.looks())?;
        write_atomic(&self.file(&look.name), &bytes)?;
        Ok(look.name)
    }

    pub fn delete(&self, name: &str) -> anyhow::Result<()> {
        Ok(std::fs::remove_file(self.file(name))?)
    }

    /// L13. The look as a file for someone else.
    pub fn send(&self, name: &str, to: &Path) -> anyhow::Result<()> {
        write_atomic(to, &self.look(name)?.to_bytes()?)
    }

    /// L13. A look that someone else has sent. It never replaces another one.
    pub fn receive(&self, from: &Path) -> anyhow::Result<String> {
        let mut look = read_look(from).with_context(|| format!("cannot read {}", from.display()))?;
        // It comes from anybody, so only real pixels may stay of it.
        look.picture = look.picture.map(|p| swoomo_export::clean_picture(&p)).transpose()?;
        let stem = from.file_stem().unwrap_or_default().to_string_lossy();
        let name = Some(tidy(&look.name)).filter(|n| !n.is_empty()).or(Some(tidy(&stem)).filter(|n| !n.is_empty())).unwrap_or_else(|| "Swoomo".into());
        let free = |n: usize| {
            let end = if n == 1 { String::new() } else { format!(" {n}") };
            name.chars().take(Look::NAME - end.len()).collect::<String>() + &end
        };
        look.name = (1..).map(free).find(|n| !self.has(n) || self.look(n).is_ok_and(|l| Look { name: look.name.clone(), ..l } == look)).unwrap_or_default();
        self.put(look)
    }

    /// Gives this recording a look with a name.
    pub fn wear(&self, name: &str, edit: &mut Edit, pictures: &Path) -> anyhow::Result<()> {
        edit.wear(&unpack(self.look(name)?, pictures)?);
        Ok(())
    }

    /// R20. Remembers how the last video looked. `import` is whether another
    /// program made it.
    pub fn keep_last(&self, edit: &Edit, pictures: &Path, import: bool) -> anyhow::Result<()> {
        let mut look = unpack(pack("", edit, pictures), &self.pictures())?;
        // These depend on the camera and on the voice, and not on the video. One of
        // another program knows neither, so they stay as they were.
        let before = if import { self.last().unwrap_or_default() } else { edit.clone() };
        (look.camera.delay, look.sound.voice) = (before.camera.delay, before.sound.voice);
        std::fs::create_dir_all(&self.0)?;
        write_atomic(&self.0.join("last-look.json"), &serde_json::to_vec_pretty(&look)?)?;
        self.clear();
        Ok(())
    }

    fn last(&self) -> Option<Edit> {
        let look = serde_json::from_slice::<serde_json::Value>(&std::fs::read(self.0.join("last-look.json")).ok()?).ok()?;
        // A2. Before that, nobody could say how a voice should sound.
        let knows_voice = look.get("sound").is_some();
        let mut edit = Edit::from_value(look).ok()?;
        if !knows_voice {
            edit.sound = Sound::default();
        }
        Some(edit)
    }

    /// R20. Gives a new recording the look that the settings say.
    pub fn dress(&self, look: &NewLook, edit: &mut Edit, pictures: &Path) -> anyhow::Result<()> {
        match look {
            NewLook::Last => self.wear_last(edit, pictures),
            NewLook::Named(name) if self.has(name) => self.wear(name, edit, pictures),
            NewLook::Named(_) | NewLook::Usual => Ok(()),
        }
    }

    /// R20. Gives a new recording the look of the last video, if there is one.
    pub fn wear_last(&self, edit: &mut Edit, pictures: &Path) -> anyhow::Result<()> {
        if let Some(last) = self.last() {
            (edit.camera.delay, edit.sound.voice) = (last.camera.delay, last.sound.voice);
            edit.wear(&unpack(pack("", &last, &self.pictures()), pictures)?);
        }
        Ok(())
    }

    /// L1. The favourite backgrounds, in the order in which they came.
    pub fn favourites(&self) -> Vec<Favourite> {
        std::fs::read(self.0.join("favourites.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn set_favourites(&self, all: &[Favourite]) -> anyhow::Result<()> {
        std::fs::create_dir_all(&self.0)?;
        write_atomic(&self.0.join("favourites.json"), &serde_json::to_vec_pretty(all)?)?;
        self.clear();
        Ok(())
    }

    /// A favourite for this background. `pictures` is the folder of its recording.
    pub fn favourite(&self, colors: (Color, Color), wall: Option<&Wall>, pictures: &Path) -> anyhow::Result<Favourite> {
        Ok(Favourite { colors, wall: wall.map(|w| copied(w, pictures, &self.pictures())).transpose()? })
    }

    /// The same background for a recording with this folder for pictures.
    pub fn taken(&self, f: &Favourite, pictures: &Path) -> anyhow::Result<Option<Wall>> {
        f.wall.as_ref().map(|w| copied(w, &self.pictures(), pictures)).transpose()
    }

    /// Whether this picture of a favourite is the same as the one there.
    pub fn is_same(&self, file: &str, other: &Path) -> bool {
        let (a, b) = (self.pictures().join(file), other);
        let long = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
        long(&a).is_some_and(|l| long(b) == Some(l)) && std::fs::read(a).ok() == std::fs::read(b).ok()
    }

    /// Deletes the pictures that nothing here uses any more.
    fn clear(&self) {
        let own = |w: Option<Wall>| if let Some(Wall::Own(file)) = w { Some(file) } else { None };
        let mut used: HashSet<String> = self.favourites().into_iter().filter_map(|f| own(f.wall)).collect();
        used.extend(self.last().and_then(|e| own(e.frame?.wall)));
        swoomo_export::clear_pictures(&self.pictures(), &used);
    }
}

/// The same picture in another folder.
fn copied(w: &Wall, from: &Path, to: &Path) -> anyhow::Result<Wall> {
    Ok(match w {
        Wall::Drawn(_) => w.clone(),
        Wall::Own(file) => {
            let path = from.join(file);
            let bytes = std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
            Wall::Own(swoomo_export::keep_picture(&bytes, to)?)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::{Frame, Voice};

    /// One pixel.
    fn png(color: u8) -> Vec<u8> {
        let mut out = vec![];
        let mut e = png::Encoder::new(&mut out, 1, 1);
        e.set_color(png::ColorType::Rgba);
        e.write_header().unwrap().write_image_data(&[color, 0, 0, 255]).unwrap();
        out
    }

    fn edit(wall: Option<Wall>) -> Edit {
        Edit { frame: Some(Frame { wall, padding: 33.0, ..Frame::default() }), shape: Some((1, 1)), ..Edit::default() }
    }

    fn names(shelf: &Shelf) -> Vec<String> {
        shelf.all().into_iter().map(|l| l.0).collect()
    }

    fn places() -> (tempfile::TempDir, Shelf, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let (shelf, a, b) = (Shelf(dir.path().join("config")), dir.path().join("a"), dir.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("4.png"), png(200)).unwrap();
        (dir, shelf, a, b)
    }

    #[test]
    fn l13_looks_are_kept_sent_and_received() {
        let (dir, shelf, a, b) = places();
        assert!(shelf.all().is_empty());
        assert_eq!(shelf.keep(" ../Mine/ä ", &edit(Some(Wall::Own("4.png".into()))), &a).unwrap(), "-Mine-ä");
        shelf.keep("plain", &edit(None), &a).unwrap();
        assert!(shelf.keep(" . ", &edit(None), &a).is_err());
        assert_eq!(names(&shelf), ["-Mine-ä", "plain"]);

        let mut new = Edit { cursor_size: 4.0, ..Edit::default() };
        shelf.wear("-Mine-ä", &mut new, &b).unwrap();
        assert_eq!((new.shape, new.cursor_size, new.frame), (Some((1, 1)), 1.0f32.max(Edit::default().cursor_size), edit(Some(Wall::Own("1.png".into()))).frame));
        assert_eq!(std::fs::read(b.join("1.png")).unwrap(), png(200));

        let file = dir.path().join("for you.swoomo-look");
        shelf.send("-Mine-ä", &file).unwrap();
        // Not once more if it is the same, and never over another one.
        let first = shelf.receive(&file).unwrap();
        shelf.keep("-Mine-ä", &edit(None), &a).unwrap();
        let second = shelf.receive(&file).unwrap();
        assert_eq!((shelf.receive(&file).unwrap(), second.as_str()), (second.clone(), "-Mine-ä 2"), "{first}");
        assert_eq!(shelf.look("-Mine-ä").unwrap().picture, None);
        shelf.delete("plain").unwrap();
        assert!(!shelf.has("plain") && !shelf.has("") && shelf.look("plain").is_err());

        std::fs::write(&file, "something else").unwrap();
        assert!(format!("{:#}", shelf.receive(&file).unwrap_err()).contains("not a look"));
        // No picture at all, although it says so.
        let bad = Look { name: "bad".into(), edit: edit(Some(Wall::Own("1.png".into()))), picture: Some(b"#!/bin/sh".to_vec()) };
        std::fs::write(&file, bad.to_bytes().unwrap()).unwrap();
        assert!(shelf.receive(&file).is_err() && !shelf.has("bad"));
    }

    #[test]
    fn r20_a_new_recording_looks_like_the_last_video() {
        let (_dir, shelf, a, b) = places();
        let mut new = Edit::default();
        shelf.wear_last(&mut new, &b).unwrap();
        assert_eq!(new, Edit::default(), "there is no last one yet");
        let mut last = edit(Some(Wall::Own("4.png".into())));
        (last.camera.delay, last.clips) = (70, vec![swoomo_project::Clip::new(1, 9, 1.0)]);
        shelf.keep_last(&last, &a, false).unwrap();
        // The recording of the last video is gone.
        std::fs::remove_dir_all(&a).unwrap();
        shelf.wear_last(&mut new, &b).unwrap();
        assert_eq!((new.camera.delay, new.clips.len(), new.shape), (70, 0, Some((1, 1))));
        assert_eq!(new.frame, edit(Some(Wall::Own("1.png".into()))).frame);
        assert_eq!(std::fs::read(b.join("1.png")).unwrap(), png(200));

        // Or like the usual one, or like one with a name, as long as it is there.
        shelf.keep("Mine", &Edit { cursor_size: 4.0, ..Edit::default() }, &b).unwrap();
        for (look, size, shape) in [(NewLook::Last, 2.0, Some((1, 1))), (NewLook::Usual, 2.0, None), (NewLook::Named("Mine".into()), 4.0, None), (NewLook::Named("gone".into()), 2.0, None)] {
            let mut e = Edit { auto_zoom: false, ..Edit::default() };
            shelf.dress(&look, &mut e, &b).unwrap();
            assert_eq!((e.cursor_size, e.shape, e.auto_zoom), (size, shape, false), "{look:?}");
        }
        // A2. So does a voice sound like in the last video, but not how loud it is
        // there, and never because of a look with a name.
        shelf.keep_last(&Edit { sound: Sound { microphone: 0.5, voice: Voice::Podcast, ..Sound::plain() }, ..Edit::default() }, &b, false).unwrap();
        // R17. The voice in a video of another program says nothing about it.
        shelf.keep_last(&Edit { sound: Sound { voice: Voice::Loud, ..Sound::plain() }, ..Edit::default() }, &b, true).unwrap();
        for (look, voice) in [(NewLook::Last, Voice::Podcast), (NewLook::Named("Mine".into()), Voice::Clean), (NewLook::Usual, Voice::Clean)] {
            let mut e = Edit::default();
            shelf.dress(&look, &mut e, &b).unwrap();
            assert_eq!(e.sound, Sound { voice, ..Sound::default() }, "{look:?}");
        }
        // One from before that says nothing about it.
        std::fs::write(shelf.0.join("last-look.json"), r#"{"schema_version": 11, "cursor_size": 3}"#).unwrap();
        let mut e = Edit::default();
        shelf.wear_last(&mut e, &b).unwrap();
        assert_eq!((e.cursor_size, e.sound), (3.0, Sound::default()));

        std::fs::write(shelf.0.join("last-look.json"), "{broken").unwrap();
        let mut other = Edit::default();
        shelf.wear_last(&mut other, &b).unwrap();
        assert_eq!(other, Edit::default());
    }

    #[test]
    fn l1_favourites_keep_their_pictures() {
        let (_dir, shelf, a, b) = places();
        let own = shelf.favourite(([1; 3], [2; 3]), Some(&Wall::Own("4.png".into())), &a).unwrap();
        let drawn = shelf.favourite(([1; 3], [2; 3]), Some(&Wall::Drawn("silk".into())), &a).unwrap();
        shelf.set_favourites(&[own.clone(), drawn.clone()]).unwrap();
        assert_eq!(shelf.favourites(), [own.clone(), drawn.clone()]);
        assert_eq!(shelf.taken(&own, &b).unwrap(), Some(Wall::Own("1.png".into())));
        assert_eq!(shelf.taken(&drawn, &b).unwrap(), Some(Wall::Drawn("silk".into())));
        assert!(shelf.favourite(([1; 3], [2; 3]), Some(&Wall::Own("7.png".into())), &a).is_err());
        // Once nobody uses it, the picture goes, but not right away, and not as
        // long as it is the last one.
        let picture = shelf.pictures().join("1.png");
        let old = SystemTime::now() - std::time::Duration::from_secs(100);
        std::fs::File::options().write(true).open(&picture).unwrap().set_modified(old).unwrap();
        shelf.set_favourites(std::slice::from_ref(&drawn)).unwrap();
        assert!(picture.exists());
        std::fs::write(a.join("5.png"), png(100)).unwrap();
        let other = shelf.favourite(([1; 3], [2; 3]), Some(&Wall::Own("5.png".into())), &a).unwrap();
        assert_eq!(other.wall, Some(Wall::Own("2.png".into())));
        shelf.set_favourites(&[drawn, other]).unwrap();
        assert!(!picture.exists() && shelf.pictures().join("2.png").exists());
    }
}

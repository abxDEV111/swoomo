//! The project folder. Raw media is never changed after it is written.
//!
//! ```text
//! My recording.swoomo/
//!   recording.json       sources, sizes and sections (this crate: `Recording`)
//!   events.jsonl         cursor, clicks, shortcuts and clock readings (`Event`)
//!   project.json         how the finished video looks (`Edit`)
//!   media/               one file per track and section
//!   cursors/<id>.png     each cursor image once
//!   cursors/shapes.json  what they mean, such as "text" (`Shape`)
//!   pictures/            own pictures that the video shows (`Note`, `Wall`)
//!   music/               own music (`Music`)
//!   voice/               what was spoken afterwards (`Take`)
//! ```
//!
//! Times are `CLOCK_MONOTONIC` nanoseconds, passed in by the caller.

mod camera;
mod cuts;
mod edit;
mod events;
mod item;
mod keys;
mod look;
mod music;
mod note;
mod recording;
mod rows;
mod sound;
mod take;
mod title;
mod zoom;

pub use camera::{BoxShape, CameraLook, CameraPart, View};
pub use cuts::{Clip, Cuts, LEAST, SPEEDS};
pub use edit::{ClickEffect, Color, Crop, Edit, Effect, Frame, Marker};
pub use events::{Event, EventReader, EventWriter, Track};
pub use item::{Comes, Form, Item, Kind};
pub use keys::{KeyLook, KeyPart, KeyPlace, KeyStyle, Pressed};
pub use look::{Look, Wall};
pub use music::{ClickSound, Music};
pub use note::{Motion, Note, NoteKind, TextStyle};
pub use recording::*;
pub use rows::{Row, Rows};
pub use sound::{Sound, VOLUMES};
pub use take::{Piece, Take, Voiced, voiced};
pub use title::Title;
pub use zoom::ZoomPart;

use anyhow::{Context, bail};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use swoomo_cursors::Shape;

pub const EXTENSION: &str = "swoomo";
const RECORDING: &str = "recording.json";
const EVENTS: &str = "events.jsonl";

/// An open project folder.
#[derive(Debug, Clone)]
pub struct Project {
    dir: PathBuf,
}

/// The whole path. FFmpeg takes a short one like "10:30.swoomo" for an address.
fn whole(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_owned())
}

impl Project {
    /// Creates `<parent>/<name>.swoomo`, adding a number if the name is taken.
    pub fn create(parent: &Path, name: &str) -> anyhow::Result<Self> {
        fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
        let parent = whole(parent);
        for n in 1..10_000 {
            let file = if n == 1 { format!("{name}.{EXTENSION}") } else { format!("{name} {n}.{EXTENSION}") };
            let dir = parent.join(file);
            match fs::create_dir(&dir) {
                Ok(()) => {
                    fs::create_dir(dir.join("media"))?;
                    fs::create_dir(dir.join("cursors"))?;
                    return Ok(Self { dir });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e).with_context(|| format!("cannot create {}", dir.display())),
            }
        }
        bail!("too many recordings are called {name}")
    }

    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        if !dir.join(RECORDING).is_file() {
            bail!("{} is not a Swoomo project", dir.display());
        }
        Ok(Self { dir: whole(dir) })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Path of a media file named in `recording.json`. Names may not leave
    /// the media folder, because a project can come from someone else.
    pub fn media(&self, file: &str) -> anyhow::Result<PathBuf> {
        if file.is_empty() || file.contains(['/', '\0']) || file.starts_with('.') {
            bail!("unsafe media file name {file:?}");
        }
        Ok(self.dir.join("media").join(file))
    }

    pub fn cursor_image(&self, id: u32) -> PathBuf {
        self.dir.join("cursors").join(format!("{id}.png"))
    }

    /// E19. Where the user's own pictures lie. `Note::file` is a name in it.
    pub fn pictures(&self) -> PathBuf {
        self.dir.join("pictures")
    }

    /// A3. Where the user's own music lies. `Music::file` is a name in it.
    pub fn music(&self) -> PathBuf {
        self.dir.join("music")
    }

    /// A8. Where voices lie that were recorded afterwards. `Take::file` is a name in
    /// it.
    pub fn voice(&self) -> PathBuf {
        self.dir.join("voice")
    }

    /// Shapes of the cursor images, as far as they are known.
    pub fn save_shapes(&self, shapes: &HashMap<u32, Shape>) -> anyhow::Result<()> {
        let sorted: BTreeMap<_, _> = shapes.iter().collect();
        write_atomic(&self.shapes(), &serde_json::to_vec_pretty(&sorted)?)
    }

    /// None when they were never looked up.
    pub fn load_shapes(&self) -> Option<HashMap<u32, Shape>> {
        serde_json::from_slice(&fs::read(self.shapes()).ok()?).ok()
    }

    fn shapes(&self) -> PathBuf {
        self.dir.join("cursors/shapes.json")
    }

    pub fn save(&self, recording: &Recording) -> anyhow::Result<()> {
        write_atomic(&self.dir.join(RECORDING), &serde_json::to_vec_pretty(recording)?)
    }

    pub fn load(&self) -> anyhow::Result<Recording> {
        let path = self.dir.join(RECORDING);
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        recording::parse(&bytes).with_context(|| format!("cannot open {}", path.display()))
    }

    pub fn event_writer(&self) -> anyhow::Result<EventWriter> {
        EventWriter::append(&self.dir.join(EVENTS))
    }

    /// Events in file order. A torn last line, left by a crash, is skipped.
    pub fn events(&self) -> anyhow::Result<EventReader> {
        EventReader::open(&self.dir.join(EVENTS))
    }
}

/// Projects in `parent` whose recording never finished.
pub fn unfinished(parent: &Path) -> Vec<Project> {
    let Ok(entries) = fs::read_dir(parent) else { return vec![] };
    let mut found: Vec<Project> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == EXTENSION))
        .filter_map(|p| Project::open(&p).ok())
        .filter(|p| p.load().is_ok_and(|r| r.state == State::Recording))
        .collect();
    found.sort_by(|a, b| a.dir.cmp(&b.dir));
    found
}

/// Replaces `path` in one step, so a crash leaves the old or the new file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let dir = path.parent().context("path has no folder")?;
    let mut name = path.file_name().context("path has no name")?.to_owned();
    name.push(".tmp");
    let tmp = dir.join(name);
    let mut f = File::create(&tmp).with_context(|| format!("cannot write {}", tmp.display()))?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(&tmp, path)?;
    // Makes the rename itself survive a power cut.
    File::open(dir)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Recording {
        Recording::new(Backend::Fake, Source { kind: SourceKind::Screen, name: "Test".into(), crop: None }, 1000)
    }

    #[test]
    fn same_name_gets_a_number() {
        let t = tempfile::tempdir().unwrap();
        let a = Project::create(t.path(), "Demo").unwrap();
        let b = Project::create(t.path(), "Demo").unwrap();
        assert!(a.dir().ends_with("Demo.swoomo"));
        assert!(b.dir().ends_with("Demo 2.swoomo"));
    }

    #[test]
    fn r17_a_project_knows_its_whole_path() {
        let t = tempfile::tempdir().unwrap();
        let up: PathBuf = std::env::current_dir().unwrap().components().skip(1).map(|_| "..").collect();
        let short = up.join(t.path().strip_prefix("/").unwrap());
        assert!(short.is_relative());
        let p = Project::create(&short, "10:30").unwrap();
        assert!(p.dir().is_absolute(), "{p:?}");
        p.save(&sample()).unwrap();
        let p = Project::open(&short.join("10:30.swoomo")).unwrap();
        assert!(p.dir().is_absolute(), "{p:?}");
    }

    #[test]
    fn saves_and_finds_unfinished_recordings() {
        let t = tempfile::tempdir().unwrap();
        let p = Project::create(t.path(), "Demo").unwrap();
        assert!(Project::open(p.dir()).is_err(), "no recording.json yet");
        let mut r = sample();
        p.save(&r).unwrap();
        assert_eq!(p.load().unwrap(), r);
        assert_eq!(unfinished(t.path()).len(), 1);
        r.state = State::Finished;
        p.save(&r).unwrap();
        assert!(unfinished(t.path()).is_empty());
        assert!(!p.dir().join("recording.json.tmp").exists());
    }

    #[test]
    fn media_names_cannot_escape_the_project() {
        let t = tempfile::tempdir().unwrap();
        let p = Project::create(t.path(), "Demo").unwrap();
        assert!(p.media("screen-0001.mkv").is_ok());
        for bad in ["", "../x", "/etc/passwd", "a/b", ".hidden", ".."] {
            assert!(p.media(bad).is_err(), "{bad}");
        }
    }
}

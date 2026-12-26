//! L13, R20. The look of a video without what belongs to one recording: it can
//! be kept under a name, given to another recording, and sent to someone as one
//! file.

use crate::{CameraPart, Edit, View, edit};
use anyhow::{anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// L1. A picture behind the recording.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wall {
    /// Ours, by its name. An older Swoomo may not know it, and shows the two
    /// colours.
    Drawn(String),
    /// The name of a file in the project's folder `pictures`.
    Own(String),
}

impl Wall {
    /// None if it could make us read another file.
    pub(crate) fn repaired(self) -> Option<Self> {
        let (Self::Drawn(name) | Self::Own(name)) = &self;
        (!name.is_empty() && !name.contains(['/', '\\', '\0']) && !name.starts_with('.')).then_some(self)
    }
}

/// A look with a name.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub name: String,
    /// What `Edit::look` gives.
    pub edit: Edit,
    /// The own picture behind the recording, as it was in the project's folder.
    pub picture: Option<Vec<u8>>,
}

/// As it is written.
#[derive(Serialize, Deserialize)]
struct Written {
    swoomo_look: u32,
    #[serde(default)]
    name: String,
    look: serde_json::Value,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pictures: BTreeMap<String, String>,
}

/// Raise this when an older Swoomo could not read the file any more. The look in
/// it has the number of `project.json`.
const FORMAT: u32 = 1;

impl Look {
    pub const EXTENSION: &str = "swoomo-look";
    /// Longer names could not be read anywhere.
    pub const NAME: usize = 40;
    /// More than this is no look. Pictures have at most 4096 pixels on a side.
    pub const MOST: u64 = 100 << 20;

    pub fn to_bytes(&self) -> anyhow::Result<Vec<u8>> {
        ensure!(!self.name.is_empty(), "a look needs a name");
        let file = match self.edit.frame.as_ref().and_then(|f| f.wall.as_ref()) {
            Some(Wall::Own(file)) => Some(file.clone()),
            _ => None,
        };
        let pictures = file.zip(self.picture.as_ref()).map(|(f, p)| (f, encode(p))).into_iter().collect();
        Ok(serde_json::to_vec_pretty(&Written { swoomo_look: FORMAT, name: self.name.clone(), look: serde_json::to_value(&self.edit)?, pictures })?)
    }

    /// The file may come from anybody.
    pub fn from_bytes(bytes: &[u8]) -> anyhow::Result<Self> {
        // Where exactly it is not one says nothing to anybody.
        let mut w: Written = serde_json::from_slice(bytes).map_err(|_| anyhow!("this is not a look from Swoomo"))?;
        ensure!(w.swoomo_look <= FORMAT, "it was saved by a newer version of Swoomo");
        let mut edit = edit::read(w.look)?.look();
        let mut picture = None;
        if let Some(f) = &mut edit.frame
            && let Some(Wall::Own(file)) = &f.wall
        {
            picture = w.pictures.remove(file).and_then(|p| decode(&p));
            // Without its picture, the two colours show.
            if picture.is_none() {
                f.wall = None;
            }
        }
        let name: String = w.name.trim().chars().filter(|c| !c.is_control()).take(Self::NAME).collect();
        Ok(Self { name, edit, picture })
    }
}

impl Edit {
    /// Only what is a matter of taste. The rest is as in a new recording.
    pub fn look(&self) -> Self {
        let mut e = Self::default();
        e.wear(self);
        e
    }

    /// Takes over how another video looks, but nothing that belongs to its
    /// recording, such as cuts and texts.
    pub fn wear(&mut self, look: &Self) {
        // Every field by name, so that a new one cannot be forgotten.
        let Self { schema_version: _, auto_zoom: _, zooms: _, style, cursor, cursor_style, cursor_size, frame, steady, hide_idle, cursor_blur, click, click_dip, crop: _, shape, shape_for, fill, clips: _, markers: _, camera, items: _, notes: _, keys, pressed: _, rows: _, sound: _, music: _, takes: _ } = look;
        (self.style, self.cursor, self.cursor_style, self.cursor_size) = (*style, *cursor, *cursor_style, *cursor_size);
        (self.frame, self.steady, self.hide_idle, self.cursor_blur) = (frame.clone(), *steady, *hide_idle, *cursor_blur);
        (self.click, self.click_dip, self.shape, self.fill) = (*click, *click_dip, *shape, *fill);
        self.shape_for.clone_from(shape_for);
        self.keys = *keys;
        self.camera.mirror = camera.mirror;
        // When the camera shows how belongs to the recording, unless nobody has
        // decided it there yet. Nobody would look for a camera that is hidden.
        let (from, one) = (&camera.parts[0], self.camera.parts.len() == 1);
        for p in &mut self.camera.parts {
            let view = if one && from.view != View::Screen { from.view } else { p.view };
            *p = CameraPart { start: p.start, soft: p.soft, view, ..from.clone() };
        }
    }
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64, so that a picture can stand in a text.
fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let all = three.iter().fold(0u32, |a, b| a << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        for i in 0..4 {
            out.push(if i <= three.len() { LETTERS[(all >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn decode(text: &str) -> Option<Vec<u8>> {
    let letters = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(letters.len() * 3 / 4);
    for four in letters.chunks(4) {
        let mut all = 0u32;
        for c in four {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            all = all << 6 | u32::from(v);
        }
        let all = (all << (6 * (4 - four.len()))).to_be_bytes();
        out.extend_from_slice(&all[1..four.len()]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CameraLook, Clip, Crop, Frame, Item, Marker, Note, Sound, ZoomPart};
    use swoomo_motion::Style;

    fn mine() -> Edit {
        let part = CameraPart { size: 0.5, x: 0.0, ..CameraPart::new(0, View::Split) };
        let frame = Frame { padding: 10.0, wall: Some(Wall::Own("3.png".into())), blur: 0.5, ..Frame::default() };
        Edit { style: Style::Smooth, shape: Some((9, 16)), shape_for: Some("instagram-story".into()), fill: true, frame: Some(frame), camera: CameraLook { parts: vec![part], mirror: true, delay: 90 }, ..Edit::default() }
    }

    #[test]
    fn l13_a_look_changes_nothing_that_belongs_to_the_recording() {
        let part = |start, view| CameraPart::new(start, view);
        let old = Edit {
            auto_zoom: false,
            zooms: Some(vec![ZoomPart::default()]),
            crop: Some(Crop { x: 0.1, y: 0.1, width: 0.5, height: 0.5 }),
            clips: vec![Clip::new(5, 90, 2.0)],
            markers: vec![Marker { t: 7, name: "a".into() }],
            items: vec![Item::default()],
            notes: vec![Note::default()],
            sound: Sound { system: 0.5, ..Sound::default() },
            camera: CameraLook { parts: vec![part(0, View::Small), part(9, View::Full)], mirror: false, delay: 20 },
            ..Edit::default()
        };
        let mut new = old.clone();
        new.wear(&mine());
        assert_eq!((new.style, new.shape, new.shape_for.as_deref(), new.fill, &new.frame), (Style::Smooth, Some((9, 16)), Some("instagram-story"), true, &mine().frame));
        assert_eq!(new.camera.parts.iter().map(|p| (p.start, p.view, p.size)).collect::<Vec<_>>(), [(0, View::Small, 0.5), (9, View::Full, 0.5)]);
        assert_eq!((new.camera.mirror, new.camera.delay), (true, 20));
        let back = Edit { style: old.style, shape: None, shape_for: None, fill: false, frame: old.frame.clone(), camera: old.camera.clone(), ..new };
        assert_eq!(back, old);
        // A new recording also gets the view, but never a hidden camera.
        assert_eq!(mine().look().camera.parts[0].view, View::Split);
        let hidden = Edit { camera: CameraLook::hidden(), ..mine() };
        assert_eq!(hidden.look().camera.parts[0].view, View::Small);
        // Once is enough.
        assert_eq!(old.look().look(), old.look());
    }

    #[test]
    fn l13_a_look_travels_as_one_file() {
        let picture: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
        let look = Look { name: "Für Tom".into(), edit: mine().look(), picture: Some(picture) };
        assert_eq!(Look::from_bytes(&look.to_bytes().unwrap()).unwrap(), look);
        // Its picture got lost, or somebody wants another file.
        for (a, b) in [("\"pictures\"", "\"other\""), ("3.png", "../3.png")] {
            let text = String::from_utf8(look.to_bytes().unwrap()).unwrap().replace(a, b);
            let l = Look::from_bytes(text.as_bytes()).unwrap();
            assert_eq!((l.picture, l.edit.frame.unwrap().wall), (None, None), "{a}");
        }
        assert!(Look::from_bytes(b"{\"schema_version\": 1}").is_err() && Look::from_bytes(b"\x89PNG").is_err());
        let newer = br#"{"swoomo_look": 99, "look": {"schema_version": 1}}"#;
        assert!(format!("{:#}", Look::from_bytes(newer).unwrap_err()).contains("newer version"));
        // An older one has fewer settings. Cuts in it do not count.
        let old = br#"{"swoomo_look": 1, "name": " a\u0007b ", "look": {"schema_version": 10, "cursor_size": 99, "clips": [{"start": 0, "end": 9}]}}"#;
        let l = Look::from_bytes(old).unwrap();
        assert_eq!((&*l.name, l.edit.cursor_size, l.edit.clips.len()), ("ab", 5.0, 0));
    }

    #[test]
    fn l13_pictures_survive_as_text() {
        for (bytes, text) in [(&b""[..], ""), (b"f", "Zg=="), (b"fo", "Zm8="), (b"foo", "Zm9v"), (b"foob", "Zm9vYg=="), (b"\xff\xfe\xfd", "//79")] {
            assert_eq!((encode(bytes), decode(text).unwrap()), (text.into(), bytes.to_vec()));
        }
        assert_eq!(decode("Zm9v!A=="), None);
    }
}

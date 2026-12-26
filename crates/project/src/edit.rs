//! `project.json`: how the finished video looks. The recording itself never
//! changes, so every setting can be changed again later.

use crate::{CameraLook, ClickSound, Clip, Item, KeyLook, Music, Note, Pressed, Project, Rows, Sound, Take, Title, Wall, ZoomPart, write_atomic};
use crate::sound::volume;
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use swoomo_cursors::Style as CursorStyle;
use swoomo_motion::{Smoothing, Style};

/// Raise this for every format change, and add a migration with a test.
/// 2: `clips` instead of `trim`, and more settings for the pointer.
/// 3: `camera`. Version 2 is the same without it.
/// 4: `camera.parts` with a look of their own, instead of `views`.
/// 5: `zooms`. Version 4 is the same without it.
/// 6: `ZoomPart::auto`.
/// 7: `rows`. Version 6 is the same without it.
/// 8: `items` and `rows.items`. Version 7 is the same without them.
/// 9: `notes` and `rows.notes`. Version 8 is the same without them.
/// 10: title cards in `clips`. Version 9 is the same without them.
/// 11: `shape`, `fill`, `frame.wall` and `frame.blur`. Version 10 is the same
/// without them.
/// 12: `sound`, and `volume` in `clips`. Version 11 sounds as it was recorded.
/// 13: `shape_for`. A video of another shape shows all of the recording, unless
/// `fill` says something else. Before, it was the other way round.
/// 14: magnifying glasses in `items`. Version 13 is the same without them.
/// 15: `keys`, `pressed` and `rows.keys`. Version 14 is the same without them.
/// 16: `music`, `rows.music`, `click.sound` and `click.volume`. Version 15 is the
/// same without them.
/// 17: `takes` and `sound.recorded`. Version 16 is the same without them. Until then
/// `sound` also said how to clean a voice. Now it always sounds as it was recorded.
pub const EDIT_SCHEMA: u32 = 17;

const EDIT: &str = "project.json";

pub type Color = [u8; 3];

/// Lengths count as pixels in a video of 1080 lines, and grow with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Edit {
    pub schema_version: u32,
    /// Z1. Show the automatic zooms. Off, they are only hidden.
    pub auto_zoom: bool,
    /// Z3. All zooms, once one was changed by hand. None: the automatic ones.
    pub zooms: Option<Vec<ZoomPart>>,
    /// Z6.
    pub style: Style,
    /// C2.
    pub cursor: Smoothing,
    /// C3. The recorded pictures or an illustration of the same shape.
    pub cursor_style: CursorStyle,
    /// C3. 1.0 is as large as the real pointer.
    pub cursor_size: f32,
    /// L2. None shows the recording alone, edge to edge.
    pub frame: Option<Frame>,
    /// C6. Take out trembling, and hold a resting pointer still.
    pub steady: bool,
    /// C4. Seconds without movement after which the pointer fades out.
    pub hide_idle: Option<f32>,
    /// Z7. How much a fast pointer blurs, from 0.0 to 1.0.
    pub cursor_blur: f32,
    /// C8.
    pub click: ClickEffect,
    /// Illustrated pointers get smaller for a moment with each click.
    pub click_dip: bool,
    /// E8. The part of the picture to show.
    pub crop: Option<Crop>,
    /// L3. The video's width by its height. None is that of the recording.
    pub shape: Option<(u32, u32)>,
    /// L3. Which one in the editor's list it was, such as "youtube-banner",
    /// because several have the same shape. None is the shape alone.
    pub shape_for: Option<String>,
    /// L3. In another shape, the recording fills the video, and what shows
    /// follows the mouse. Otherwise all of it shows, on more background.
    pub fill: bool,
    /// E1, E2, E20. The parts to keep, and the title cards between them. Empty
    /// means everything. See `Cuts`.
    pub clips: Vec<Clip>,
    /// Notes on the timeline, in order. They never show in the video.
    pub markers: Vec<Marker>,
    /// L5, L6. Counts only if a camera was recorded.
    pub camera: CameraLook,
    /// E9, E10. Highlights and masks. A later one lies above the ones before.
    pub items: Vec<Item>,
    /// E18, E19. Texts and shapes. A later one lies above the ones before.
    pub notes: Vec<Note>,
    /// C10. How pressed shortcuts look, and which of them do not show.
    pub keys: KeyLook,
    pub pressed: Pressed,
    /// U1. What is hidden or locked on the timeline.
    pub rows: Rows,
    /// A1.
    pub sound: Sound,
    /// A3.
    pub music: Option<Music>,
    /// A8. Voices that were recorded afterwards.
    pub takes: Vec<Take>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClickEffect {
    pub kind: Effect,
    pub color: Color,
    /// 1.0 is the usual size.
    pub size: f32,
    /// C9. It does not need `kind`.
    pub sound: ClickSound,
    pub volume: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    None,
    /// A soft dot that fades.
    Circle,
    /// A ring that grows.
    Ripple,
    /// Two rings, one after the other.
    Rings,
}

/// Parts of the recording's width and height, from 0.0 to 1.0. That way it
/// also fits sections of another size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    /// In recording time, so that it stays on its moment.
    pub t: i64,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frame {
    /// From the top left corner to the bottom right one.
    pub background: (Color, Color),
    /// L1. A picture instead. The colours show where it is missing.
    pub wall: Option<Wall>,
    /// How much that picture blurs, from 0.0 to 1.0.
    pub blur: f32,
    pub padding: f32,
    pub corners: f32,
    pub inset: f32,
    pub inset_color: Color,
    /// 0.0 to 1.0.
    pub shadow: f32,
}

impl Default for Edit {
    fn default() -> Self {
        Self {
            schema_version: EDIT_SCHEMA,
            auto_zoom: true,
            zooms: None,
            style: Style::Focused,
            cursor: Smoothing::Smooth,
            cursor_style: CursorStyle::Pop,
            cursor_size: 2.0,
            frame: Some(Frame::default()),
            steady: true,
            hide_idle: None,
            cursor_blur: 0.4,
            click: ClickEffect::default(),
            click_dip: true,
            crop: None,
            shape: None,
            shape_for: None,
            fill: false,
            clips: vec![],
            markers: vec![],
            camera: CameraLook::default(),
            items: vec![],
            notes: vec![],
            keys: KeyLook::default(),
            pressed: Pressed::default(),
            rows: Rows::default(),
            sound: Sound::default(),
            music: None,
            takes: vec![],
        }
    }
}

impl Default for ClickEffect {
    fn default() -> Self {
        Self { kind: Effect::Ripple, color: [255, 122, 69], size: 1.0, sound: ClickSound::None, volume: 0.5 }
    }
}

impl Crop {
    /// Smaller parts could not be recognised, or not be saved as a video.
    pub const LEAST: f32 = 0.05;

    /// None when everything shows.
    fn repaired(self) -> Option<Self> {
        let all = [self.x, self.y, self.width, self.height];
        if !all.iter().all(|v| v.is_finite()) {
            return None;
        }
        let (width, height) = (self.width.clamp(Self::LEAST, 1.0), self.height.clamp(Self::LEAST, 1.0));
        let c = Self { x: self.x.clamp(0.0, 1.0 - width), y: self.y.clamp(0.0, 1.0 - height), width, height };
        (c.width < 1.0 || c.height < 1.0).then_some(c)
    }
}

impl Default for Frame {
    fn default() -> Self {
        Self { background: ([72, 61, 199], [226, 109, 146]), wall: None, blur: 0.0, padding: 60.0, corners: 14.0, inset: 0.0, inset_color: [24, 24, 30], shadow: 0.5 }
    }
}

impl Edit {
    /// From a file that any version of Swoomo has written.
    pub fn from_value(all: serde_json::Value) -> anyhow::Result<Self> {
        read(all)
    }

    /// L3. The narrowest and the widest video.
    pub const SHAPES: RangeInclusive<f32> = 0.25..=4.0;

    /// The recording as it is.
    pub fn plain() -> Self {
        Self {
            auto_zoom: false,
            cursor: Smoothing::None,
            cursor_style: CursorStyle::Recorded,
            cursor_size: 1.0,
            frame: None,
            steady: false,
            cursor_blur: 0.0,
            click: ClickEffect { kind: Effect::None, ..ClickEffect::default() },
            click_dip: false,
            camera: CameraLook::hidden(),
            sound: Sound::default(),
            ..Self::default()
        }
    }

    /// Z1. Whether a zoom is in the video.
    pub fn shows(&self, z: &ZoomPart) -> bool {
        (self.auto_zoom || !z.auto) && !self.rows.zoom.hidden
    }

    /// Brings numbers into a range that can be drawn. The file may come from
    /// someone else, or be changed by hand.
    fn repair(&mut self) {
        let within = |v: &mut f32, most: f32| *v = if v.is_finite() { v.clamp(0.0, most) } else { 0.0 };
        if let Some(f) = &mut self.frame {
            within(&mut f.padding, 400.0);
            within(&mut f.corners, 200.0);
            within(&mut f.inset, 100.0);
            within(&mut f.shadow, 1.0);
            within(&mut f.blur, 1.0);
            f.wall = f.wall.take().and_then(Wall::repaired);
        }
        self.cursor_size = if self.cursor_size.is_finite() { self.cursor_size.clamp(0.5, 5.0) } else { 2.0 };
        within(&mut self.cursor_blur, 1.0);
        self.click.size = if self.click.size.is_finite() { self.click.size.clamp(0.3, 4.0) } else { 1.0 };
        self.click.volume = volume(self.click.volume);
        self.hide_idle = self.hide_idle.filter(|s| s.is_finite()).map(|s| s.clamp(0.5, 60.0));
        self.crop = self.crop.and_then(Crop::repaired);
        self.shape = self.shape.filter(|(w, h)| *w > 0 && *h > 0 && Self::SHAPES.contains(&(*w as f32 / *h as f32)));
        self.shape_for = self.shape_for.take().filter(|_| self.shape.is_some());
        self.markers.sort_by_key(|m| m.t);
        self.camera.repair();
        self.rows.video.hidden = false;
        self.sound.repair();
        self.music = self.music.take().and_then(Music::repaired);
        self.takes.retain_mut(Take::repair);
        if let Some(z) = &mut self.zooms {
            z.retain_mut(ZoomPart::repair);
            z.sort_by_key(|z| z.start);
        }
        self.items.retain_mut(Item::repair);
        self.notes.retain_mut(Note::repair);
        self.keys.repair();
        self.pressed.repair();
        self.clips.iter_mut().filter_map(|c| c.title.as_mut()).for_each(Title::repair);
        // `Cuts::new` looks after the rest of them, because it knows the length.
    }
}

/// The settings as any version has written them.
pub(crate) fn read(mut all: serde_json::Value) -> anyhow::Result<Edit> {
    let version = all.get("schema_version").and_then(|v| v.as_u64()).context("it has no version")?;
    if version > u64::from(EDIT_SCHEMA) {
        bail!("it was saved by a newer version of Swoomo");
    }
    if version < 2 {
        let trim = all.get("trim").and_then(|t| serde_json::from_value::<(i64, i64)>(t.clone()).ok());
        if let Some((start, end)) = trim.filter(|(a, b)| *a >= 0 && a < b) {
            all["clips"] = serde_json::to_value([Clip::new(start, end, 1.0)])?;
        }
    }
    if version < 4
        && let Some(c) = all.get("camera").and_then(CameraLook::from_views)
    {
        all["camera"] = c;
    }
    // As far as one can tell which were never changed by hand.
    if version == 5 {
        for z in all.get_mut("zooms").and_then(|z| z.as_array_mut()).into_iter().flatten().filter_map(|z| z.as_object_mut()) {
            let on = |k: &str| z.get(k).and_then(|v| v.as_bool());
            let auto = on("exact") == Some(false) && on("stay") != Some(true) && on("at_once") != Some(true);
            z.insert("auto".into(), auto.into());
        }
    }
    // Where nobody chose a shape, nobody chose what it does either.
    if version < 13 {
        let shaped = all.get("shape").is_some_and(|s| !s.is_null());
        all["fill"] = (shaped && all.get("fill").and_then(|f| f.as_bool()).unwrap_or(true)).into();
    }
    all["schema_version"] = EDIT_SCHEMA.into();
    let mut edit: Edit = serde_json::from_value(all)?;
    edit.repair();
    Ok(edit)
}

impl Project {
    /// The usual look when nothing was saved yet.
    pub fn load_edit(&self) -> anyhow::Result<Edit> {
        let path = self.dir().join(EDIT);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Edit::default()),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let parse = || read(serde_json::from_slice(&bytes)?);
        parse().with_context(|| format!("cannot open {}", path.display()))
    }

    pub fn save_edit(&self, edit: &Edit) -> anyhow::Result<()> {
        write_atomic(&self.dir().join(EDIT), &serde_json::to_vec_pretty(edit)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoxShape, Form, Kind, Motion, NoteKind, Row, Title, View};

    #[test]
    fn settings_come_back_and_bad_ones_are_repaired() {
        let t = tempfile::tempdir().unwrap();
        let p = Project::create(t.path(), "Demo").unwrap();
        assert_eq!(p.load_edit().unwrap(), Edit::default());
        let edit = Edit { style: Style::Smooth, clips: vec![Clip::new(5, 90, 2.0), Title { length: 700_000_000, cut: true, ..Title::default() }.into()], crop: Some(Crop { x: 0.5, y: 0.25, width: 0.5, height: 0.5 }), hide_idle: Some(3.0), markers: vec![Marker { t: 7, name: "here".into() }], zooms: Some(vec![ZoomPart { start: 5, end: 80, stay: true, ..ZoomPart::default() }]), items: vec![Item { kind: Kind::Cover, x: 0.1, follow: true, ..Item::default() }], notes: vec![Note { words: "Привет\n你好".into(), ..Note::default() }, Note { strokes: vec![vec![(0.1, 0.2), (0.3, 0.4)]], ..Note::new(NoteKind::Drawing, 1.5) }], rows: Rows { microphone: Row { hidden: true, locked: true }, ..Rows::default() }, ..Edit::plain() };
        p.save_edit(&edit).unwrap();
        assert_eq!(p.load_edit().unwrap(), edit);

        let write = |s: &str| std::fs::write(p.dir().join(EDIT), s).unwrap();
        write(r#"{"schema_version": 1, "cursor_size": -3, "trim": [9, 3], "frame": {"padding": 1e9, "shadow": -4}}"#);
        let e = p.load_edit().unwrap();
        assert_eq!((e.clips.len(), e.auto_zoom, e.cursor_size, e.schema_version), (0, true, 0.5, EDIT_SCHEMA));
        let f = e.frame.unwrap();
        assert_eq!((f.padding, f.shadow, f.corners), (400.0, 0.0, 14.0));
        // As Phase 2 saved it.
        write(r#"{"schema_version": 1, "cursor_style": "mac", "cursor_size": 3, "trim": [2000000000, 9000000000]}"#);
        let e = p.load_edit().unwrap();
        assert_eq!((e.clips, e.cursor_style, e.cursor_size), (vec![Clip::new(2_000_000_000, 9_000_000_000, 1.0)], CursorStyle::Classic, 3.0));
        write(r#"{"schema_version": 2, "crop": {"x": 0.9, "y": -2, "width": 0.5, "height": 7}, "cursor_blur": 9, "hide_idle": 0, "markers": [{"t": 9}, {"t": 3}]}"#);
        let e = p.load_edit().unwrap();
        assert_eq!((e.schema_version, &e.camera), (EDIT_SCHEMA, &CameraLook::default()), "Phase 3, part 1 had no camera");
        assert_eq!(e.crop, Some(Crop { x: 0.5, y: 0.0, width: 0.5, height: 1.0 }));
        assert_eq!((e.cursor_blur, e.hide_idle, e.markers[0].t), (1.0, Some(0.5), 3));
        write(r#"{"schema_version": 2, "crop": {"x": 0, "y": 0, "width": 1, "height": 1}}"#);
        assert_eq!(p.load_edit().unwrap().crop, None);
        // One look for the whole video, as Phase 3, part 2 saved it.
        write(r#"{"schema_version": 3, "camera": {"views": [{"start": 0, "view": "small"}, {"start": 5000000000, "view": "split"}], "x": 0.0, "size": 0.4, "shape": "circle", "mirror": true, "delay": 30}}"#);
        let c = p.load_edit().unwrap().camera;
        assert_eq!((c.parts.len(), c.mirror, c.delay, c.parts[1].start, c.parts[1].view), (2, true, 30, 5_000_000_000, View::Split));
        assert!(c.parts.iter().all(|p| p.size == 0.4 && p.x == 0.0 && p.y == 1.0 && p.shape == BoxShape::Circle && p.first && p.soft), "{c:?}");
        // Before Phase 3, part 3, all zooms were automatic.
        write(r#"{"schema_version": 4, "auto_zoom": true}"#);
        assert_eq!(p.load_edit().unwrap().zooms, None);
        write(r#"{"schema_version": 5, "zooms": [{"start": 900, "end": 990, "level": 99, "x": -3}, {"start": 7, "end": 7}, {"start": -4, "end": 7}, {"start": 5, "end": 70}]}"#);
        let z = p.load_edit().unwrap().zooms.unwrap();
        assert_eq!(z.iter().map(|z| (z.start, z.level, z.x)).collect::<Vec<_>>(), [(5, 2.0, 0.5), (900, 5.0, 0.0)]);
        // Step 1 of part 3 did not write down which ones were automatic.
        write(r#"{"schema_version": 5, "zooms": [{"start": 1, "end": 9, "exact": false}, {"start": 2, "end": 9, "exact": true}, {"start": 3, "end": 9, "exact": false, "stay": true}, {"start": 4, "end": 9, "exact": false, "at_once": true}, {"start": 5, "end": 9}]}"#);
        assert_eq!(p.load_edit().unwrap().zooms.unwrap().iter().map(|z| z.auto).collect::<Vec<_>>(), [true, false, false, false, false]);
        write(r#"{"schema_version": 6, "zooms": [{"start": 1, "end": 9, "exact": false}, {"start": 2, "end": 9, "exact": true, "auto": true}]}"#);
        let e = p.load_edit().unwrap();
        assert_eq!((e.zooms.unwrap().iter().map(|z| z.auto).collect::<Vec<_>>(), e.rows), (vec![false, true], Rows::default()));
        write(r#"{"schema_version": 7, "rows": {"zoom": {"hidden": true}, "video": {"hidden": true, "locked": true}, "of_the_future": {}}}"#);
        let r = p.load_edit().unwrap().rows;
        assert_eq!((r.zoom.hidden, r.zoom.locked, r.video.hidden, r.video.locked, r.system.hidden), (true, false, false, true, false));
        assert_eq!(p.load_edit().unwrap().items, []);
        // E9. A mask with a broken place hides everything, and one without a
        // time is nothing.
        write(r#"{"schema_version": 8, "items": [{"end": 9, "kind": "blur", "x": 1e99, "blocks": 1}, {"start": 7, "end": 7}, {"end": 5, "x": 0.9, "width": 0.5, "height": 0, "dim": 4, "form": "circle"}]}"#);
        let i = p.load_edit().unwrap().items;
        assert_eq!(i.iter().map(|i| (i.kind, i.x, i.width, i.height)).collect::<Vec<_>>(), [(Kind::Blur, 0.0, 1.0, 1.0), (Kind::Highlight, 0.5, 0.5, Item::SMALLEST)]);
        assert_eq!((i[0].blocks, i[1].dim, i[1].form), (*Item::BLOCKS.start(), 1.0, Form::Circle));
        // C10. How they look goes to another video, and which ones show does not.
        write(r#"{"schema_version": 14}"#);
        let old = p.load_edit().unwrap();
        assert_eq!((old.keys, old.pressed), (KeyLook::default(), Pressed::default()));
        write(r#"{"schema_version": 15, "keys": {"style": "label", "dark": true, "size": 99, "place": "top_left"}, "pressed": {"hidden": [["Ctrl", "C"]], "parts": [{"t": 9, "hidden": true}, {"t": 3, "end": 8}]}}"#);
        let e = p.load_edit().unwrap();
        assert_eq!(e.keys, KeyLook { style: crate::KeyStyle::Label, dark: true, size: 2.0, place: crate::KeyPlace::TopLeft, ..KeyLook::default() });
        assert_eq!((e.pressed.parts[0].t, e.look().keys, e.look().pressed), (3, e.keys, Pressed::default()));
        // A3, C9. The sounds of clicks go to another video, and music does not.
        write(r#"{"schema_version": 15, "click": {"kind": "circle", "size": 2}}"#);
        let old = p.load_edit().unwrap();
        assert_eq!((old.music, old.click), (None, ClickEffect { kind: Effect::Circle, size: 2.0, ..ClickEffect::default() }));
        write(r#"{"schema_version": 16, "click": {"sound": "drop", "volume": 1e99}, "music": {"file": "1.wav", "name": "A\nb.mp3", "volume": -4, "fades": false, "end": 7}}"#);
        let e = p.load_edit().unwrap();
        assert_eq!((e.click.sound, e.click.volume, e.look().click, e.look().music), (ClickSound::Drop, 1.0, e.click, None));
        assert_eq!(e.music, Some(Music { file: "1.wav".into(), name: "Ab.mp3".into(), volume: 0.0, fades: false, end: Some(7), ..Music::default() }));
        for bad in ["../1.wav", "", ".a", "/etc/passwd"] {
            write(&format!(r#"{{"schema_version": 16, "music": {{"file": "{bad}"}}}}"#));
            assert_eq!(p.load_edit().unwrap().music, None, "{bad}");
        }
        // A8. A voice that was spoken afterwards belongs to this video alone.
        assert_eq!((e.takes, e.sound.recorded), (vec![], true));
        write(r#"{"schema_version": 17, "sound": {"recorded": false}, "takes": [{"file": "../1.wav", "from": 0, "to": 900000000, "pieces": [{"start": 0, "end": 900000000, "from": 0, "to": 900000000}]},
            {"file": "1.wav", "volume": 9, "from": 0, "to": 900000000, "pieces": [{"start": 0, "end": 900000000, "from": 0, "to": 900000000}]}]}"#);
        let e = p.load_edit().unwrap();
        assert_eq!((e.takes.len(), &*e.takes[0].file, e.takes[0].volume, e.sound.recorded, e.look().takes), (1, "1.wav", 2.0, false, vec![]));
        p.save_edit(&e).unwrap();
        assert_eq!(p.load_edit().unwrap(), e);
        // Z5. A glass may stand at the very edge, because its place is its middle.
        write(r#"{"schema_version": 14, "items": [{"end": 9, "kind": "magnify", "x": 1.0, "y": -3, "level": 99, "size": 0, "line": 1e99, "shadow": -1, "follow": true}]}"#);
        let i = p.load_edit().unwrap().items[0];
        assert!(!i.kind.hides() && i.follow);
        assert_eq!((i.x, i.y, i.level, i.size, i.line, i.shadow), (1.0, 0.0, 5.0, 0.1, 6.0, 0.0));
        // E18, E19. Nothing outside of the project may be read, and broken
        // numbers do no harm.
        write(r#"{"schema_version": 9, "notes": [{"end": 9, "words": "a", "size": 1e9, "x": 1e99, "goes": "typed"}, {"end": 9, "kind": "picture", "file": "../../secret.png"},
            {"end": 9, "kind": "drawing", "strokes": [[], [[7, -1]]]}, {"end": 9, "kind": "drawing"}, {"end": 9, "kind": "arrow", "width": -0.5, "height": 0.25, "comes": "typed", "bend": 9}, {"start": 9, "end": 9}]}"#);
        let n = p.load_edit().unwrap().notes;
        assert_eq!(n.iter().map(|n| (n.kind, n.width, n.comes, n.goes)).collect::<Vec<_>>(), [(NoteKind::Text, 0.0, Motion::Pop, Motion::None), (NoteKind::Drawing, Note::SMALLEST, Motion::Pop, Motion::Fade), (NoteKind::Arrow, -0.5, Motion::None, Motion::Fade)]);
        assert_eq!((n[0].x, n[0].size, n[1].strokes.clone(), n[2].bend), (0.5, 240.0, vec![vec![(1.0, 0.0)]], 0.5));
        // E20. A damaged card is still a card, and its text never anything else.
        write(r#"{"schema_version": 10, "clips": [{"start": 0, "end": 9}, {"start": 9, "end": 9, "title": {"length": 1, "text": {"kind": "picture", "file": "a.png"}}},
            {"start": 9, "end": 9, "title": {"length": 9000000000000000000, "background": [[1, 2, 3], [4, 5, 6]], "text": {"start": -4, "words": "Part 2", "size": -1, "x": 9, "moves": true}}}, {"start": 12, "end": 20, "speed": 2}]}"#);
        let c = p.load_edit().unwrap().clips;
        assert_eq!((c.iter().map(Clip::is_card).collect::<Vec<_>>(), &c[3]), (vec![false, true, true, false], &Clip::new(12, 20, 2.0)));
        let t = [1, 2].map(|i| c[i].title.clone().unwrap());
        assert_eq!((t[0].length, &t[0].text, t[0].background), (*Title::LENGTHS.start(), &Title::default().text, Title::default().background));
        assert_eq!((t[1].length, t[1].background, t[1].text.size, t[1].text.x, t[1].text.moves), (*Title::LENGTHS.end(), ([1, 2, 3], [4, 5, 6]), 14.0, 1.5, false));
        assert_eq!((&*t[1].text.words, t[1].text.start), ("Part 2", 0));
        // L1, L3. Before that, a video had the shape of its recording.
        assert_eq!((p.load_edit().unwrap().shape, p.load_edit().unwrap().fill), (None, false));
        for (shape, want) in [("[9, 16]", Some((9, 16))), ("[0, 9]", None), ("[1, 9]", None), ("[4294967295, 1]", None), ("null", None)] {
            write(&format!(r#"{{"schema_version": 11, "shape": {shape}, "fill": false, "frame": {{"wall": {{"own": "../a.png"}}, "blur": 7}}}}"#));
            let e = p.load_edit().unwrap();
            let f = e.frame.unwrap();
            assert_eq!((e.shape, e.fill, f.wall, f.blur, f.padding), (want, false, None, 1.0, 60.0));
        }
        write(r#"{"schema_version": 11, "frame": {"wall": {"drawn": "of the future"}}}"#);
        assert_eq!(p.load_edit().unwrap().frame.unwrap().wall, Some(Wall::Drawn("of the future".into())));
        // An old video never shows more or less than before, but the next one that
        // gets another shape shows everything.
        for (version, shape, fill, want) in [(11, "[9, 16]", "true", true), (12, "[9, 16]", "false", false), (12, "null", "true", false), (13, "null", "true", true)] {
            write(&format!(r#"{{"schema_version": {version}, "shape": {shape}, "fill": {fill}}}"#));
            assert_eq!(p.load_edit().unwrap().fill, want, "{version} {shape} {fill}");
        }
        write(r#"{"schema_version": 11, "shape": [9, 16]}"#);
        assert!(p.load_edit().unwrap().fill);
        // A1. Before that, nothing had a volume.
        write(r#"{"schema_version": 11, "clips": [{"start": 0, "end": 1000000000}]}"#);
        let e = p.load_edit().unwrap();
        assert_eq!((e.sound, e.clips[0].volume), (Sound::default(), 1.0));
        write(r#"{"schema_version": 12, "sound": {"microphone": 99, "system": -1, "voice": "loud"}, "clips": [{"start": 0, "end": 1000000000, "volume": -3}]}"#);
        let e = p.load_edit().unwrap();
        assert_eq!(e.sound, Sound { microphone: 2.0, system: 0.0, recorded: true });
        assert_eq!(crate::Cuts::new(&e.clips, 5_000_000_000).clips()[0].volume, 0.0);
        write(r#"{"schema_version": 99, "frame": 7}"#);
        assert!(format!("{:#}", p.load_edit().unwrap_err()).contains("newer version"));
        write("{");
        assert!(p.load_edit().is_err());
    }
}

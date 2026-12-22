//! `project.json`: how the finished video looks. The recording itself never
//! changes, so every setting can be changed again later.

use crate::{Project, write_atomic};
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use swoomo_cursors::Style as CursorStyle;
use swoomo_motion::{Smoothing, Style};

/// Raise this for every format change, and add a migration with a test.
pub const EDIT_SCHEMA: u32 = 1;

const EDIT: &str = "project.json";

pub type Color = [u8; 3];

/// Lengths count as pixels in a video of 1080 lines, and grow with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Edit {
    pub schema_version: u32,
    /// Z1. Zoom in on clicks.
    pub auto_zoom: bool,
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
    /// Start and end of the part to keep, in nanoseconds of the recording
    /// without its pauses.
    pub trim: Option<(i64, i64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frame {
    /// From the top left corner to the bottom right one.
    pub background: (Color, Color),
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
            style: Style::Focused,
            cursor: Smoothing::Smooth,
            cursor_style: CursorStyle::Pop,
            cursor_size: 2.0,
            frame: Some(Frame::default()),
            trim: None,
        }
    }
}

impl Default for Frame {
    fn default() -> Self {
        Self { background: ([72, 61, 199], [226, 109, 146]), padding: 60.0, corners: 14.0, inset: 0.0, inset_color: [24, 24, 30], shadow: 0.5 }
    }
}

impl Edit {
    /// The recording as it is.
    pub fn plain() -> Self {
        Self { auto_zoom: false, cursor: Smoothing::None, cursor_style: CursorStyle::Recorded, cursor_size: 1.0, frame: None, ..Self::default() }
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
        }
        self.cursor_size = if self.cursor_size.is_finite() { self.cursor_size.clamp(0.5, 5.0) } else { 2.0 };
        if self.trim.is_some_and(|(a, b)| a < 0 || a >= b) {
            self.trim = None;
        }
    }
}

impl Project {
    /// The usual look when nothing was saved yet.
    pub fn load_edit(&self) -> anyhow::Result<Edit> {
        #[derive(Deserialize)]
        struct Version {
            schema_version: u32,
        }
        let path = self.dir().join(EDIT);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Edit::default()),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let parse = || -> anyhow::Result<Edit> {
            let v: Version = serde_json::from_slice(&bytes)?;
            if v.schema_version > EDIT_SCHEMA {
                bail!("it was saved by a newer version of Swoomo");
            }
            Ok(serde_json::from_slice(&bytes)?)
        };
        let mut edit = parse().with_context(|| format!("cannot open {}", path.display()))?;
        edit.repair();
        Ok(edit)
    }

    pub fn save_edit(&self, edit: &Edit) -> anyhow::Result<()> {
        write_atomic(&self.dir().join(EDIT), &serde_json::to_vec_pretty(edit)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_come_back_and_bad_ones_are_repaired() {
        let t = tempfile::tempdir().unwrap();
        let p = Project::create(t.path(), "Demo").unwrap();
        assert_eq!(p.load_edit().unwrap(), Edit::default());
        let edit = Edit { style: Style::Smooth, trim: Some((5, 90)), ..Edit::plain() };
        p.save_edit(&edit).unwrap();
        assert_eq!(p.load_edit().unwrap(), edit);

        let write = |s: &str| std::fs::write(p.dir().join(EDIT), s).unwrap();
        write(r#"{"schema_version": 1, "cursor_size": -3, "trim": [9, 3], "frame": {"padding": 1e9, "shadow": -4}}"#);
        let e = p.load_edit().unwrap();
        assert_eq!((e.trim, e.auto_zoom, e.cursor_size), (None, true, 0.5));
        let f = e.frame.unwrap();
        assert_eq!((f.padding, f.shadow, f.corners), (400.0, 0.0, 14.0));
        write(r#"{"schema_version": 99, "frame": 7}"#);
        assert!(format!("{:#}", p.load_edit().unwrap_err()).contains("newer version"));
        write("{");
        assert!(p.load_edit().is_err());
    }
}

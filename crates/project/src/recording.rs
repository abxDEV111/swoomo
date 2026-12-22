//! `recording.json`: what was recorded and how.

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

/// Raise this for every format change, and add a migration with a test.
pub const SCHEMA: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    pub schema_version: u32,
    pub state: State,
    pub backend: Backend,
    pub source: Source,
    /// When recording began. All other times are on the same clock.
    pub start_ns: i64,
    pub cursor: CursorSource,
    pub clicks: ClickSource,
    /// One entry between pauses, or whenever the picture size changes.
    pub sections: Vec<Section>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Also what a crash leaves behind.
    Recording,
    Finished,
    Recovered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    X11,
    Portal,
    /// Generated picture and sound, for tests.
    Fake,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub kind: SourceKind,
    pub name: String,
    /// Area recordings keep the whole picture and crop it later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Rect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Screen,
    Window,
    Area,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorSource {
    /// Position and image are in `events.jsonl`; the picture has no cursor.
    Separate,
    /// The cursor is part of the picture and cannot be restyled.
    InPicture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickSource {
    X11,
    Helper,
    /// No permission or no support: zooms are estimated later.
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub start_ns: i64,
    /// Missing until the section ends, or after a crash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ns: Option<i64>,
    pub width: u32,
    pub height: u32,
    /// File names inside `media/`.
    pub screen: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microphone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
}

impl Recording {
    pub fn new(backend: Backend, source: Source, start_ns: i64) -> Self {
        Self {
            schema_version: SCHEMA,
            state: State::Recording,
            backend,
            source,
            start_ns,
            cursor: CursorSource::Separate,
            clicks: ClickSource::None,
            sections: vec![],
        }
    }

    /// Recorded time without the pauses. Open sections count as `now`.
    pub fn duration_ns(&self, now: i64) -> i64 {
        self.sections.iter().map(|s| (s.end_ns.unwrap_or(now) - s.start_ns).max(0)).sum()
    }
}

pub(crate) fn parse(bytes: &[u8]) -> anyhow::Result<Recording> {
    #[derive(Deserialize)]
    struct Version {
        schema_version: u32,
    }
    let v: Version = serde_json::from_slice(bytes).context("not a valid recording file")?;
    if v.schema_version > SCHEMA {
        bail!("it was made by a newer version of Swoomo");
    }
    // Older versions get migrated here, one step at a time.
    Ok(serde_json::from_slice(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_leaves_out_pauses() {
        let mut r = Recording::new(Backend::Fake, Source { kind: SourceKind::Screen, name: String::new(), crop: None }, 0);
        let s = |start_ns, end_ns| Section { start_ns, end_ns, width: 1, height: 1, screen: "a".into(), microphone: None, system: None };
        r.sections = vec![s(0, Some(10)), s(50, Some(55)), s(100, None)];
        assert_eq!(r.duration_ns(107), 22);
    }

    #[test]
    fn newer_files_are_refused_with_a_reason() {
        let e = parse(br#"{"schema_version": 999, "other": true}"#).unwrap_err();
        assert!(e.to_string().contains("newer version"), "{e}");
        assert!(parse(b"{").is_err());
    }
}

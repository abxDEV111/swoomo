//! `recording.json`: what was recorded and how.

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

/// Raise this for every format change, and add a migration with a test.
/// 2: `camera` in each section. Version 1 is the same without it.
/// 3: `import`, and the kinds `file`. Version 2 is the same without them.
pub const SCHEMA: u32 = 3;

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
    /// C10. Shortcuts were saved too. Nobody may have pressed one.
    #[serde(default)]
    pub keys: bool,
    /// One entry between pauses, or whenever the picture size changes.
    pub sections: Vec<Section>,
    /// R17. Set if nobody recorded this: it is a video from this computer, in one
    /// section, and `screen` is the file as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<Import>,
}

/// R17. How to read the pictures of a video that another program made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    /// The file in `media/` with the time of every picture.
    pub times: String,
    pub colors: Colors,
    /// Each picture has two moments, line by line, as in old television.
    #[serde(default)]
    pub interlaced: bool,
}

/// What the numbers of the colours mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Colors {
    /// The file says it.
    Said,
    /// It does not, and the video is small: those of old television.
    Bt601,
    /// It does not, and the video is large: those of today's videos.
    Bt709,
    /// Much brighter and stronger ones than a video of ours can have: those of new
    /// phones, and those of films.
    Hlg,
    Pq,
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
    /// R17. None: it was a file already.
    File,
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
    /// R17.
    File,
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
    /// R5. The camera's pictures. They may end early if it was unplugged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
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
            keys: false,
            sections: vec![],
            import: None,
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
        let s = |start_ns, end_ns| Section { start_ns, end_ns, width: 1, height: 1, screen: "a".into(), microphone: None, system: None, camera: None };
        r.sections = vec![s(0, Some(10)), s(50, Some(55)), s(100, None)];
        assert_eq!(r.duration_ns(107), 22);
    }

    #[test]
    fn r5_older_files_have_no_camera() {
        let old = br#"{"schema_version": 1, "state": "finished", "backend": "x11", "source": {"kind": "screen", "name": "eDP"}, "start_ns": 5, "cursor": "separate",
            "clicks": "x11", "sections": [{"start_ns": 5, "end_ns": 9, "width": 4, "height": 2, "screen": "screen-0001.mkv", "microphone": "mic-0001.wav"}]}"#;
        let r = parse(old).unwrap();
        assert_eq!((r.sections[0].camera.as_deref(), r.sections[0].microphone.as_deref()), (None, Some("mic-0001.wav")));
    }

    #[test]
    fn r17_only_a_video_of_another_program_says_how_to_read_it() {
        let mut r = Recording::new(Backend::Fake, Source { kind: SourceKind::Screen, name: String::new(), crop: None }, 0);
        assert!(!serde_json::to_string(&r).unwrap().contains("import"));
        r.import = Some(Import { times: "a.times".into(), colors: Colors::Bt601, interlaced: true });
        (r.backend, r.source.kind) = (Backend::File, SourceKind::File);
        let text = serde_json::to_string(&r).unwrap();
        assert!(text.contains(r#""backend":"file""#) && text.contains(r#""colors":"bt601""#), "{text}");
        assert_eq!(parse(text.as_bytes()).unwrap(), r);
    }

    #[test]
    fn newer_files_are_refused_with_a_reason() {
        let e = parse(br#"{"schema_version": 999, "other": true}"#).unwrap_err();
        assert!(e.to_string().contains("newer version"), "{e}");
        assert!(parse(b"{").is_err());
    }
}

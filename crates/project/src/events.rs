//! `events.jsonl`: one event per line, so a crash can only lose the last one.

use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// `t` is always nanoseconds on the recording clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "e", rename_all = "snake_case")]
pub enum Event {
    /// Pointer position in picture pixels, and the image it shows.
    Cursor { t: i64, x: f32, y: f32, image: u32 },
    /// The pointer left the picture or was hidden.
    CursorHidden { t: i64 },
    /// Sent once per image, before its first use.
    CursorImage { image: u32, width: u32, height: u32, hot_x: i32, hot_y: i32 },
    /// The moment apps received the click, not when a finger touched.
    Click { t: i64, button: u8 },
    /// C10. A shortcut, such as ["Ctrl", "S"]. Never anything that was typed:
    /// see `swoomo-keys`.
    Keys { t: i64, keys: Vec<String> },
    /// Sample number `sample` of the section's file was heard at `t`. Used to
    /// place the sound and fix drift. Negative: before the file starts.
    Clock { t: i64, track: Track, section: u32, sample: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Track {
    Microphone,
    System,
}

pub struct EventWriter {
    out: BufWriter<File>,
}

impl EventWriter {
    pub(crate) fn append(path: &Path) -> anyhow::Result<Self> {
        let mut f = OpenOptions::new().create(true).read(true).append(true).open(path)
            .with_context(|| format!("cannot write {}", path.display()))?;
        // Close a line torn by a crash, so the next event starts cleanly.
        if f.seek(SeekFrom::End(0))? > 0 {
            f.seek(SeekFrom::End(-1))?;
            let mut last = [0];
            f.read_exact(&mut last)?;
            if last != *b"\n" {
                f.write_all(b"\n")?;
            }
        }
        Ok(Self { out: BufWriter::new(f) })
    }

    pub fn write(&mut self, event: &Event) -> anyhow::Result<()> {
        serde_json::to_writer(&mut self.out, event)?;
        self.out.write_all(b"\n")?;
        Ok(())
    }

    /// Hands everything to the system, so it survives a crash of the app.
    pub fn flush(&mut self) -> anyhow::Result<()> {
        Ok(self.out.flush()?)
    }

    /// A second handle, so another thread can flush to disk without blocking.
    pub fn sync_handle(&self) -> anyhow::Result<File> {
        Ok(self.out.get_ref().try_clone()?)
    }

    /// Puts everything written so far safely on disk.
    pub fn sync(&mut self) -> anyhow::Result<()> {
        self.out.flush()?;
        self.out.get_ref().sync_data()?;
        Ok(())
    }
}

pub struct EventReader {
    lines: BufReader<File>,
    line: Vec<u8>,
    /// Lines that could not be read.
    pub skipped: usize,
}

impl EventReader {
    pub(crate) fn open(path: &Path) -> anyhow::Result<Self> {
        let f = File::open(path).with_context(|| format!("cannot read {}", path.display()))?;
        Ok(Self { lines: BufReader::new(f), line: vec![], skipped: 0 })
    }
}

impl Iterator for EventReader {
    type Item = Event;

    fn next(&mut self) -> Option<Event> {
        loop {
            self.line.clear();
            if self.lines.read_until(b'\n', &mut self.line).ok()? == 0 {
                return None;
            }
            match serde_json::from_slice(&self.line) {
                Ok(e) => return Some(e),
                Err(_) => self.skipped += 1,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events() -> Vec<Event> {
        vec![
            Event::CursorImage { image: 1, width: 24, height: 24, hot_x: 3, hot_y: 4 },
            Event::Cursor { t: 5, x: 1.5, y: 2.0, image: 1 },
            Event::Click { t: 6, button: 1 },
            Event::Keys { t: 7, keys: vec!["Ctrl".into(), "S".into()] },
            Event::CursorHidden { t: 7 },
            Event::Clock { t: 8, track: Track::System, section: 0, sample: 48_000 },
        ]
    }

    #[test]
    fn round_trip() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("e");
        let mut w = EventWriter::append(&p).unwrap();
        for e in events() {
            w.write(&e).unwrap();
        }
        w.sync().unwrap();
        assert_eq!(EventReader::open(&p).unwrap().collect::<Vec<_>>(), events());
    }

    /// R11: whatever byte a crash stops at, every complete line survives.
    #[test]
    fn any_cut_keeps_all_complete_lines() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("e");
        let mut w = EventWriter::append(&p).unwrap();
        for e in events() {
            w.write(&e).unwrap();
        }
        w.sync().unwrap();
        let all = std::fs::read(&p).unwrap();
        for cut in 0..=all.len() {
            std::fs::write(&p, &all[..cut]).unwrap();
            let whole = all[..cut].iter().filter(|b| **b == b'\n').count();
            let got: Vec<_> = EventReader::open(&p).unwrap().collect();
            // A cut just before a newline leaves a complete event.
            assert!(got.len() == whole || got.len() == whole + 1, "cut {cut}");
            assert_eq!(got[..], events()[..got.len()]);

            let mut w = EventWriter::append(&p).unwrap();
            w.write(&Event::Click { t: 99, button: 3 }).unwrap();
            w.sync().unwrap();
            assert_eq!(EventReader::open(&p).unwrap().last(), Some(Event::Click { t: 99, button: 3 }));
        }
    }
}

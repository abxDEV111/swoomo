//! x264, for exports. It runs inside our own FFmpeg program: pictures go in
//! through a pipe, and FFmpeg writes the finished file, with sound if there is
//! some. Files are far smaller than from OpenH264 at the same quality.

use crate::Yuv;
use anyhow::{Context, bail, ensure};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Found by measuring, see `docs/decisions.md`.
const PRESET: &str = "superfast";

/// Which colours these are, or players guess wrong. FFmpeg must hear it about
/// the pictures and about the file, or it converts every picture in between.
const COLORS: [&str; 8] = ["-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"];

#[derive(Debug, Clone, Copy)]
pub struct X264Settings<'a> {
    pub ffmpeg: &'a Path,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Lower looks better and makes larger files.
    pub crf: u8,
    /// A WAV file that goes in as AAC.
    pub sound: Option<&'a Path>,
}

pub struct X264 {
    child: Child,
    settings: (u32, u32),
    color: Vec<u8>,
}

impl X264 {
    /// The ending of `out` says which kind of file it is.
    pub fn new(s: &X264Settings, out: &Path) -> anyhow::Result<Self> {
        let mut c = Command::new(s.ffmpeg);
        c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]);
        c.args(["-f", "rawvideo", "-pix_fmt", "yuv420p", "-s", &format!("{}x{}", s.width, s.height), "-r", &s.fps.to_string()]);
        c.args(COLORS).args(["-i", "pipe:0"]);
        if let Some(sound) = s.sound {
            c.arg("-i").arg(sound).args(["-c:a", "aac", "-b:a", "192k"]);
        }
        c.args(["-c:v", "libx264", "-preset", PRESET, "-crf", &s.crf.to_string(), "-g", &(s.fps * 2).to_string(), "-pix_fmt", "yuv420p"]);
        c.args(COLORS);
        if out.extension().is_some_and(|e| e == "mp4") {
            c.args(["-movflags", "+faststart"]);
        }
        let child = c.arg(out).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().context("cannot start FFmpeg")?;
        Ok(Self { child, settings: (s.width, s.height), color: vec![] })
    }

    pub fn encode(&mut self, p: &Yuv) -> anyhow::Result<()> {
        p.check()?;
        ensure!((p.width, p.height) == self.settings, "the picture size changed");
        let (light, color) = p.planes();
        // All of U first, then all of V.
        let row = p.width as usize;
        self.color.clear();
        for from in [0, row / 2] {
            for r in color.chunks_exact(row) {
                self.color.extend_from_slice(&r[from..from + row / 2]);
            }
        }
        let pipe = self.child.stdin.as_mut().context("already finished")?;
        if pipe.write_all(light).and_then(|()| pipe.write_all(&self.color)).is_err() {
            // It ended early, and says why.
            return self.end().and_then(|()| bail!("FFmpeg stopped too early"));
        }
        Ok(())
    }

    /// Waits for the last pictures and for the file.
    pub fn finish(mut self) -> anyhow::Result<()> {
        self.end()
    }

    fn end(&mut self) -> anyhow::Result<()> {
        drop(self.child.stdin.take());
        let mut why = String::new();
        if let Some(mut e) = self.child.stderr.take() {
            let _ = e.read_to_string(&mut why);
        }
        let status = self.child.wait()?;
        ensure!(status.success(), "FFmpeg failed: {}", why.trim());
        Ok(())
    }
}

/// Unfinished: nobody wants that file.
impl Drop for X264 {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ffmpeg() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.deps/sw/bin/ffmpeg")
    }

    #[test]
    fn x1_colours_go_through_x264_unchanged() {
        // Strong colours, each half of the picture another one.
        let (w, h) = (320, 180);
        let mut p = Yuv { data: vec![0; Yuv::len(w, h)], width: w, height: h };
        for (i, v) in p.data.iter_mut().enumerate() {
            let (x, y) = (i % w as usize, i / w as usize);
            *v = match () {
                () if y < h as usize => 60 + (x / 4) as u8 + (y / 8) as u8,
                () if x < w as usize / 2 => 90 + (x / 4) as u8,
                () => 200 - (y % 90) as u8,
            };
        }
        let out = std::env::temp_dir().join(format!("swoomo-x264-{}.mp4", std::process::id()));
        let ffmpeg = ffmpeg();
        let s = X264Settings { ffmpeg: &ffmpeg, width: w, height: h, fps: 60, crf: 10, sound: None };
        let mut e = X264::new(&s, &out).unwrap();
        (0..30).for_each(|_| e.encode(&p).unwrap());
        e.finish().unwrap();
        let o = Command::new(&ffmpeg).args(["-v", "error", "-i"]).arg(&out).args(["-f", "rawvideo", "-pix_fmt", "yuv420p", "-"]).output().unwrap();
        std::fs::remove_file(&out).unwrap();
        assert_eq!(o.stdout.len(), p.data.len() * 30, "every picture is there");
        let light = (w * h) as usize;
        let last = &o.stdout[29 * p.data.len()..];
        let near = |a: u8, b: u8| a.abs_diff(b) <= 4;
        assert!(last[..light].iter().zip(&p.data).all(|(a, b)| near(*a, *b)));
        for i in 0..light / 4 {
            let (x, y) = (i % (w as usize / 2), i / (w as usize / 2));
            let at = light + y * w as usize + x;
            assert!(near(last[light + i], p.data[at]), "U at {x}, {y}");
            assert!(near(last[light + light / 4 + i], p.data[at + w as usize / 2]), "V at {x}, {y}");
        }
    }

    #[test]
    fn a_failure_says_why() {
        let ffmpeg = ffmpeg();
        let s = X264Settings { ffmpeg: &ffmpeg, width: 64, height: 64, fps: 60, crf: 10, sound: None };
        let p = Yuv { data: vec![99; Yuv::len(64, 64)], width: 64, height: 64 };
        let mut e = X264::new(&s, Path::new("/nowhere/at-all.mp4")).unwrap();
        let mut end = Ok(());
        for _ in 0..500 {
            end = e.encode(&p);
            if end.is_err() {
                break;
            }
        }
        let why = format!("{:#}", end.and_then(|()| e.finish()).unwrap_err());
        assert!(why.contains("at-all.mp4"), "{why}");
    }
}

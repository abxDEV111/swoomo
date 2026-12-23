//! R5. Pictures from a camera, with the moment each was taken.
//!
//! Cameras send JPEG pictures, and those are passed on unchanged. That costs
//! almost no processor time and loses nothing. The few cameras that only send
//! plain pictures get theirs turned into JPEG here.

mod fake;
mod stamps;
mod v4l2;

pub use fake::{Fake, read_marker};

use anyhow::anyhow;
use std::path::PathBuf;
use std::time::Duration;

/// One picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shot {
    /// When it was taken, on `CLOCK_MONOTONIC`.
    pub t: i64,
    pub jpeg: Vec<u8>,
}

/// A camera that is plugged in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// For people, and to find it again. Two of the same kind get a number.
    pub name: String,
    path: PathBuf,
}

/// Which camera to use.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Choice {
    /// The first one, usually the one built in.
    #[default]
    First,
    Name(String),
    /// A made-up one, for tests.
    Fake(Fake),
}

fn now_ns() -> i64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}

/// "Integrated_Webcam_HD: Integrate" is what the kernel says.
fn tidy(name: &str) -> String {
    let name = name.trim().replace('_', " ");
    match name.split_once(": ") {
        Some((a, b)) if !a.is_empty() && (b.is_empty() || a.starts_with(b.trim())) => a.to_owned(),
        _ if name.is_empty() => "Camera".into(),
        // In a message, the reason follows after a colon.
        _ => name.replace(": ", " "),
    }
}

/// All cameras. This opens each for a moment, but takes no pictures.
pub fn list() -> Vec<Found> {
    if Fake::from_env().is_some() {
        return vec![Found { name: "Made-up camera".into(), path: PathBuf::new() }];
    }
    let mut nodes: Vec<(u32, String)> = std::fs::read_dir("/sys/class/video4linux")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let number = e.file_name().to_str()?.strip_prefix("video")?.parse().ok()?;
            Some((number, std::fs::read_to_string(e.path().join("name")).unwrap_or_default()))
        })
        .collect();
    nodes.sort();
    let mut out: Vec<Found> = vec![];
    for (number, name) in nodes {
        let path = PathBuf::from(format!("/dev/video{number}"));
        // Without permission it still shows, and says why when it is used.
        let denied = |e: &std::io::Error| e.kind() == std::io::ErrorKind::PermissionDenied;
        if !v4l2::is_camera(&path).unwrap_or_else(|e| denied(&e)) {
            continue;
        }
        let name = tidy(&name);
        let same = out.iter().filter(|f| f.name == name || f.name.starts_with(&format!("{name} ("))).count();
        out.push(Found { name: if same == 0 { name } else { format!("{name} ({})", same + 1) }, path });
    }
    out
}

/// A camera that is running. Dropping it switches it off.
pub struct Camera {
    pub name: String,
    pub width: u32,
    pub height: u32,
    kind: Kind,
}

enum Kind {
    Real(v4l2::Device),
    Fake(fake::Running),
}

impl Camera {
    pub fn open(choice: &Choice) -> anyhow::Result<Self> {
        let fake = match choice {
            Choice::Fake(f) => Some(f.clone()),
            _ => Fake::from_env(),
        };
        if let Some(f) = fake {
            let (width, height) = (f.width, f.height);
            return Ok(Self { name: "Made-up camera".into(), width, height, kind: Kind::Fake(f.start()?) });
        }
        let (mut all, mut why) = (list(), anyhow!("there is no camera"));
        if let Choice::Name(n) = choice {
            all.retain(|f| f.name == *n);
            why = anyhow!("{n} is not plugged in");
        }
        for (i, found) in all.into_iter().enumerate() {
            let e = match v4l2::Device::start(&found.path) {
                Ok(d) => return Ok(Self { name: found.name, width: d.mode.width, height: d.mode.height, kind: Kind::Real(d) }),
                Err(e) => e,
            };
            let theirs = v4l2::is_refused(&e);
            // The first one is what the user expects, so its reason counts.
            if i == 0 || theirs {
                why = v4l2::explain(e);
            }
            // Some devices look like cameras and do not work. But one that is
            // in use must not be replaced by another behind the user's back.
            if theirs {
                break;
            }
        }
        Err(why)
    }

    /// Pictures a second, if the camera says so.
    pub fn fps(&self) -> Option<f32> {
        match &self.kind {
            Kind::Real(d) => d.mode.fps,
            Kind::Fake(f) => Some(f.fps()),
        }
    }

    /// The next picture, or None if there is none for now. An error means that
    /// no more will come.
    pub fn shot(&mut self) -> anyhow::Result<Option<Shot>> {
        const WAIT: Duration = Duration::from_millis(100);
        match &mut self.kind {
            Kind::Real(d) => d.next(WAIT),
            Kind::Fake(f) => f.next(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r5_names_are_for_people() {
        assert_eq!(tidy("Integrated_Webcam_HD: Integrate\n"), "Integrated Webcam HD");
        assert_eq!(tidy("HD Pro Webcam C920"), "HD Pro Webcam C920");
        assert_eq!(tidy("USB: Video Capture"), "USB Video Capture");
        assert_eq!(tidy(""), "Camera");
    }
}

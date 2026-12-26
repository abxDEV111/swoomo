//! The private sockets of a running recorder and of the app's window. One word
//! in, one line of JSON out. Only the same user can reach them.

mod folders;
pub mod versions;

pub use folders::{cache_folder, can_be_used, config_folder, default_folder, lasting_command, missing_folder, program, recordings_folder, recordings_folders};

use anyhow::{Context, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::DirBuilder;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// The process that records.
    Recorder,
    /// The window, tray icon and shortcuts.
    App,
    /// U8. The window with all projects.
    Projects,
}

/// How a recording ended. Kept until the next one starts, because the recorder
/// is gone by the time someone wants to know.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub project: PathBuf,
    pub seconds: f64,
    pub lost: u64,
    /// `stopped`, `source_gone`, `disk_full`, `discarded`, `cancelled` or `failed`.
    pub ended: String,
    pub error: Option<String>,
    pub warnings: Vec<String>,
}

pub fn write_report(r: Option<&Report>) -> anyhow::Result<()> {
    let path = private_folder()?.join("last.json");
    match r {
        None => drop(std::fs::remove_file(path)),
        Some(r) => {
            let new = path.with_extension("new");
            std::fs::write(&new, serde_json::to_vec(r)?)?;
            std::fs::rename(new, path)?;
        }
    }
    Ok(())
}

pub fn read_report() -> Option<Report> {
    serde_json::from_slice(&std::fs::read(private_folder().ok()?.join("last.json")).ok()?).ok()
}

/// Holds sockets and logs. Emptied when the user logs out.
pub fn private_folder() -> anyhow::Result<PathBuf> {
    let uid = rustix::process::getuid().as_raw();
    let dir = match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d).join("swoomo"),
        // Old systems without a session folder.
        None => PathBuf::from(format!("/tmp/swoomo-{uid}")),
    };
    match DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
            return Err(e).with_context(|| format!("cannot create {}", dir.display()));
        }
        _ => {}
    }
    // Someone else could have made it first in /tmp.
    let m = std::fs::symlink_metadata(&dir)?;
    ensure!(
        m.is_dir() && m.uid() == uid && m.permissions().mode() & 0o077 == 0,
        "{} is not private to you",
        dir.display()
    );
    Ok(dir)
}

fn socket(who: Who) -> anyhow::Result<PathBuf> {
    Ok(private_folder()?.join(match who {
        Who::Recorder => "recorder.sock",
        Who::App => "app.sock",
        Who::Projects => "projects.sock",
    }))
}

/// Whether that program is running and listening.
pub fn running(who: Who) -> bool {
    socket(who).is_ok_and(|p| UnixStream::connect(p).is_ok())
}

/// Sends one command and waits for the answer.
pub fn send(who: Who, command: &str) -> anyhow::Result<Value> {
    let Ok(mut s) = UnixStream::connect(socket(who)?) else {
        bail!("{}", if who == Who::Recorder { "Swoomo is not recording" } else { "the Swoomo window is not open" });
    };
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    writeln!(s, "{command}")?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).context("Swoomo did not answer")?;
    let v: Value = serde_json::from_str(&line).context("Swoomo stopped before answering")?;
    if let Some(e) = v["error"].as_str() {
        bail!("{e}");
    }
    Ok(v)
}

pub struct Server {
    listener: UnixListener,
    path: PathBuf,
}

/// A command waiting for its answer.
pub struct Request {
    pub command: String,
    stream: UnixStream,
}

impl Request {
    pub fn answer(mut self, v: &Value) {
        // The other side may have gone away.
        let _ = writeln!(self.stream, "{v}");
    }
}

impl Server {
    /// Fails when another one is running.
    pub fn listen(who: Who) -> anyhow::Result<Self> {
        let path = socket(who)?;
        if UnixStream::connect(&path).is_ok() {
            bail!("{}", if who == Who::Recorder { "Swoomo is already recording" } else { "Swoomo is already open" });
        }
        // Left over from a crash.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).with_context(|| format!("cannot use {}", path.display()))?;
        listener.set_nonblocking(true)?;
        Ok(Self { listener, path })
    }

    pub fn next(&self) -> Option<Request> {
        let (stream, _) = self.listener.accept().ok()?;
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(Duration::from_millis(200))).ok()?;
        let mut command = String::new();
        BufReader::new(&stream).take(64).read_line(&mut command).ok()?;
        Some(Request { command: command.trim().to_owned(), stream })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

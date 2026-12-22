//! Runs `swoomo-input`, a separate small program, because reading input
//! devices needs a permission that the recorder itself should not have.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

pub struct Clicks {
    child: Child,
    lines: Receiver<String>,
}

fn helper() -> PathBuf {
    // Tests and packages can put it elsewhere.
    if let Some(p) = std::env::var_os("SWOOMO_INPUT") {
        return p.into();
    }
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("swoomo-input")));
    beside.filter(|p| p.is_file()).unwrap_or_else(|| "swoomo-input".into())
}

impl Clicks {
    /// `None` when clicks cannot be read here. Recording works without them.
    pub fn start() -> Option<Self> {
        let mut child = Command::new(helper()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let out = child.stdout.take()?;
        let (tx, lines) = channel();
        std::thread::Builder::new()
            .name("clicks".into())
            .spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        let this = Self { child, lines };
        // It says "ready" once at least one mouse or touchpad is open.
        (this.lines.recv_timeout(Duration::from_secs(2)).ok()? == "ready").then_some(this)
    }

    /// New clicks: time and button.
    pub fn take(&mut self) -> Vec<(i64, u8)> {
        self.lines.try_iter().filter_map(|l| parse(&l)).collect()
    }
}

fn parse(line: &str) -> Option<(i64, u8)> {
    let (t, button) = line.strip_prefix("click ")?.split_once(' ')?;
    Some((t.parse().ok()?, button.parse().ok()?))
}

impl Drop for Clicks {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_only_click_lines() {
        assert_eq!(super::parse("click 123456 1"), Some((123456, 1)));
        for bad in ["ready", "click", "click x 1", "click 5", "click 5 999", ""] {
            assert_eq!(super::parse(bad), None);
        }
    }
}

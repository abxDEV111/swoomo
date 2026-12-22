//! What this desktop can do, and talking to it.

use crate::engine::{Do, Done, Handle, Shared, Stage, View, lock, on_x11};
use anyhow::Context;
use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};
use swoomo_control::program;
use futures_util::StreamExt;
use zbus::{Connection, Message, Proxy, block_on};
use zbus::Variant;

/// One call to a program on the session bus. `None` when it is not there.
pub fn call<B>(bus: &Connection, to: &str, path: &str, interface: &str, method: &str, body: &B) -> Option<Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    block_on(bus.call_method(Some(to), path, Some(interface), method, body)).ok()
}

const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const NOTIFICATIONS: &str = "org.freedesktop.Notifications";

/// Opens a folder or file with the user's own program for it.
pub fn open(path: &Path) -> anyhow::Result<()> {
    let mut child = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("cannot open it, because xdg-open is missing")?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// A notification with buttons: another way to stop while the window is away.
pub struct Notifier {
    bus: Connection,
    id: Shared<u32>,
    done: Shared<Option<Done>>,
    shown: Option<&'static str>,
}

impl Notifier {
    pub fn start(me: Handle) -> Option<Self> {
        let bus = block_on(Connection::session()).ok()?;
        let (id, done) = (Shared::<u32>::default(), Shared::<Option<Done>>::default());
        let proxy = block_on(Proxy::new(&bus, NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS)).ok()?;
        let mut clicked = block_on(proxy.receive_signal("ActionInvoked")).ok()?;
        let (mine, last) = (id.clone(), done.clone());
        std::thread::Builder::new()
            .name("notifications".into())
            .spawn(move || {
                while let Some(m) = block_on(clicked.next()) {
                    let Ok((n, action)) = m.body().deserialize::<(u32, String)>() else { continue };
                    if n != *lock(&mine) {
                        continue;
                    }
                    let project = lock(&last).as_ref().map(|d| d.project.clone());
                    match (action.as_str(), project) {
                        ("stop", _) => me.ask(Do::Stop),
                        ("pause", _) => me.ask(Do::TogglePause),
                        ("folder", Some(p)) => p.parent().into_iter().for_each(|p| me.ask(Do::OpenFolder(p.to_owned()))),
                        _ => me.ask(Do::Show),
                    }
                }
            })
            .ok()?;
        Some(Self { bus, id, done, shown: None })
    }

    pub fn update(&mut self, v: &View) {
        let want = match &v.stage {
            // Low urgency: GNOME puts it in the list, without a banner that
            // would show up in the recording.
            Stage::Recording { paused: false } if v.hidden => Some("recording"),
            Stage::Recording { paused: true } if v.hidden => Some("paused"),
            Stage::Recording { .. } => None,
            Stage::Done(_) => Some("saved"),
            _ => None,
        };
        if want == self.shown {
            return;
        }
        // The window shows the result. This is only for a window that was away.
        let was_away = matches!(self.shown, Some("recording" | "paused"));
        self.shown = want;
        match (want, &v.stage) {
            (Some("recording"), _) => self.show("Recording your screen", "", &["stop", "Stop", "pause", "Pause"], 0),
            (Some("paused"), _) => self.show("Recording paused", "", &["stop", "Stop", "pause", "Resume"], 0),
            (Some(_), Stage::Done(d)) if was_away => {
                *lock(&self.done) = Some(d.clone());
                let name = d.project.file_stem().unwrap_or_default().to_string_lossy();
                self.show("Recording saved", &name, &["default", "Open Swoomo", "folder", "Open folder"], 1);
            }
            _ => self.close(),
        }
    }

    fn show(&self, title: &str, body: &str, actions: &[&str], urgency: u8) {
        let hints = HashMap::from([("urgency", Variant::U8(urgency)), ("resident", Variant::Bool(urgency == 0)), ("desktop-entry", Variant::from("swoomo"))]);
        let old = *lock(&self.id);
        // Some desktops read the text as markup.
        let body = body.replace('&', "&amp;").replace('<', "&lt;");
        let args = ("Swoomo", old, "media-record", title, body, actions, hints, if urgency == 0 { 0i32 } else { -1 });
        let reply = call(&self.bus, NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "Notify", &args);
        if let Some(n) = reply.and_then(|r| r.body().deserialize::<u32>().ok()) {
            *lock(&self.id) = n;
        }
    }

    fn close(&self) {
        let id = std::mem::take(&mut *lock(&self.id));
        if id != 0 {
            call(&self.bus, NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "CloseNotification", &(id,));
        }
    }
}

impl Drop for Notifier {
    fn drop(&mut self) {
        self.close();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Good,
    Limited,
    Missing,
}

/// One line of the setup page.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub name: &'static str,
    pub level: Level,
    pub text: String,
    /// A command the user can copy.
    pub command: Option<String>,
}

pub fn gnome_version() -> Option<String> {
    let bus = block_on(Connection::session()).ok()?;
    let shell = "org.gnome.Shell";
    let args = (shell, "ShellVersion");
    let r = call(&bus, shell, "/org/gnome/Shell", "org.freedesktop.DBus.Properties", "Get", &args)?;
    let body = r.body();
    match body.deserialize::<Variant>().ok()? {
        Variant::Str(s) => Some(s.to_string()),
        _ => None,
    }
}

/// Whether the user turned off animations. Can take a moment.
pub fn wants_no_animations() -> bool {
    let ask = || -> Option<bool> {
        let bus = block_on(Connection::session()).ok()?;
        let args = ("org.gnome.desktop.interface", "enable-animations");
        let r = call(&bus, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings", "Read", &args)?;
        let body = r.body();
        // The answer is wrapped twice.
        let mut v = body.deserialize::<Variant>().ok()?;
        while let Variant::Variant(inner) = v {
            v = *inner;
        }
        if let Variant::Bool(on) = v { Some(!on) } else { None }
    };
    ask().unwrap_or(false)
}

fn major(version: &str) -> u32 {
    version.split('.').next().and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn screen_check(x11: bool, wayland: bool, gnome: Option<&str>) -> Check {
    let (level, text) = match (x11, wayland, gnome.map(major)) {
        (true, ..) => (Level::Good, "Ready, at 60 pictures a second.".into()),
        (_, true, Some(v)) if v < 47 => (
            Level::Limited,
            format!("Works, at about 38 pictures a second: GNOME {} allows no more on Wayland. For 60, log out and choose “Ubuntu on Xorg” or “GNOME on Xorg”.", gnome.unwrap_or_default()),
        ),
        (_, true, _) => (Level::Good, "Ready. Your desktop asks what to share the first time.".into()),
        _ => (Level::Missing, "This desktop offers no way to record the screen.".into()),
    };
    Check { name: "Screen", level, text, command: None }
}

/// Installs the same rule as the `.deb`, for people who use the AppImage.
fn allow_clicks() -> String {
    let rules = include_str!("../../../packaging/70-swoomo-clicks.rules").lines().filter(|l| !l.starts_with('#'));
    let quoted: Vec<String> = rules.map(|l| format!("'{l}'")).collect();
    format!(
        "printf '%s\\n' {} | sudo tee /etc/udev/rules.d/70-swoomo-clicks.rules && sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=input",
        quoted.join(" ")
    )
}

/// Runs the click helper briefly, which is the only sure test.
fn clicks_work() -> bool {
    let Ok(mut c) = Command::new(program("swoomo-input")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        return false;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(out) = c.stdout.take() {
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(out), &mut line);
            let _ = tx.send(line);
        });
    }
    let ready = rx.recv_timeout(std::time::Duration::from_secs(2)).is_ok_and(|l| l.trim() == "ready");
    let _ = c.kill();
    let _ = c.wait();
    ready
}

/// Takes a moment, so call it off the drawing thread.
pub fn checks(tray: bool) -> Vec<Check> {
    let x11 = on_x11();
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let mut all = vec![screen_check(x11, wayland, gnome_version().as_deref())];

    let clicks = if x11 {
        Check { name: "Clicks", level: Level::Good, text: "Ready. Zooms can follow your clicks.".into(), command: None }
    } else if clicks_work() {
        Check { name: "Clicks", level: Level::Good, text: "Ready. Swoomo reads mice and touchpads only, never the keyboard.".into(), command: None }
    } else {
        Check {
            name: "Clicks",
            level: Level::Limited,
            text: "Swoomo may not see your clicks, so zooms have to guess. This command allows it for mice and touchpads, never for the keyboard. Your other programs could then see clicks too.".into(),
            command: Some(allow_clicks()),
        }
    };
    all.push(clicks);

    all.push(match swoomo_audio::Audio::connect().and_then(|a| a.microphones()) {
        Ok(m) if m.is_empty() => Check { name: "Sound", level: Level::Limited, text: "Desktop sound is ready. No microphone was found.".into(), command: None },
        Ok(_) => Check { name: "Sound", level: Level::Good, text: "Microphone and desktop sound are ready.".into(), command: None },
        Err(_) => Check { name: "Sound", level: Level::Missing, text: "No sound server was found, so recordings are silent.".into(), command: None },
    });
    all.push(Check {
        name: "Tray icon",
        level: if tray { Level::Good } else { Level::Limited },
        text: if tray { "Ready. It can stop a recording." } else { "This desktop shows no tray icons. Use the shortcut, the notification, or open Swoomo again to stop." }.into(),
        command: None,
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_gnome_on_wayland_is_explained() {
        let c = screen_check(false, true, Some("42.9"));
        assert!(c.level == Level::Limited && c.text.contains("38") && c.text.contains("Xorg"));
        assert_eq!(screen_check(false, true, Some("48.1")).level, Level::Good);
        assert_eq!(screen_check(false, true, None).level, Level::Good);
        assert_eq!(screen_check(true, false, Some("3.28.4")).level, Level::Good);
        assert_eq!(screen_check(false, false, None).level, Level::Missing);
        let c = allow_clicks();
        assert!(c.starts_with("printf '%s\\n' 'ACTION") && c.matches("uaccess").count() == 3 && !c.contains('\n'), "{c}");
    }
}

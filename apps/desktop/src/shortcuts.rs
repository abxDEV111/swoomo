//! Shortcuts that work while another app has the keyboard (R13).
//!
//! X11: this app reserves two key combinations and sees no other key.
//! Wayland: the desktop's shortcut portal, where there is one. GNOME before 48
//! has none, so the app offers to add a shortcut to GNOME's own settings.

use crate::engine::{Do, Handle, on_x11};
use crate::words::{numbers, settings as w, why_not};
use anyhow::{Context, bail, ensure};
use serde::{Deserialize, Serialize};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use swoomo_control::lasting_command;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{ConnectionExt, GrabMode, ModMask};

/// Modifiers and one key, such as `Ctrl+Alt+R`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    pub key: Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// A to Z or 0 to 9.
    Plain(char),
    /// F1 to F12.
    F(u8),
}

impl Keys {
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let mut k = Self { ctrl: false, alt: false, shift: false, meta: false, key: Key::F(0) };
        let mut found = false;
        for part in text.split('+').map(str::trim) {
            match part {
                "Ctrl" => k.ctrl = true,
                "Alt" => k.alt = true,
                "Shift" => k.shift = true,
                "Super" => k.meta = true,
                key => {
                    ensure!(!found, w().one_key);
                    found = true;
                    let mut c = key.chars();
                    k.key = match (c.next(), c.as_str()) {
                        (Some(l), "") if l.is_ascii_alphanumeric() => Key::Plain(l.to_ascii_uppercase()),
                        (Some('F'), n) => Key::F(n.parse().ok().filter(|n| (1..=12).contains(n)).context(w().unknown_key)?),
                        _ => bail!(w().unknown_key),
                    };
                }
            }
        }
        ensure!(found, w().one_key);
        // Otherwise the letter could not be typed any more.
        ensure!(k.ctrl || k.alt || k.meta || matches!(k.key, Key::F(_)), w().needs_more);
        Ok(k)
    }

    fn keysym(self) -> u32 {
        match self.key {
            Key::Plain(c) => c.to_ascii_lowercase() as u32,
            Key::F(n) => 0xffbd + u32::from(n),
        }
    }

    fn mask(self) -> u16 {
        let m = |on: bool, m: ModMask| if on { u16::from(m) } else { 0 };
        m(self.ctrl, ModMask::CONTROL) | m(self.alt, ModMask::M1) | m(self.shift, ModMask::SHIFT) | m(self.meta, ModMask::M4)
    }

    /// As GNOME writes it: `<Control><Alt>r`.
    fn gnome(self) -> String {
        let mut s = String::new();
        for (on, name) in [(self.ctrl, "<Control>"), (self.alt, "<Alt>"), (self.shift, "<Shift>"), (self.meta, "<Super>")] {
            if on {
                s += name;
            }
        }
        match self.key {
            Key::Plain(c) => s.push(c.to_ascii_lowercase()),
            Key::F(n) => s += &format!("F{n}"),
        }
        s
    }

    /// As the portal wants it: `CTRL+ALT+r`.
    fn portal(self) -> String {
        self.gnome().replace("<Control>", "CTRL+").replace("<Alt>", "ALT+").replace("<Shift>", "SHIFT+").replace("<Super>", "LOGO+")
    }
}

impl std::fmt::Display for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+"), (self.meta, "Super+")] {
            if on {
                f.write_str(name)?;
            }
        }
        match self.key {
            Key::Plain(c) => write!(f, "{c}"),
            Key::F(n) => write!(f, "F{n}"),
        }
    }
}

/// How shortcuts work here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// They work now.
    Working,
    /// The app can add one to GNOME's settings, if the user agrees.
    AddToGnome,
    /// It was added earlier.
    InGnome,
    /// Only by hand, in the desktop's settings.
    ByHand,
    Failed(String),
}

impl Way {
    pub fn works(&self) -> bool {
        matches!(self, Self::Working | Self::InGnome)
    }
}

/// The shortcuts as the bar has them now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    pub toggle: String,
    pub pause: String,
    pub way: Way,
}

/// Reserved combinations. Dropping it frees them.
pub struct Shortcuts {
    pub way: Way,
    stop: Arc<AtomicBool>,
    /// X11 frees the keys when this thread ends.
    grab: Option<JoinHandle<()>>,
}

impl Drop for Shortcuts {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.grab.take().map(JoinHandle::join);
    }
}

impl Shortcuts {
    /// Can take two seconds where a portal does not answer.
    pub fn start(me: &Handle, toggle: &str, pause: &str) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let keys = Keys::parse(toggle).and_then(|t| Ok((t, Keys::parse(pause)?)));
        let (way, grab) = match keys {
            Err(e) => (Way::Failed(why_not(&e)), None),
            Ok((t, p)) if on_x11() => match grab(me.clone(), t, p, stop.clone()) {
                Ok(thread) => (Way::Working, Some(thread)),
                Err(e) => (Way::Failed(why_not(&e)), None),
            },
            Ok((t, p)) if portal(me.clone(), t, p, stop.clone()) => (Way::Working, None),
            Ok(_) => (without_portal(), None),
        };
        Self { way, stop, grab }
    }
}

fn without_portal() -> Way {
    if gnome::added() {
        Way::InGnome
    } else if gnome::possible() {
        Way::AddToGnome
    } else {
        Way::ByHand
    }
}

/// How they will work once the bar is open. For the editor alone.
pub fn expected() -> Way {
    let portal = || -> Option<()> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
        runtime.block_on(async {
            let ask = async {
                let bus = zbus::Connection::session().await.ok()?;
                let proxy = ashpd::desktop::global_shortcuts::GlobalShortcuts::with_connection(bus).await.ok()?;
                proxy.create_session(Default::default()).await.ok().map(drop)
            };
            tokio::time::timeout(Duration::from_secs(2), ask).await.ok()?
        })
    };
    if on_x11() || portal().is_some() { Way::Working } else { without_portal() }
}

fn grab(me: Handle, toggle: Keys, pause: Keys, stop: Arc<AtomicBool>) -> anyhow::Result<JoinHandle<()>> {
    let (conn, screen) = swoomo_capture::x11::connect(None)?;
    let setup = conn.setup();
    let root = setup.roots[screen].root;
    let (low, high) = (setup.min_keycode, setup.max_keycode);
    let map = conn.get_keyboard_mapping(low, high - low + 1)?.reply()?;
    let per = usize::from(map.keysyms_per_keycode).max(1);
    let code = |k: Keys| map.keysyms.chunks(per).position(|s| s.contains(&k.keysym())).map(|i| low + i as u8);
    let mut wanted = vec![];
    for (keys, action) in [(toggle, Do::Toggle), (pause, Do::TogglePause)] {
        let code = code(keys).with_context(|| (w().not_on_keyboard)(&numbers().keys(&keys.to_string())))?;
        // Caps Lock and Num Lock count as modifiers, but should not matter.
        for lock in [0, u16::from(ModMask::LOCK), u16::from(ModMask::M2), u16::from(ModMask::LOCK | ModMask::M2)] {
            let mask = ModMask::from(keys.mask() | lock);
            let taken = conn.grab_key(true, root, mask, code, GrabMode::ASYNC, GrabMode::ASYNC)?.check();
            ensure!(taken.is_ok(), (w().taken)(&numbers().keys(&keys.to_string())));
        }
        wanted.push((code, keys.mask(), action));
    }
    let thread = std::thread::Builder::new().name("shortcuts".into()).spawn(move || {
        let used = u16::from(ModMask::CONTROL | ModMask::M1 | ModMask::SHIFT | ModMask::M4);
        let mut last: Option<Instant> = None;
        while !stop.load(Relaxed) {
            match conn.poll_for_event() {
                Ok(Some(Event::KeyPress(e))) => {
                    // A held key repeats, and must not stop what it started.
                    let repeated = last.replace(Instant::now()).is_some_and(|l| l.elapsed() < Duration::from_millis(800));
                    let state = u16::from(e.state) & used;
                    if let (false, Some((.., action))) = (repeated, wanted.iter().find(|w| w.0 == e.detail && w.1 == state)) {
                        me.ask(action.clone());
                    }
                }
                Ok(Some(_)) => {}
                Ok(None) => std::thread::sleep(Duration::from_millis(30)),
                Err(_) => return,
            }
        }
    })?;
    Ok(thread)
}

/// Whether the desktop's portal took the shortcuts. It may ask the user.
/// Untested so far: GNOME 42 has no such portal.
fn portal(me: Handle, toggle: Keys, pause: Keys, stop: Arc<AtomicBool>) -> bool {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures_util::StreamExt;
    let (tx, ready) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("shortcuts".into()).spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        let work = async {
            // The library would keep a connection of its own, which stops
            // working once this runtime ends.
            let proxy = GlobalShortcuts::with_connection(zbus::Connection::session().await?).await?;
            let session = proxy.create_session(Default::default()).await?;
            let _ = tx.send(());
            let new = |id: &str, text: &str, k: Keys| NewShortcut::new(id, text).preferred_trigger(Some(k.portal().as_str()));
            let wanted = [new("toggle", w().portal_toggle, toggle), new("pause", w().portal_pause, pause)];
            proxy.bind_shortcuts(&session, &wanted, None, Default::default()).await?.response()?;
            let mut pressed = proxy.receive_activated().await?;
            while !stop.load(Relaxed) {
                let Ok(Some(a)) = tokio::time::timeout(Duration::from_millis(500), pressed.next()).await.map_err(drop) else { continue };
                me.ask(if a.shortcut_id() == "pause" { Do::TogglePause } else { Do::Toggle });
            }
            Ok::<(), ashpd::Error>(())
        };
        let _ = runtime.block_on(work);
    });
    // The sender is dropped at once when there is no such portal.
    spawned.is_ok() && ready.recv_timeout(Duration::from_secs(2)).is_ok()
}

/// GNOME's own list of custom shortcuts, changed only when the user asks.
pub mod gnome {
    use super::*;

    const SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
    const LIST: &str = "custom-keybindings";
    const BASE: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings";

    fn gsettings(args: &[&str]) -> anyhow::Result<String> {
        let mut command = Command::new("gsettings");
        // Never the real ones of whoever runs the tests.
        #[cfg(test)]
        command.env("GSETTINGS_BACKEND", "keyfile").env("XDG_CONFIG_HOME", super::tests::made_up_settings());
        let o = command.args(args).output().context(w().no_gsettings)?;
        ensure!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr).trim());
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_owned())
    }

    fn paths() -> [String; 2] {
        ["swoomo-toggle", "swoomo-pause"].map(|n| format!("{BASE}/{n}/"))
    }

    /// `['/a/', '/b/']` or `@as []`.
    pub(super) fn parse(list: &str) -> Vec<String> {
        list.split('\'').skip(1).step_by(2).map(str::to_owned).collect()
    }

    /// A text for `gsettings`. Without the quotes around it, a text that begins
    /// with a quote is refused.
    pub(super) fn text(s: &str) -> String {
        format!("'{}'", s.replace('\\', r"\\").replace('\'', r"\'"))
    }

    pub(super) fn write(list: &[String]) -> String {
        format!("[{}]", list.iter().map(|p| format!("'{p}'")).collect::<Vec<_>>().join(", "))
    }

    pub fn possible() -> bool {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        desktop.split(':').any(|d| d == "GNOME") && gsettings(&["get", SCHEMA, LIST]).is_ok()
    }

    pub fn added() -> bool {
        possible() && gsettings(&["get", SCHEMA, LIST]).is_ok_and(|l| parse(&l).contains(&paths()[0]))
    }

    /// Adds both, or updates them. The user's other shortcuts stay.
    pub fn add(toggle: &str, pause: &str) -> anyhow::Result<()> {
        let swoomo = lasting_command();
        let swoomo = swoomo.to_string_lossy();
        ensure!(!swoomo.contains(['\'', '"', '\\']), w().quote_in_path);
        let commands = [(w().gnome_toggle, "record toggle", toggle), (w().gnome_pause, "toggle", pause)];
        for (path, (name, command, keys)) in paths().iter().zip(commands) {
            let at = format!("{SCHEMA}.custom-keybinding:{path}");
            gsettings(&["set", &at, "name", &text(name)])?;
            gsettings(&["set", &at, "command", &text(&format!("\"{swoomo}\" {command}"))])?;
            gsettings(&["set", &at, "binding", &text(&Keys::parse(keys)?.gnome())])?;
        }
        let mut list = parse(&gsettings(&["get", SCHEMA, LIST])?);
        for p in paths() {
            if !list.contains(&p) {
                list.push(p);
            }
        }
        gsettings(&["set", SCHEMA, LIST, &write(&list)]).map(drop)
    }

    /// What GNOME has now: its list, or something about one of our two.
    #[cfg(test)]
    pub(super) fn shown(key: &str, which: Option<usize>) -> Vec<String> {
        let at = which.map_or(SCHEMA.into(), |i| format!("{SCHEMA}.custom-keybinding:{}", paths()[i]));
        parse(&gsettings(&["get", &at, key]).unwrap())
    }

    pub fn remove() -> anyhow::Result<()> {
        let mut list = parse(&gsettings(&["get", SCHEMA, LIST])?);
        list.retain(|p| !paths().contains(p));
        gsettings(&["set", SCHEMA, LIST, &write(&list)])?;
        for p in paths() {
            gsettings(&["reset-recursively", &format!("{SCHEMA}.custom-keybinding:{p}")])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r13_shortcuts_are_read_and_written() {
        let k = Keys::parse("Ctrl+Alt+r").unwrap();
        assert_eq!((k.to_string(), k.gnome(), k.portal()), ("Ctrl+Alt+R".into(), "<Control><Alt>r".into(), "CTRL+ALT+r".into()));
        assert_eq!((k.keysym(), k.mask()), (0x72, 4 | 8));
        let f = Keys::parse("Super+Shift+F9").unwrap();
        assert_eq!((f.to_string(), f.keysym(), f.mask()), ("Shift+Super+F9".into(), 0xffc6, 1 | 64));
        assert!(Keys::parse("F10").is_ok());
        // This is how the bar tells the settings window about them.
        for way in [Way::Working, Way::InGnome, Way::Failed("why".into())] {
            let sent = serde_json::json!({ "way": way });
            assert_eq!(serde_json::from_value::<Way>(sent["way"].clone()).unwrap(), way);
        }
        for bad in ["R", "Shift+R", "Ctrl+", "Ctrl+Alt", "Ctrl+A+B", "Ctrl+F13", "", "Ctrl+é"] {
            assert!(Keys::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn other_gnome_shortcuts_are_kept() {
        assert!(gnome::parse("@as []").is_empty());
        let list = gnome::parse("['/a/custom0/', '/a/custom1/']");
        assert_eq!(list, ["/a/custom0/", "/a/custom1/"]);
        assert_eq!(gnome::write(&list), "['/a/custom0/', '/a/custom1/']");
        assert_eq!(gnome::write(&[]), "[]");
    }

    /// The shortcuts of GNOME go into a file there, and not to the desktop.
    pub(super) fn made_up_settings() -> &'static std::path::Path {
        static FOLDER: std::sync::LazyLock<tempfile::TempDir> = std::sync::LazyLock::new(|| tempfile::tempdir().unwrap());
        FOLDER.path()
    }

    #[test]
    fn r13_gnome_takes_the_shortcuts_and_gives_them_back() {
        // Before the first shortcut, there is no list. Without GNOME, no test.
        if gnome::remove().is_err() {
            return eprintln!("not tried: GNOME's settings are not on this computer");
        }
        let list = || gnome::shown("custom-keybindings", None);
        assert!(list().is_empty());
        gnome::add("Ctrl+Alt+R", "Ctrl+Alt+P").unwrap();
        // A second time changes them, and adds none.
        gnome::add("Ctrl+Alt+R", "Super+Shift+F9").unwrap();
        assert_eq!(list().len(), 2);
        let command = gnome::shown("command", Some(0)).concat();
        assert!(command.starts_with('"') && command.ends_with("\" record toggle"), "{command}");
        assert_eq!(gnome::shown("binding", Some(0)), ["<Control><Alt>r"]);
        assert_eq!(gnome::shown("binding", Some(1)), [Keys::parse("Super+Shift+F9").unwrap().gnome()]);
        assert_eq!(gnome::shown("name", Some(0)), [w().gnome_toggle]);
        gnome::remove().unwrap();
        assert!(list().is_empty());
        assert_eq!(gnome::shown("command", Some(0)), [""]);
        assert_eq!(gnome::text(r"it's \ here"), r"'it\'s \\ here'");
    }
}

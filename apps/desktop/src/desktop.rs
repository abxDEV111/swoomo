//! What this desktop can do, and talking to it.

use crate::engine::{Do, Done, Handle, Shared, Stage, View, lock, on_x11};
use crate::words::bar as w;
use anyhow::Context;
use ashpd::desktop::file_chooser::{FileChooserProxy, FileFilter, SelectedFiles};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use swoomo_control::{lasting_command, program};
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

/// This app once more. If an update has replaced it while it runs, the new one.
pub fn this_app() -> Command {
    Command::new(program("swoomo-app"))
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
        .context(w().cannot_open)?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// U3. Lets the user choose a folder in the desktop's own window, and waits for
/// that. `None` if this desktop has no such window, and `Some(None)` if the user
/// chose nothing.
pub fn choose_folder(start: &Path, title: &str, accept: &str) -> Option<Option<PathBuf>> {
    choose(Some(start), title, accept, None)
}

/// E19. The same for a file. `kinds` is a name for the files to show, and the
/// ends of their names.
pub fn choose_file(title: &str, accept: &str, kinds: (&str, &[&str])) -> Option<Option<PathBuf>> {
    choose(None, title, accept, Some(kinds))
}

/// L13. The same for the place and the name of a new file. `name` is one to
/// begin with. The desktop asks before it replaces another file.
pub fn save_file(start: Option<&Path>, title: &str, accept: &str, name: &str, kinds: (&str, &[&str])) -> Option<Option<PathBuf>> {
    on_bus(async |bus, parent| {
        let ask = SelectedFiles::save_file().connection(Some(bus)).identifier(parent).title(title).accept_label(accept).modal(true).current_name(name).filter(filter(kinds));
        Some(ask.current_folder::<&Path>(start).ok()?.send().await.and_then(|r| r.response()))
    })
}

fn filter((name, ends): (&str, &[&str])) -> FileFilter {
    // Capital letters are other names to it.
    ends.iter().fold(FileFilter::new(name), |f, e| f.glob(&format!("*.{e}")).glob(&format!("*.{}", e.to_uppercase())))
}

/// Asks with the desktop's own window. None if there is none.
fn on_bus(ask: impl AsyncFnOnce(zbus::Connection, Option<ashpd::WindowIdentifier>) -> Option<Result<SelectedFiles, ashpd::Error>>) -> Option<Option<PathBuf>> {
    let parent = active_window().map(|w| ashpd::WindowIdentifier::from_xid(w.into()));
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
    runtime.block_on(async {
        // The library would keep a connection of its own, which stops working
        // once this runtime ends.
        let bus = zbus::Connection::session().await.ok()?;
        match ask(bus, parent).await? {
            Ok(chosen) => Some(chosen.uris().first().and_then(|u| path_of(u.as_str()))),
            Err(ashpd::Error::Response(_)) => Some(None),
            Err(_) => None,
        }
    })
}

fn choose(start: Option<&Path>, title: &str, accept: &str, files: Option<(&str, &[&str])>) -> Option<Option<PathBuf>> {
    on_bus(async |bus, parent| {
        // Older ones can only open files.
        let version = FileChooserProxy::with_connection(bus.clone()).await.ok()?.version();
        if files.is_none() && version < 3 {
            return None;
        }
        let ask = SelectedFiles::open_file().connection(Some(bus)).identifier(parent).title(title).accept_label(accept).modal(true).multiple(false).directory(files.is_none());
        let ask = match files {
            Some(kinds) => ask.filter(filter(kinds)),
            None => ask,
        };
        Some(ask.current_folder::<&Path>(start).ok()?.send().await.and_then(|r| r.response()))
    })
}

/// X11: the window with the keyboard. After a click in one of ours, it is that
/// one, and the desktop puts its own window in front of it.
fn active_window() -> Option<u32> {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    let (c, screen) = swoomo_capture::x11::connect(None).ok()?;
    let root = x11rb::connection::Connection::setup(&c).roots.get(screen)?.root;
    let name = c.intern_atom(true, b"_NET_ACTIVE_WINDOW").ok()?.reply().ok()?.atom;
    let found = c.get_property(false, root, name, AtomEnum::WINDOW, 0, 1).ok()?.reply().ok()?;
    found.value32()?.next().filter(|w| *w != 0)
}

/// X11: lets a window that nobody has seen yet open as large as the screen
/// allows. winit only asks for that once a window is visible, and then it would
/// jump. The change comes back as an event. It goes over the window's own
/// connection and waits for that event: in old X11 libraries (Debian 10, CentOS 7),
/// an event that arrives together with an answer can end the program.
pub fn start_large(cc: &eframe::CreationContext) -> Option<()> {
    use std::ffi::CStr;
    use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use x11_dl::xlib::{PropModeReplace, XA_ATOM, Xlib};
    let RawDisplayHandle::Xlib(d) = cc.display_handle().ok()?.as_raw() else { return None };
    let RawWindowHandle::Xlib(w) = cc.window_handle().ok()?.as_raw() else { return None };
    let (x, display) = (Xlib::open().ok()?, d.display?.as_ptr().cast());
    // SAFETY: the window and its connection are open while the app is made.
    unsafe {
        let atom = |name: &CStr| (x.XInternAtom)(display, name.as_ptr(), 0);
        let both = [atom(c"_NET_WM_STATE_MAXIMIZED_VERT"), atom(c"_NET_WM_STATE_MAXIMIZED_HORZ")];
        (x.XChangeProperty)(display, w.window, atom(c"_NET_WM_STATE"), XA_ATOM, 32, PropModeReplace, both.as_ptr().cast(), 2);
        (x.XSync)(display, 0);
    }
    Some(())
}

/// The place that `file:///home/me/My%20videos` means.
fn path_of(uri: &str) -> Option<PathBuf> {
    // A computer's name may stand before the path.
    let text = uri.strip_prefix("file://").map(|r| &r[r.find('/').unwrap_or(0)..])?.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let code = text.get(i + 1..i + 3).filter(|_| text[i] == b'%');
        let code = code.and_then(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok());
        out.push(code.unwrap_or(text[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    Some(OsStr::from_bytes(&out).into())
}

/// A notification with buttons: another way to stop while the window is away.
pub struct Notifier {
    says: Sender<Say>,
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
        let (says, heard) = channel();
        std::thread::Builder::new().name("notify".into()).spawn(move || notify(&bus, &id, &heard)).ok()?;
        Some(Self { says, done, shown: None })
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
            (Some("recording"), _) => self.show(w().recording_screen, "", &["stop", w().stop, "pause", w().pause], 0),
            (Some("paused"), _) => self.show(w().recording_paused, "", &["stop", w().stop, "pause", w().resume], 0),
            (Some(_), Stage::Done(d)) if was_away => {
                *lock(&self.done) = Some(d.clone());
                let name = d.project.file_stem().unwrap_or_default().to_string_lossy();
                self.show(w().recording_saved, &name, &["default", w().open, "folder", w().open_folder], 1);
            }
            _ => self.close(),
        }
    }

    fn show(&self, title: &'static str, body: &str, actions: &[&'static str], urgency: u8) {
        // Some desktops read the text as markup.
        let body = body.replace('&', "&amp;").replace('<', "&lt;");
        let _ = self.says.send(Say::Show { title, body, actions: actions.to_vec(), urgency });
    }

    fn close(&self) {
        let _ = self.says.send(Say::Close);
    }
}

impl Drop for Notifier {
    fn drop(&mut self) {
        let (tx, closed) = channel();
        if self.says.send(Say::Last(tx)).is_ok() {
            let _ = closed.recv_timeout(Duration::from_secs(1));
        }
    }
}

enum Say {
    Show { title: &'static str, body: String, actions: Vec<&'static str>, urgency: u8 },
    Close,
    /// Closes it, and says so.
    Last(Sender<()>),
}

/// Nothing may wait for this. With KDE installed beside another desktop, the first
/// message starts a program that waits for a KDE that never comes.
fn notify(bus: &Connection, id: &Mutex<u32>, says: &Receiver<Say>) {
    let close = || {
        let id = std::mem::take(&mut *lock(id));
        if id != 0 {
            call(bus, NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "CloseNotification", &(id,));
        }
    };
    while let Ok(say) = says.recv() {
        // Only the last one counts, if there are more by now.
        match says.try_iter().last().unwrap_or(say) {
            Say::Show { title, body, actions, urgency } => {
                let hints = HashMap::from([("urgency", Variant::U8(urgency)), ("resident", Variant::Bool(urgency == 0)), ("desktop-entry", Variant::from("swoomo"))]);
                let old = *lock(id);
                let args = ("Swoomo", old, "media-record", title, body, actions, hints, if urgency == 0 { 0i32 } else { -1 });
                let reply = call(bus, NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "Notify", &args);
                if let Some(n) = reply.and_then(|r| r.body().deserialize::<u32>().ok()) {
                    *lock(id) = n;
                }
            }
            Say::Close => close(),
            Say::Last(closed) => {
                close();
                let _ = closed.send(());
                return;
            }
        }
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

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_SETTINGS: &str = "org.freedesktop.portal.Settings";
/// U2. The desktop's choice of light or dark, as it calls it.
const SCHEME: (&str, &str) = ("org.freedesktop.appearance", "color-scheme");

/// One of the desktop's settings. Can take a moment.
fn desktop_setting(bus: &Connection, (group, name): (&str, &str)) -> Option<Variant<'static>> {
    let r = call(bus, PORTAL, PORTAL_PATH, PORTAL_SETTINGS, "Read", &(group, name))?;
    let body = r.body();
    let v = body.deserialize::<Variant>().ok()?.try_to_owned().ok()?;
    Some(unwrapped(v.into()))
}

/// Many answers are wrapped twice.
fn unwrapped(mut v: Variant) -> Variant {
    while let Variant::Variant(inner) = v {
        v = *inner;
    }
    v
}

/// Whether the user turned off animations. Can take a moment.
pub fn wants_no_animations() -> bool {
    let ask = || desktop_setting(&block_on(Connection::session()).ok()?, ("org.gnome.desktop.interface", "enable-animations"));
    matches!(ask(), Some(Variant::Bool(false)))
}

/// U2. Whether the desktop is light. `None` until it has answered.
static LIGHT: Mutex<Option<bool>> = Mutex::new(None);
static ANSWERED: Condvar = Condvar::new();

/// 1 is dark. Everything else is light, and no answer is dark.
fn is_light(scheme: &Variant) -> bool {
    matches!(scheme, Variant::U32(0 | 2))
}

/// U2. Asks the desktop for light or dark, and then waits for changes. Call it
/// early, because the first picture should have the right colours.
pub fn follow_scheme(changed: impl Fn() + Send + 'static) {
    let tell = move |light: bool| {
        *lock(&LIGHT) = Some(light);
        ANSWERED.notify_all();
        changed();
    };
    let _ = std::thread::Builder::new().name("light or dark".into()).spawn(move || {
        let Ok(bus) = block_on(Connection::session()) else { return tell(false) };
        // Listens first, or a change right now would be missed.
        let proxy = block_on(Proxy::new(&bus, PORTAL, PORTAL_PATH, PORTAL_SETTINGS)).ok();
        let changes = proxy.as_ref().and_then(|p| block_on(p.receive_signal("SettingChanged")).ok());
        tell(desktop_setting(&bus, SCHEME).is_some_and(|v| is_light(&v)));
        let Some(mut changes) = changes else { return };
        while let Some(m) = block_on(changes.next()) {
            let body = m.body();
            let Ok((group, name, v)) = body.deserialize::<(String, String, Variant)>() else { continue };
            if (group.as_str(), name.as_str()) == SCHEME {
                tell(is_light(&unwrapped(v)));
            }
        }
    });
}

/// U2. What the desktop wants. The first call waits a little for its answer.
pub fn wants_light() -> bool {
    let first = ANSWERED.wait_timeout_while(lock(&LIGHT), Duration::from_millis(400), |l| l.is_none());
    first.is_ok_and(|mut l| *l.0.get_or_insert(false))
}

fn major(version: &str) -> u32 {
    version.split('.').next().and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn screen_check(x11: bool, wayland: bool, gnome: Option<&str>) -> Check {
    let (level, text) = match (x11, wayland, gnome.map(major)) {
        (true, ..) => (Level::Good, w().screen_60.into()),
        (_, true, Some(v)) if v < 47 => (Level::Limited, (w().screen_38)(gnome.unwrap_or_default())),
        (_, true, _) => (Level::Good, w().screen_asks.into()),
        _ => (Level::Missing, w().screen_none.into()),
    };
    Check { name: w().screen, level, text, command: None }
}

/// Whether anything on this desktop shows tray icons.
fn shows_tray() -> bool {
    let watcher = "org.kde.StatusNotifierWatcher";
    let ask = || -> Option<bool> {
        let bus = block_on(Connection::session()).ok()?;
        let p = block_on(Proxy::new(&bus, watcher, "/StatusNotifierWatcher", watcher)).ok()?;
        block_on(p.get_property("IsStatusNotifierHostRegistered")).ok()
    };
    ask().unwrap_or(false)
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

/// C10. Whether shortcuts can be recorded here. Takes a moment.
pub fn keys_work() -> bool {
    // A test with a made-up helper wants to see what Wayland shows.
    (on_x11() && std::env::var_os("SWOOMO_KEYS").is_none()) || swoomo_capture::portal::may_hear_keys()
}

/// C10. What allows it. A package puts `swoomo` where everybody finds it.
pub fn allow_keys() -> String {
    let swoomo = lasting_command();
    let name = if swoomo.starts_with("/usr/bin") { "swoomo".into() } else { format!("'{}'", swoomo.display()) };
    format!("sudo {name} allow-keys")
}

/// Takes a moment, so call it off the drawing thread.
pub fn checks() -> Vec<Check> {
    let good = |name, text: &str| Check { name, level: Level::Good, text: text.into(), command: None };
    let x11 = on_x11();
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let mut all = vec![screen_check(x11, wayland, gnome_version().as_deref())];

    all.push(if x11 {
        good(w().clicks, w().clicks_good)
    } else if clicks_work() {
        good(w().clicks, w().clicks_wayland)
    } else {
        Check { level: Level::Limited, command: Some(allow_clicks()), ..good(w().clicks, w().clicks_missing) }
    });

    all.push(match swoomo_audio::Audio::connect().and_then(|a| Ok((a.microphones()?, a.silent().ok().flatten()))) {
        Ok((_, Some(s))) => Check { level: Level::Limited, ..good(w().sound, crate::app::why_silent(s)) },
        Ok((m, _)) if m.is_empty() => Check { level: Level::Limited, ..good(w().sound, w().sound_no_microphone) },
        Ok(_) => good(w().sound, w().sound_good),
        Err(_) => Check { level: Level::Missing, ..good(w().sound, w().sound_none) },
    });
    all.push(if shows_tray() { good(w().tray, w().tray_good) } else { Check { level: Level::Limited, ..good(w().tray, w().tray_none) } });
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u2_only_a_dark_desktop_is_dark() {
        let scheme = |v: u32| is_light(&unwrapped(Variant::Variant(Box::new(Variant::U32(v)))));
        assert_eq!([0, 1, 2, 3].map(scheme), [true, false, true, false]);
        assert!(!is_light(&Variant::Bool(true)));
    }

    #[test]
    fn u3_a_chosen_folder_can_have_any_name() {
        let path = |uri| path_of(uri).unwrap();
        assert_eq!(path("file:///home/me/My%20videos/K%C3%B6ln"), Path::new("/home/me/My videos/Köln"));
        assert_eq!(path("file://my-pc/media/100%25%2"), Path::new("/media/100%%2"));
        assert_eq!(path_of("smb://server/videos"), None);
    }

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

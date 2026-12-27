//! U10. What helps to find a mistake: about the computer, about what works here, and
//! the last errors. Somebody reads it, copies it, and pastes it at GitHub. Swoomo
//! itself sends nothing.
//!
//! It is always in English, for whoever repairs it. Nothing in it can name a person,
//! a folder or a recording: errors are cut down to what Swoomo says itself before
//! they are written down at all (`words::reasons::without_names`), devices are only
//! counted, and of the system only what everybody with the same one has.

use crate::desktop::{self, Level};
use crate::engine::{lock, on_x11};
use crate::projects::list::time_parts;
use crate::shortcuts::{self, Way};
use crate::{update, words};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, UNIX_EPOCH};
use swoomo_control::versions::{running_file, seconds_now};
use swoomo_control::{Who, config_folder, send};

/// Where people say what went wrong.
pub const PROBLEMS: &str = "https://github.com/abxDEV111/swoomo/issues/new?template=problem.yml";
/// The same for a text that sounds wrong in their language.
pub const LANGUAGES: &str = "https://github.com/abxDEV111/swoomo/issues/new?template=language.yml";

/// How many errors are kept.
const KEPT: usize = 20;
/// The same one again this soon is no news, in seconds.
const SOON: u64 = 60;

/// One error, without names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Wrong {
    /// Seconds since 1970.
    at: u64,
    what: String,
}

/// Which window this is, for the errors.
static WINDOW: OnceLock<&str> = OnceLock::new();
/// Two threads of this window must not write at once.
static WRITES: Mutex<()> = Mutex::new(());

/// From now on, errors are written down as those of this window, and crashes too.
pub fn start(window: &'static str) {
    let _ = WINDOW.set(window);
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        // Only the place: the text could have anything in it.
        if let Some(l) = p.location() {
            write_down(&format!("crashed at {}:{}", place(l.file()), l.line()));
        }
        usual(p);
    }));
}

/// A place in the sources, without where they lay when this was built.
fn place(file: &str) -> &str {
    if let Some((_, rest)) = file.split_once("/registry/src/") {
        return rest.split_once('/').map_or(rest, |(_, f)| f);
    }
    match file.find("library/") {
        Some(at) if file.starts_with("/rustc/") => &file[at..],
        _ if file.starts_with('/') => file.rsplit('/').next().unwrap_or_default(),
        _ => file,
    }
}

/// Keeps an error for a report. It comes in English, as the crates say it.
pub fn remember(english: &str) {
    write_down(&words::reasons::without_names(english));
}

fn write_down(what: &str) {
    // Tests and `--report` have no window.
    let Some(window) = WINDOW.get() else { return };
    let _one = lock(&WRITES);
    // Whoever cannot write it down has other worries.
    let _ = config_folder().and_then(|f| add(&f.join("errors.json"), Wrong { at: seconds_now(), what: format!("{window}: {what}") }));
}

fn load(file: &Path) -> Vec<Wrong> {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The newest one is the first.
fn add(file: &Path, new: Wrong) -> anyhow::Result<()> {
    let mut all = load(file);
    if all.iter().any(|w| w.what == new.what && new.at.saturating_sub(w.at) < SOON) {
        return Ok(());
    }
    all.insert(0, new);
    all.truncate(KEPT);
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let other = file.with_extension(format!("{}.new", std::process::id()));
    std::fs::write(&other, serde_json::to_vec_pretty(&all)?)?;
    Ok(std::fs::rename(other, file)?)
}

/// A report in its two parts. The second one is empty if nothing went wrong.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub computer: String,
    pub errors: String,
}

impl Report {
    /// Asks the desktop, the sound server and the graphics card, so it takes a moment.
    pub fn make() -> Self {
        let all = config_folder().map(|f| load(&f.join("errors.json"))).unwrap_or_default();
        Self { computer: computer(), errors: all.iter().map(|w| format!("{}  {}\n", when(w.at), w.what)).collect() }
    }

    pub fn text(&self, errors: bool) -> String {
        match (errors, self.errors.is_empty()) {
            (false, _) => self.computer.clone(),
            (true, true) => format!("{}\nNo errors so far\n", self.computer),
            (true, false) => format!("{}\nLast errors\n{}", self.computer, self.errors),
        }
    }
}

/// "12-27 14:02", in local time.
fn when(at: u64) -> String {
    let t = time_parts(UNIX_EPOCH + Duration::from_secs(at));
    format!("{:02}-{:02} {:02}:{:02}", t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min)
}

fn computer() -> String {
    // The slow ones at once.
    let (checks, graphics, sound, way) = std::thread::scope(|s| {
        let checks = s.spawn(desktop::checks);
        let graphics = s.spawn(swoomo_render::cards);
        let sound = s.spawn(sound);
        let way = s.spawn(way);
        (checks.join().unwrap_or_default(), graphics.join().unwrap_or_default(), sound.join().unwrap_or_default(), way.join().ok().flatten())
    });
    // In the order in which `checks` finds them.
    let level = |n: usize| checks.get(n).map_or(Level::Missing, |c| c.level);
    let x11 = on_x11();
    let screen = match level(0) {
        Level::Good if x11 => "ready, 60 pictures a second",
        Level::Good => "ready, the desktop asks what to record",
        Level::Limited => "ready, but this desktop is slow at it",
        Level::Missing => "not possible",
    };
    let silent = if checks.get(2).is_some_and(|c| c.level == Level::Limited) && !sound.ends_with(" 0 microphones") { ", the computer's sound is silent now" } else { "" };
    let shortcuts = match way {
        Some(Way::Working) => "working",
        Some(Way::InGnome) => "in the settings of GNOME",
        Some(Way::AddToGnome) => "can be added to GNOME",
        Some(Way::ByHand) => "only by hand",
        Some(Way::Failed(_)) => "not working",
        None => "unknown",
    };
    let mut out = String::new();
    let mut line = |name: &str, text: &str| out += &format!("{name}: {text}\n");
    line("System", &system());
    line("Desktop", &desktop_name(x11));
    line("Screens", &screens(x11));
    line("Graphics", &if graphics.is_empty() { "no graphics card, the processor draws".into() } else { graphics.join("; ") });
    line("Processor", &processor());
    line("Sound", &format!("{sound}{silent}"));
    line("Screen", screen);
    line("Clicks", if level(1) == Level::Good { "ready" } else { "no permission" });
    line("Tray icon", if level(3) == Level::Good { "ready" } else { "this desktop shows none" });
    line("Shortcuts", shortcuts);
    format!("Swoomo {}, {}\n{out}", update::mine(), kind())
}

/// How it came to this computer.
fn kind() -> &'static str {
    if running_file().is_some() {
        "AppImage"
    } else if std::env::current_exe().is_ok_and(|p| p.starts_with("/usr") || p.starts_with("/opt")) {
        "package"
    } else {
        "built from the source"
    }
}

fn system() -> String {
    let release = ["/etc/os-release", "/usr/lib/os-release"].iter().find_map(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    // SAFETY: it gives a text that stays for as long as the program runs.
    let glibc = unsafe { std::ffi::CStr::from_ptr(libc::gnu_get_libc_version()) }.to_string_lossy();
    format!("{}, Linux {}, glibc {glibc}", distribution(&release), numbers_of(&rustix::system::uname().release().to_string_lossy()))
}

fn distribution(release: &str) -> String {
    let of = |name: &str| release.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('=')).map(|v| v.trim_matches(['"', '\'']).to_owned());
    [of("NAME").unwrap_or_else(|| "unknown".into()), of("VERSION_ID").unwrap_or_default()].join(" ").trim().to_owned()
}

/// "6.8.0" of "6.8.0-45-generic". Whoever builds a kernel may call it anything.
fn numbers_of(version: &str) -> &str {
    let end = version.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(version.len());
    version[..end].trim_end_matches('.')
}

fn desktop_name(x11: bool) -> String {
    let name = std::env::var("XDG_CURRENT_DESKTOP").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "unknown".into());
    let gnome = desktop::gnome_version().map(|v| format!(" {}", numbers_of(&v))).unwrap_or_default();
    let on = if x11 { "X11" } else if std::env::var_os("WAYLAND_DISPLAY").is_some() { "Wayland" } else { "nothing" };
    format!("{name}{gnome} on {on}, language {}", words::code())
}

fn screens(x11: bool) -> String {
    let found = if x11 { swoomo_capture::x11::sizes().unwrap_or_default() } else { vec![] };
    let mut all: Vec<String> = found.into_iter().map(|(w, h, hz)| if hz > 0.0 { format!("{w}×{h} at {hz:.0} Hz") } else { format!("{w}×{h}") }).collect();
    if all.is_empty() {
        all = plugged_in(Path::new("/sys/class/drm"));
    }
    if all.is_empty() { "unknown".into() } else { all.join(", ") }
}

/// Wayland tells programs little about screens. The kernel knows the best size of each.
fn plugged_in(drm: &Path) -> Vec<String> {
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let mut all: Vec<PathBuf> = std::fs::read_dir(drm).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| read(p.join("status")).trim() == "connected").collect();
    all.sort();
    all.iter().filter_map(|p| Some(read(p.join("modes")).lines().next()?.replace('x', "×"))).collect()
}

fn processor() -> String {
    let threads = std::thread::available_parallelism().map_or(0, usize::from);
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb: f64 = info.lines().find_map(|l| l.strip_prefix("MemTotal:")?.trim().strip_suffix("kB")?.trim().parse().ok()).unwrap_or(0.0);
    format!("{threads} threads, memory {:.0} GB", kb / 1024.0 / 1024.0)
}

/// Which server, and how many microphones. Their names could say whose they are.
fn sound() -> String {
    let Ok(audio) = swoomo_audio::Audio::connect() else { return "no sound server".into() };
    let n = audio.microphones().map_or(0, |m| m.len());
    format!("{}, {n} microphone{}", audio.server().unwrap_or_else(|_| "unknown".into()), if n == 1 { "" } else { "s" })
}

/// The bar knows it best, if it is open.
fn way() -> Option<Way> {
    send(Who::App, "keys").map_or_else(|_| Some(shortcuts::expected()), |v| serde_json::from_value(v["way"].clone()).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u10_the_last_errors_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("swoomo/errors.json");
        assert!(load(&file).is_empty());
        let say = |at, what: &str| add(&file, Wrong { at, what: what.into() }).unwrap();
        for n in 0..30 {
            say(1000 + n, &format!("editor: {n}"));
        }
        let all = load(&file);
        assert_eq!((all.len(), all[0].what.as_str()), (KEPT, "editor: 29"));
        // The same one in every picture is one error.
        say(1031, "editor: 29");
        assert_eq!(load(&file).len(), KEPT);
        assert_eq!(load(&file)[0].at, 1029);
        say(1200, "editor: 29");
        assert_eq!(load(&file)[0].at, 1200, "it happened again");
        std::fs::write(&file, "{ damaged").unwrap();
        say(1300, "bar: x");
        assert_eq!(load(&file).len(), 1);
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "nothing else stays there");
    }

    #[test]
    fn u10_the_errors_can_be_left_out() {
        let r = Report { computer: "Swoomo 1\n".into(), errors: "12-27 14:02  bar: disk full\n".into() };
        assert_eq!(r.text(false), "Swoomo 1\n");
        assert_eq!(r.text(true), "Swoomo 1\n\nLast errors\n12-27 14:02  bar: disk full\n");
        assert_eq!(Report { errors: String::new(), ..r }.text(true), "Swoomo 1\n\nNo errors so far\n");
    }

    #[test]
    fn u10_a_crash_tells_only_its_place() {
        assert_eq!(place("apps/desktop/src/engine.rs"), "apps/desktop/src/engine.rs");
        assert_eq!(place("/home/me/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/egui-0.38.0/src/ui.rs"), "egui-0.38.0/src/ui.rs");
        assert_eq!(place("/rustc/29483883eed69d5fb4db01964cdf2af4d86e9cb2/library/core/src/option.rs"), "library/core/src/option.rs");
        assert_eq!(place("/home/me/swoomo/a.rs"), "a.rs");
    }

    #[test]
    fn u10_the_system_has_no_names() {
        assert_eq!(distribution("NAME=\"Ubuntu\"\nVERSION_ID=\"22.04\"\nPRETTY_NAME=\"Anna's computer\"\n"), "Ubuntu 22.04");
        assert_eq!(distribution("NAME='Arch Linux'\n"), "Arch Linux");
        assert_eq!(distribution(""), "unknown");
        assert_eq!(numbers_of("6.8.0-45-generic"), "6.8.0");
        assert_eq!(numbers_of("6.12.anna"), "6.12");
        let dir = tempfile::tempdir().unwrap();
        for (name, status, modes) in [("card1-eDP-1", "connected\n", "1920x1080\n1280x720\n"), ("card1-HDMI-A-1", "disconnected\n", ""), ("version", "", "")] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
            std::fs::write(dir.path().join(name).join("status"), status).unwrap();
            std::fs::write(dir.path().join(name).join("modes"), modes).unwrap();
        }
        assert_eq!(plugged_in(dir.path()), ["1920×1080"]);
    }
}

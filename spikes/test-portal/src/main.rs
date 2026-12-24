//! A made-up desktop for tests, on the private message bus of a box. It says
//! whether the desktop is light or dark, answers like a person when an app asks
//! for a folder, and has a bar at the top with the menu of the app's icon. The
//! first one that starts stays. It prints what it was asked, and ends with the
//! box.

mod panel;

use anyhow::{Context, bail};
use futures_util::StreamExt;
use panel::Panel;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use zbus::message::Header;
use zbus::{Connection, MessageStream, OwnedVariant, Variant, block_on, fdo, interface};

const HELP: &str = "\
In a box, such as scripts/x11-box.sh:

  test-portal dark &       starts it; also `light`, or `none` for no choice
  test-portal light        changes the one that is running, at once
  test-portal folder DIR   what is chosen from now on; without DIR, nothing.
                           A file is saved in DIR, under the name that the app says
  test-portal menu         prints the menu of the app's icon in the top bar
  test-portal press ENTRY  clicks on an entry of this menu
";

const NAME: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const OWN: &str = "org.swoomo.TestPortal";
const SCHEME: (&str, &str) = ("org.freedesktop.appearance", "color-scheme");
/// How long it looks for a folder.
const LOOKING: Duration = Duration::from_millis(700);

/// What to answer.
#[derive(Clone, Default)]
struct Answers(Arc<Mutex<(u32, Option<PathBuf>)>>);

impl Answers {
    fn lock(&self) -> MutexGuard<'_, (u32, Option<PathBuf>)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns true if the desktop is lighter or darker now.
    fn learn(&self, words: &[String]) -> bool {
        let mut me = self.lock();
        let scheme = match words[0].as_str() {
            "dark" => 1,
            "light" => 2,
            "folder" => {
                me.1 = words.get(1).map(PathBuf::from);
                return false;
            }
            _ => 0,
        };
        std::mem::replace(&mut me.0, scheme) != scheme
    }

    fn setting(&self, group: &str, name: &str) -> fdo::Result<Variant<'static>> {
        if (group, name) == SCHEME { Ok(Variant::U32(self.lock().0)) } else { Err(fdo::Error::UnknownProperty(format!("{group} {name}"))) }
    }
}

struct Settings(Answers);

#[interface(name = "org.freedesktop.portal.Settings")]
impl Settings {
    /// The real one wraps this answer twice too.
    fn read(&self, group: &str, name: &str) -> fdo::Result<Variant<'static>> {
        Ok(Variant::Variant(Box::new(self.0.setting(group, name)?)))
    }

    fn read_one(&self, group: &str, name: &str) -> fdo::Result<Variant<'static>> {
        self.0.setting(group, name)
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        2
    }
}

struct Folders(Answers);

#[interface(name = "org.freedesktop.portal.FileChooser")]
impl Folders {
    fn open_file(&self, _parent: &str, title: &str, options: HashMap<String, OwnedVariant>, #[zbus(header)] header: Header<'_>, #[zbus(connection)] bus: &Connection) -> fdo::Result<zbus::OwnedObjectPath> {
        let is_folder = options.get("directory").is_some_and(|v| matches!(&**v, Variant::Bool(true)));
        println!("asked: {title}, {}", if is_folder { "a folder" } else { "a file" });
        answer(self.0.lock().1.clone(), &options, &header, bus)
    }

    fn save_file(&self, _parent: &str, title: &str, options: HashMap<String, OwnedVariant>, #[zbus(header)] header: Header<'_>, #[zbus(connection)] bus: &Connection) -> fdo::Result<zbus::OwnedObjectPath> {
        let name = text(&options, "current_name").unwrap_or_default();
        println!("asked: {title}, a place for {name}");
        answer(self.0.lock().1.as_ref().map(|d| d.join(name)), &options, &header, bus)
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        4
    }
}

fn text(options: &HashMap<String, OwnedVariant>, name: &str) -> Option<String> {
    options.get(name).and_then(|v| if let Variant::Str(s) = &**v { Some(s.to_string()) } else { None })
}

/// Says a moment later what was chosen.
fn answer(chosen: Option<PathBuf>, options: &HashMap<String, OwnedVariant>, header: &Header<'_>, bus: &Connection) -> fdo::Result<zbus::OwnedObjectPath> {
    let sender = header.sender().map(ToString::to_string).unwrap_or_default();
    let token = text(options, "handle_token").unwrap_or_else(|| "t".into());
    let path = format!("{PATH}/request/{}/{token}", sender.trim_start_matches(':').replace('.', "_"));
    let (bus, to) = (bus.clone(), path.clone());
    std::thread::spawn(move || {
        std::thread::sleep(LOOKING);
        let uris = chosen.iter().map(|f| uri(&f.to_string_lossy())).collect::<Vec<_>>();
        println!("answered: {}", uris.first().map_or("cancelled", String::as_str));
        let found = HashMap::from([("uris", Variant::from(uris))]);
        let body = (u32::from(chosen.is_none()), found);
        let _ = block_on(bus.emit_signal(Some(sender.as_str()), to.as_str(), "org.freedesktop.portal.Request", "Response", &body));
    });
    path.try_into().map_err(|e| fdo::Error::Failed(format!("{e}")))
}

struct Own(Answers, Panel);

#[interface(name = "org.swoomo.TestPortal")]
impl Own {
    async fn say(&self, words: Vec<String>, #[zbus(connection)] bus: &Connection) -> fdo::Result<String> {
        match words[0].as_str() {
            "menu" => return Ok(self.1.text()),
            "press" if self.1.press(&words[1], bus).await => {}
            "press" => return Ok(format!("nothing to press is called {}", words[1])),
            _ if self.0.learn(&words) => {
                let body = (SCHEME.0, SCHEME.1, Variant::U32(self.0.lock().0));
                bus.emit_signal(None::<&str>, PATH, SETTINGS, "SettingChanged", &body).await?;
            }
            _ => {}
        }
        Ok(String::new())
    }
}

/// As desktops write a place: everything unusual as `%20`.
fn uri(path: &str) -> String {
    let usual = |b: &u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(b);
    path.bytes().fold("file://".into(), |out, b| if usual(&b) { out + &char::from(b).to_string() } else { out + &format!("%{b:02X}") })
}

fn main() -> anyhow::Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if !matches!(words.iter().map(String::as_str).collect::<Vec<_>>()[..], ["dark" | "light" | "none" | "folder" | "menu"] | ["folder" | "press", _]) {
        bail!("{HELP}");
    }
    if std::env::var_os("BOX").is_none() {
        bail!("this is only for the boxes, never for a real desktop\n\n{HELP}");
    }
    let bus = block_on(Connection::session()).context("this box has no message bus")?;
    if let Ok(answer) = block_on(bus.call_method(Some(NAME), PATH, Some(OWN), "Say", &(&words,))) {
        let answer: String = answer.body().deserialize()?;
        if !answer.is_empty() {
            println!("{answer}");
        }
        return Ok(());
    }
    if matches!(words[0].as_str(), "menu" | "press") {
        bail!("start it first");
    }
    let answers = Answers::default();
    answers.learn(&words);
    let panel = Panel::default();
    let build = zbus::connection::Builder::session()
        .serve_at(PATH, Settings(answers.clone()))
        .serve_at(PATH, Folders(answers.clone()))
        .serve_at(PATH, Own(answers, panel.clone()))
        .serve_at(panel::PATH, panel::Watcher(panel.clone()));
    let bus = block_on(build.name(NAME).name(panel::NAME).build())?;
    panel.follow(&bus)?;
    // It can only answer while a thread waits inside the library. The end of the
    // box is the end of its bus.
    let mut all = MessageStream::from(&bus);
    while let Some(Ok(_)) = block_on(all.next()) {}
    Ok(())
}

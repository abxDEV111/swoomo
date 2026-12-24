//! The bar at the top of a made-up desktop, with the menu of the app's icon.
//! Treats a menu like Ubuntu's extension for GNOME: it knows an entry by its
//! number, changes only what it is told about it, and never moves it.

use futures_util::StreamExt;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use zbus::message::{Header, Type};
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant, Variant, block_on, interface};

pub const NAME: &str = "org.kde.StatusNotifierWatcher";
pub const PATH: &str = "/StatusNotifierWatcher";
const MENU: &str = "com.canonical.dbusmenu";
/// The extension reads this one from the icon.
const MENU_PATH: &str = "/StatusNotifierItem/menu";

type About = HashMap<String, OwnedVariant>;

#[derive(Default)]
struct Icon {
    app: String,
    entries: Vec<(i32, About)>,
}

#[derive(Clone, Default)]
pub struct Panel(Arc<Mutex<Icon>>);

impl Panel {
    fn lock(&self) -> MutexGuard<'_, Icon> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reads the menu again whenever the app says that it has changed.
    pub fn follow(&self, bus: &Connection) -> zbus::Result<()> {
        let rule = MatchRule::builder().msg_type(Type::Signal).interface(MENU).member("LayoutUpdated").build()?;
        let mut news = block_on(MessageStream::for_match_rule(rule, bus, None))?;
        let (me, bus) = (self.clone(), bus.clone());
        std::thread::spawn(move || {
            while let Some(Ok(_)) = block_on(news.next()) {
                me.read(&bus);
            }
        });
        Ok(())
    }

    fn read(&self, bus: &Connection) {
        let app = self.lock().app.clone();
        if let Err(e) = self.update(bus, &app) {
            println!("no menu: {e}");
        }
    }

    fn update(&self, bus: &Connection, app: &str) -> zbus::Result<()> {
        let answer = block_on(bus.call_method(Some(app), MENU_PATH, Some(MENU), "GetLayout", &(0i32, -1i32, vec!["type", "children-display"])))?;
        let (_, (_, _, children)): (u32, (i32, About, Vec<OwnedVariant>)) = answer.body().deserialize()?;
        let mut told = vec![];
        for c in children {
            let (id, about, _) = <(i32, About, Vec<OwnedVariant>)>::try_from(c)?;
            told.push((id, about));
        }
        let new: Vec<i32> = told.iter().map(|t| t.0).filter(|id| self.lock().entries.iter().all(|e| e.0 != *id)).collect();
        // Only of the new ones, it asks for everything.
        let answer = block_on(bus.call_method(Some(app), MENU_PATH, Some(MENU), "GetGroupProperties", &(&new, Vec::<&str>::new())))?;
        let mut all: HashMap<i32, About> = answer.body().deserialize::<Vec<(i32, About)>>()?.into_iter().collect();
        let mut icon = self.lock();
        for (place, (id, about)) in told.iter().enumerate() {
            let more = about.clone().into_iter().chain(all.remove(id).filter(|_| new.contains(id)).unwrap_or_default());
            if let Some(known) = icon.entries.iter_mut().find(|e| e.0 == *id) {
                known.1.extend(more);
            } else {
                let place = place.min(icon.entries.len());
                icon.entries.insert(place, (*id, more.collect()));
            }
        }
        icon.entries.retain(|e| told.iter().any(|t| t.0 == e.0));
        Ok(())
    }

    /// "[Start recording] | [Quit]". What nobody can press has no brackets.
    pub fn text(&self) -> String {
        let one = |about: &About| {
            let label = words(about, "label");
            match (words(about, "type") == "separator", about.get("enabled").map(|v| plain(v))) {
                (true, _) if label.is_empty() => "|".into(),
                (true, _) => format!("| {label} |"),
                (false, Some(Variant::Bool(false))) => label,
                (false, _) => format!("[{label}]"),
            }
        };
        self.lock().entries.iter().map(|e| one(&e.1)).collect::<Vec<_>>().join(" ")
    }

    /// Clicks on an entry. Returns false if there is none with this name.
    pub async fn press(&self, name: &str, bus: &Connection) -> bool {
        let (app, found) = {
            let icon = self.lock();
            let found = icon.entries.iter().find(|e| words(&e.1, "label") == name && words(&e.1, "type") != "separator").map(|e| e.0);
            (icon.app.clone(), found)
        };
        let Some(id) = found else { return false };
        let click = (id, "clicked", Variant::I32(0), 0u32);
        bus.call_method(Some(app.as_str()), MENU_PATH, Some(MENU), "Event", &click).await.is_ok()
    }
}

fn plain<'a>(v: &'a Variant<'a>) -> &'a Variant<'a> {
    if let Variant::Variant(inner) = v { plain(inner) } else { v }
}

fn words(about: &About, name: &str) -> String {
    match about.get(name).map(|v| plain(v)) {
        Some(Variant::Str(s)) => s.to_string(),
        _ => String::new(),
    }
}

pub struct Watcher(pub Panel);

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, _name: &str, #[zbus(header)] header: Header<'_>, #[zbus(connection)] bus: &Connection) {
        let app = header.sender().map(ToString::to_string).unwrap_or_default();
        *self.0.lock() = Icon { app, entries: vec![] };
        let (panel, bus) = (self.0.clone(), bus.clone());
        // The app answers only after this call.
        std::thread::spawn(move || panel.read(&bus));
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
}

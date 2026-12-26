//! C10. Shortcuts are saved, and what somebody types is not.

use std::time::Duration;
use swoomo_capture::x11::{Target, X11};
use swoomo_capture::Fake;
use swoomo_project::{Backend, Event, Project, Source, SourceKind};
use swoomo_recorder::{DEFAULT_MAX_FILE, DEFAULT_MIN_FREE, Keys, Options, Recorder, Warning};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, Window};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

fn options(parent: &std::path::Path, keys: Option<Keys>) -> Options {
    Options {
        parent: parent.to_owned(),
        name: "Test".into(),
        capture: Box::new(Fake::default()),
        backend: Backend::Fake,
        source: Source { kind: SourceKind::Screen, name: "Fake".into(), crop: None },
        microphone: None,
        system: None,
        camera: None,
        keys,
        min_free: DEFAULT_MIN_FREE,
        max_file: DEFAULT_MAX_FILE,
    }
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn saved(p: &Project) -> Vec<String> {
    p.events().unwrap().filter_map(|e| if let Event::Keys { keys, .. } = e { Some(keys.join("+")) } else { None }).collect()
}

#[test]
fn c10_shortcuts_are_saved_only_if_somebody_wants_it() {
    let run = |keys: Option<Keys>| {
        let dir = tempfile::tempdir().unwrap();
        let r = Recorder::arm(options(dir.path(), keys)).unwrap();
        r.begin();
        sleep(4500);
        let p = r.project().clone();
        let warnings = r.stop().unwrap().warnings;
        (p.load().unwrap().keys, saved(&p), warnings)
    };
    let (none, some) = std::thread::scope(|s| {
        let some = s.spawn(|| run(Some(Keys { alone: false, without: vec!["Ctrl+S".into()] })));
        (run(None), some.join().unwrap())
    });
    assert_eq!(none, (false, vec![], vec![]));
    assert!(some.0 && some.2.is_empty());
    // One of the four is that of Swoomo itself.
    assert!((2..=4).contains(&some.1.len()) && !some.1.contains(&"Ctrl+S".into()) && some.1.contains(&"Alt+Tab".into()), "{some:?}");
}

/// Presses keys as X11 passes them on from a keyboard.
struct Hands {
    conn: RustConnection,
    root: Window,
    first: u8,
    symbols: Vec<Vec<u32>>,
}

impl Hands {
    fn new() -> Self {
        let (conn, screen) = x11rb::connect(None).unwrap();
        let (root, first, last) = (conn.setup().roots[screen].root, conn.setup().min_keycode, conn.setup().max_keycode);
        let all = conn.get_keyboard_mapping(first, last - first + 1).unwrap().reply().unwrap();
        let symbols = all.keysyms.chunks(all.keysyms_per_keycode.into()).map(<[u32]>::to_vec).collect();
        Self { conn, root, first, symbols }
    }

    /// The key with this symbol, and whether it needs Shift.
    fn key(&self, symbol: u32) -> (u8, bool) {
        let at = |level: usize| self.symbols.iter().position(|s| s.get(level) == Some(&symbol));
        let (i, shift) = at(0).map(|i| (i, false)).or(at(1).map(|i| (i, true))).unwrap_or_else(|| panic!("no key for {symbol:#x}"));
        (self.first + i as u8, shift)
    }

    fn send(&self, code: u8, down: bool) {
        self.conn.xtest_fake_input(if down { KEY_PRESS_EVENT } else { KEY_RELEASE_EVENT }, code, 0, self.root, 0, 0, 0).unwrap();
        self.conn.flush().unwrap();
        sleep(4);
    }

    /// All of them down, and then up again.
    fn press(&self, symbols: &[u32]) {
        let codes: Vec<u8> = symbols.iter().map(|s| self.key(*s).0).collect();
        codes.iter().for_each(|c| self.send(*c, true));
        codes.iter().rev().for_each(|c| self.send(*c, false));
    }

    fn write(&self, text: &str) {
        for c in text.chars() {
            let (code, shift) = self.key(c as u32);
            let shift = shift.then(|| self.key(SHIFT).0);
            shift.iter().for_each(|s| self.send(*s, true));
            self.send(code, true);
            self.send(code, false);
            shift.iter().for_each(|s| self.send(*s, false));
        }
    }
}

const SHIFT: u32 = 0xffe1;
const CTRL: u32 = 0xffe3;
const ESC: u32 = 0xff1b;

/// The check of Phase 4: types a sentence, and looks for it in all files.
#[test]
#[ignore = "needs scripts/test-x11.sh"]
fn c10_typed_text_is_in_no_file() {
    let secret = "My password is Tr0ub4dor, and nobody saves it!";
    for alone in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let o = options(dir.path(), Some(Keys { alone, without: vec!["Ctrl+Alt+R".into()] }));
        let r = Recorder::arm(Options { capture: Box::new(X11::connect(Target::Monitor(None)).unwrap()), backend: Backend::X11, ..o }).unwrap();
        r.begin();
        sleep(400);
        let hands = Hands::new();
        hands.write(secret);
        hands.press(&[CTRL, 's'.into()]);
        hands.write(secret);
        hands.press(&[ESC]);
        hands.press(&[CTRL, SHIFT, 'p'.into()]);
        hands.press(&[CTRL, 0xffe9, 'r'.into()]);
        hands.write(secret);
        sleep(300);
        let p = r.project().clone();
        assert!(!r.stop().unwrap().warnings.contains(&Warning::NoKeys));
        let want: &[&str] = if alone { &["Ctrl+S", "Esc", "Ctrl+Shift+P"] } else { &["Ctrl+S", "Ctrl+Shift+P"] };
        assert_eq!(saved(&p), want);
        // Neither the whole text nor its letters one by one.
        let mut files = 0;
        let mut folders = vec![p.dir().to_owned()];
        while let Some(f) = folders.pop() {
            for e in std::fs::read_dir(f).unwrap().flatten() {
                if e.path().is_dir() {
                    folders.push(e.path());
                    continue;
                }
                files += 1;
                let text = String::from_utf8_lossy(&std::fs::read(e.path()).unwrap()).to_lowercase();
                let letters: String = text.chars().filter(|c| c.is_alphanumeric()).collect();
                assert!(!text.contains("password") && !letters.contains("tr0ub4dor"), "{}", e.path().display());
                if e.path().extension().is_some_and(|x| x == "jsonl") {
                    assert!(!text.contains(r#"["p"]"#) && !text.contains(r#""key""#), "{text}");
                }
            }
        }
        assert!(files >= 3, "{files} files");
    }
}

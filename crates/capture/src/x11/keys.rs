//! C10. Shortcuts on X11, where every program may hear the keyboard. What is not
//! a shortcut is thrown away right here: see `swoomo-keys`.

use crate::keymap::Keymap;
use swoomo_keys::Held;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

/// X11 counts the kernel's numbers from here.
const FIRST: u32 = 8;

pub struct Keyboard {
    keymap: Keymap,
    held: Held,
    alone: bool,
}

impl Keyboard {
    pub fn new(conn: &RustConnection, alone: bool) -> anyhow::Result<Self> {
        Ok(Self { keymap: keymap(conn)?, held: Held::default(), alone })
    }

    /// If this event is the press of a shortcut: the server's time, and its keys.
    pub fn follow(&mut self, conn: &RustConnection, root: Window, e: &Event) -> anyhow::Result<Option<(u32, Vec<String>)>> {
        match e {
            Event::XinputRawKeyPress(e) if e.detail >= FIRST => {
                // Only a shortcut is worth a question.
                let layout = if self.held.is_empty() { 0 } else { layout(conn, root)? };
                return Ok(self.keymap.press(&mut self.held, e.detail - FIRST, layout, self.alone).map(|k| (e.time, k)));
            }
            Event::XinputRawKeyRelease(e) if e.detail >= FIRST => self.held.release(e.detail - FIRST),
            Event::MappingNotify(_) => self.keymap = keymap(conn)?,
            _ => {}
        }
        Ok(None)
    }

    /// After all events. If Ctrl goes up while another terminal shows, nobody
    /// tells, and what is typed after that would look like shortcuts.
    pub fn check(&mut self, conn: &RustConnection) -> anyhow::Result<()> {
        if !self.held.is_empty() {
            let down = conn.query_keymap()?.reply()?.keys;
            self.held.compare(|code| down.get((code + FIRST) as usize / 8).is_some_and(|b| b >> ((code + FIRST) % 8) & 1 == 1));
        }
        Ok(())
    }
}

/// Which of the user's layouts is in use. The two bits above the buttons say it.
fn layout(conn: &RustConnection, root: Window) -> anyhow::Result<usize> {
    let mask = u16::from(conn.query_pointer(root)?.reply()?.mask);
    Ok(usize::from(mask >> 13 & 3))
}

fn keymap(conn: &RustConnection) -> anyhow::Result<Keymap> {
    let (first, last) = (conn.setup().min_keycode, conn.setup().max_keycode);
    let all = conn.get_keyboard_mapping(first, last - first + 1)?.reply()?;
    let mut map = Keymap::default();
    for (i, symbols) in all.keysyms.chunks(usize::from(all.keysyms_per_keycode).max(1)).enumerate() {
        // Two symbols of the first layout and two of the second, then the third
        // and fourth ones of both.
        let of = |i: usize| symbols.get(i).copied().unwrap_or(0);
        let code = u32::from(first) + i as u32;
        if of(0) != 0 && code >= FIRST {
            map.insert(code - FIRST, vec![[of(0), of(1)], [of(2), of(3)]]);
        }
    }
    Ok(map)
}

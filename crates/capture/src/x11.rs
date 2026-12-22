//! X11: shared-memory pictures, XFixes cursor, XInput2 raw clicks.

use crate::{Buffers, CaptureBackend, Captured, CursorImage, End, Frame, Size, Ticker, now_ns, straight};
use anyhow::{Context, bail, ensure};
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::Event;
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xinput::{ConnectionExt as _, Device, EventMask as XiMask, XIEventMask};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, ImageFormat, MapState, Window,
};
use x11rb::rust_connection::RustConnection;

const FPS: u32 = 60;
const BUFFERS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Area {
    /// The part of `self` inside `other`.
    fn within(self, other: Area) -> Area {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = (self.x + self.width as i32).min(other.x + other.width as i32);
        let bottom = (self.y + self.height as i32).min(other.y + other.height as i32);
        Area { x, y, width: (right - x).max(0) as u32, height: (bottom - y).max(0) as u32 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    pub name: String,
    pub area: Area,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: Window,
    pub title: String,
}

#[derive(Debug, Clone)]
pub enum Target {
    /// A monitor by name, or the main one.
    Monitor(Option<String>),
    Window(Window),
}

pub struct X11 {
    conn: Arc<RustConnection>,
    root: Window,
    target: Target,
}

impl X11 {
    pub fn connect(target: Target) -> anyhow::Result<Self> {
        let (conn, root) = open()?;
        conn.composite_query_version(0, 4)?.reply().context("this X server has no Composite extension")?;
        conn.xfixes_query_version(5, 0)?.reply().context("this X server has no XFixes extension")?;
        let shm = conn.shm_query_version()?.reply().context("this X server has no shared memory")?;
        ensure!((shm.major_version, shm.minor_version) >= (1, 2), "this X server is too old: it needs MIT-SHM 1.2");
        Ok(Self { conn: Arc::new(conn), root, target })
    }
}

fn open() -> anyhow::Result<(RustConnection, Window)> {
    let (conn, screen) = x11rb::connect(None).context("cannot reach an X server")?;
    let root = conn.setup().roots[screen].root;
    let depth = conn.setup().roots[screen].root_depth;
    ensure!(depth == 24, "unsupported screen depth: {depth} bits, 24 needed");
    // XWayland only shows X11 apps, never the whole desktop.
    if conn.query_extension(b"XWAYLAND")?.reply()?.present
        || monitors_of(&conn, root)?.iter().any(|m| m.name.starts_with("XWAYLAND"))
    {
        bail!("this is a Wayland desktop, so X11 recording cannot see it");
    }
    Ok((conn, root))
}

/// Monitors on this X11 desktop. Fails on Wayland.
pub fn monitors() -> anyhow::Result<Vec<Monitor>> {
    let (conn, root) = open()?;
    monitors_of(&conn, root)
}

fn monitors_of(conn: &RustConnection, root: Window) -> anyhow::Result<Vec<Monitor>> {
    let mut found = vec![];
    let version = conn.randr_query_version(1, 5)?.reply();
    if version.is_ok_and(|v| (v.major_version, v.minor_version) >= (1, 5)) {
        for m in conn.randr_get_monitors(root, true)?.reply()?.monitors {
            let name = conn.get_atom_name(m.name)?.reply()?.name;
            found.push(Monitor {
                name: String::from_utf8_lossy(&name).into_owned(),
                area: Area { x: m.x.into(), y: m.y.into(), width: m.width.into(), height: m.height.into() },
                primary: m.primary,
            });
        }
    }
    if found.is_empty() {
        let g = conn.get_geometry(root)?.reply()?;
        let area = Area { x: 0, y: 0, width: g.width.into(), height: g.height.into() };
        found.push(Monitor { name: "Screen".into(), area, primary: true });
    }
    Ok(found)
}

/// Open windows, as the window manager lists them.
pub fn windows() -> anyhow::Result<Vec<WindowInfo>> {
    let (conn, root) = open()?;
    let list = atom(&conn, "_NET_CLIENT_LIST")?;
    let ids = conn.get_property(false, root, list, AtomEnum::WINDOW, 0, 4096)?.reply()?;
    let ids: Vec<Window> = ids.value32().into_iter().flatten().collect();
    let (name, utf8) = (atom(&conn, "_NET_WM_NAME")?, atom(&conn, "UTF8_STRING")?);
    let mut out = vec![];
    for id in ids {
        // Windows can close while we ask about them.
        let title = |property: u32, kind: u32| -> Option<String> {
            let r = conn.get_property(false, id, property, kind, 0, 1024).ok()?.reply().ok()?;
            (!r.value.is_empty()).then(|| String::from_utf8_lossy(&r.value).into_owned())
        };
        let title = title(name, utf8).or_else(|| title(AtomEnum::WM_NAME.into(), AtomEnum::ANY.into()));
        if let Some(title) = title {
            out.push(WindowInfo { id, title });
        }
    }
    Ok(out)
}

fn atom(conn: &RustConnection, name: &str) -> anyhow::Result<u32> {
    Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
}

/// Shared memory that the X server writes pictures into.
struct Segment {
    ptr: NonNull<u8>,
    len: usize,
    seg: u32,
}

// Plain memory. The server writes to it only while the capture thread holds
// the segment and waits for the reply.
unsafe impl Send for Segment {}
unsafe impl Sync for Segment {}

impl Segment {
    fn new(conn: &RustConnection, len: usize) -> anyhow::Result<Self> {
        let fd = rustix::fs::memfd_create("swoomo-shm", rustix::fs::MemfdFlags::CLOEXEC)
            .context("cannot create shared memory")?;
        rustix::fs::ftruncate(&fd, len as u64)?;
        // SAFETY: a new mapping, unmapped once in `drop`.
        let ptr = unsafe { mmap(std::ptr::null_mut(), len, ProtFlags::READ, MapFlags::SHARED, &fd, 0)? };
        let seg = conn.generate_id()?;
        let this = Self { ptr: NonNull::new(ptr.cast()).context("cannot map shared memory")?, len, seg };
        conn.shm_attach_fd(seg, fd, false)?.check().context("the X server refused shared memory")?;
        Ok(this)
    }
}

impl Deref for Segment {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: mapped for `len` bytes until drop.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for Segment {
    fn drop(&mut self) {
        // SAFETY: mapped in `new`, and nothing borrows it any more. The server
        // drops its side when the connection closes.
        unsafe {
            let _ = munmap(self.ptr.as_ptr().cast(), self.len);
        }
    }
}

/// What to read, and where it sits on the desktop.
struct Source {
    drawable: u32,
    /// Offset of the picture inside `drawable`.
    dx: i16,
    dy: i16,
    /// Position and size on the desktop.
    area: Area,
}

/// Follows one window as it moves, resizes and closes.
struct Tracked {
    client: Window,
    /// The outermost window, including the title bar.
    outer: Window,
    /// The visible part of `outer`: without shadows and invisible borders.
    source: Source,
    pixmap: Option<u32>,
}

impl Tracked {
    fn new(conn: &RustConnection, root: Window, client: Window) -> anyhow::Result<Self> {
        let area = Area { x: 0, y: 0, width: 0, height: 0 };
        let mut this = Self { client, outer: 0, source: Source { drawable: 0, dx: 0, dy: 0, area }, pixmap: None };
        this.refresh(conn, root)?;
        Ok(this)
    }

    /// Finds the outermost window. Window managers may replace it when an app
    /// hides its window and shows it again.
    fn find_outer(&mut self, conn: &RustConnection, root: Window) -> anyhow::Result<()> {
        let mut outer = self.client;
        loop {
            let tree = conn.query_tree(outer)?.reply().context("this window is no longer open")?;
            if tree.parent == root || tree.parent == 0 {
                break;
            }
            outer = tree.parent;
        }
        if outer == self.outer {
            return Ok(());
        }
        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        for w in [self.client, outer] {
            conn.change_window_attributes(w, &events)?.check()?;
        }
        // Does nothing extra when a compositor already does this.
        conn.composite_redirect_window(outer, Redirect::AUTOMATIC)?.check()?;
        self.outer = outer;
        Ok(())
    }

    /// Reads the window's current picture and place. Keeps the old ones while
    /// the window is minimised. Fails when the window is closed.
    fn refresh(&mut self, conn: &RustConnection, root: Window) -> anyhow::Result<()> {
        self.find_outer(conn, root)?;
        if conn.get_window_attributes(self.outer)?.reply()?.map_state != MapState::VIEWABLE {
            return Ok(());
        }
        let g = conn.get_geometry(self.outer)?.reply()?;
        let border = i32::from(g.border_width);
        // A window's picture includes its border.
        let whole = Area {
            x: g.x.into(),
            y: g.y.into(),
            width: u32::from(g.width) + 2 * border as u32,
            height: u32::from(g.height) + 2 * border as u32,
        };
        let c = conn.get_geometry(self.client)?.reply()?;
        let at = conn.translate_coordinates(self.client, root, 0, 0)?.reply()?;
        let extents = |name: &str| -> anyhow::Result<Option<[i32; 4]>> {
            let r = conn.get_property(false, self.client, atom(conn, name)?, AtomEnum::CARDINAL, 0, 4)?.reply()?;
            let v: Vec<i32> = r.value32().into_iter().flatten().map(|v| v as i32).collect();
            Ok(v.try_into().ok())
        };
        // Left, right, top, bottom. Apps that draw their own frame report the
        // shadow around it; otherwise the window manager reports its frame.
        let [l, r, t, b] = match extents("_GTK_FRAME_EXTENTS")? {
            Some(shadow) => shadow.map(|v| -v),
            None => extents("_NET_FRAME_EXTENTS")?.unwrap_or_default(),
        };
        let visible = Area {
            x: i32::from(at.dst_x) - l,
            y: i32::from(at.dst_y) - t,
            width: (i32::from(c.width) + l + r).max(0) as u32,
            height: (i32::from(c.height) + t + b).max(0) as u32,
        }
        .within(whole);
        let visible = if visible.width < 16 || visible.height < 16 { whole } else { visible };

        let pixmap = conn.generate_id()?;
        match conn.composite_name_window_pixmap(self.outer, pixmap)?.check() {
            Ok(()) => {}
            // It was hidden in the meantime: keep the last picture.
            Err(ReplyError::X11Error(_)) => return Ok(()),
            Err(e) => return Err(e.into()),
        }
        if let Some(old) = self.pixmap.replace(pixmap) {
            conn.free_pixmap(old)?;
        }
        self.source = Source {
            drawable: pixmap,
            dx: (visible.x - whole.x) as i16,
            dy: (visible.y - whole.y) as i16,
            area: visible,
        };
        Ok(())
    }
}

impl CaptureBackend for X11 {
    fn has_clicks(&self) -> bool {
        self.conn.xinput_xi_query_version(2, 2).is_ok_and(|c| c.reply().is_ok())
    }

    fn run(&mut self, out: &mut dyn FnMut(Captured), stop: &AtomicBool) -> anyhow::Result<End> {
        let (conn, root) = (self.conn.clone(), self.root);
        if self.has_clicks() {
            let mask = XiMask { deviceid: Device::ALL_MASTER.into(), mask: vec![XIEventMask::RAW_BUTTON_PRESS] };
            conn.xinput_xi_select_events(root, &[mask])?.check()?;
        }
        let (mut window, mut screen) = (None, None);
        match &self.target {
            Target::Window(id) => window = Some(Tracked::new(&conn, root, *id)?),
            Target::Monitor(name) => {
                let area = find_monitor(monitors_of(&conn, root)?, name.as_deref())?.area;
                screen = Some(Source { drawable: root, dx: area.x as i16, dy: area.y as i16, area });
                let events = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
                conn.change_window_attributes(root, &events)?.check()?;
            }
        }

        let mut buffers: Option<(usize, Buffers<Segment>)> = None;
        let mut last: Option<Frame> = None;
        let mut size = Size::default();
        let mut pointer = Pointer::default();
        let mut tick = Ticker::new(FPS);
        while !stop.load(Relaxed) {
            let mut changed = false;
            while let Some(event) = conn.poll_for_event()? {
                match event {
                    // Buttons 4 to 7 are scrolling.
                    Event::XinputRawButtonPress(e) if !(4..=7).contains(&e.detail) => {
                        let t = server_ns(e.time, now_ns());
                        out(Captured::Click { t, button: e.detail.min(255) as u8 });
                    }
                    Event::DestroyNotify(e) if window.as_ref().is_some_and(|w| e.window == w.client) => {
                        return Ok(End::SourceGone);
                    }
                    Event::ConfigureNotify(_) | Event::MapNotify(_) | Event::ReparentNotify(_) => changed = true,
                    _ => {}
                }
            }
            if changed {
                if let Some(w) = &mut window
                    && w.refresh(&conn, root).is_err()
                    // Only the frame may be gone, while the window lives on.
                    && conn.get_geometry(w.client)?.reply().is_err()
                {
                    return Ok(End::SourceGone);
                }
                if let (Some(s), Target::Monitor(name)) = (&mut screen, &self.target) {
                    // The resolution changed, or a monitor was unplugged.
                    let Ok(m) = find_monitor(monitors_of(&conn, root)?, name.as_deref()) else {
                        return Ok(End::SourceGone);
                    };
                    *s = Source { drawable: root, dx: m.area.x as i16, dy: m.area.y as i16, area: m.area };
                }
            }
            let Some(src) = window.as_ref().map(|w| &w.source).or(screen.as_ref()) else { bail!("nothing to record") };
            let (w, h) = (src.area.width, src.area.height);
            let len = w as usize * h as usize * 4;
            if src.drawable != 0 && len > 0 && size.accept((w, h), now_ns()) {
                // Windows change size often while being dragged: only grow.
                if buffers.as_ref().is_none_or(|(size, _)| *size < len) {
                    let made: anyhow::Result<Vec<_>> = (0..BUFFERS).map(|_| Segment::new(&conn, len)).collect();
                    buffers = Some((len, Buffers::new(made?)));
                }
                let Some((_, pool)) = &buffers else { bail!("no picture buffers") };
                let t = now_ns();
                if let Some(b) = pool.take() {
                    let zpixmap = ImageFormat::Z_PIXMAP.into();
                    let got = conn
                        .shm_get_image(src.drawable, src.dx, src.dy, w as u16, h as u16, !0, zpixmap, b.seg, 0)?
                        .reply();
                    match got {
                        Ok(_) => {
                            let same = last.as_ref().is_some_and(|l| (l.width, l.height) == (w, h) && l.data()[..len] == b[..len]);
                            if same {
                                pool.give_back(b);
                            } else {
                                let f = pool.lend(b, t, w, h, w as usize * 4);
                                last = Some(f.clone());
                                out(Captured::Frame(f));
                            }
                        }
                        // The size changed under us. The next round knows more.
                        Err(ReplyError::X11Error(_)) => pool.give_back(b),
                        Err(e) => return Err(e.into()),
                    }
                } else {
                    out(Captured::Dropped { t });
                }
            }
            pointer.update(&conn, src.area, out)?;
            tick.wait();
        }
        Ok(End::Stopped)
    }
}

#[derive(Default)]
struct Pointer {
    sent: Option<(i32, i32, u64)>,
    hidden: bool,
    images: std::collections::HashSet<u64>,
}

impl Pointer {
    fn update(&mut self, conn: &RustConnection, area: Area, out: &mut dyn FnMut(Captured)) -> anyhow::Result<()> {
        let c = conn.xfixes_get_cursor_image()?.reply()?;
        let t = now_ns();
        let (x, y) = (i32::from(c.x) - area.x, i32::from(c.y) - area.y);
        let inside = (0..area.width as i32).contains(&x) && (0..area.height as i32).contains(&y);
        // Apps hide the pointer by making it empty.
        if !inside || c.cursor_image.iter().all(|p| p >> 24 == 0) {
            if !self.hidden {
                self.hidden = true;
                self.sent = None;
                out(Captured::CursorHidden { t });
            }
            return Ok(());
        }
        self.hidden = false;
        let serial = u64::from(c.cursor_serial);
        if self.images.insert(serial) {
            out(Captured::CursorImage(CursorImage {
                serial,
                width: c.width.into(),
                height: c.height.into(),
                hot_x: c.xhot.into(),
                hot_y: c.yhot.into(),
                rgba: c.cursor_image.iter().flat_map(|p| straight([(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8])).collect(),
            }));
        }
        if self.sent != Some((x, y, serial)) {
            self.sent = Some((x, y, serial));
            out(Captured::Cursor { t, x: x as f32, y: y as f32, serial });
        }
        Ok(())
    }
}

fn find_monitor(all: Vec<Monitor>, name: Option<&str>) -> anyhow::Result<Monitor> {
    match name {
        Some(n) => all.into_iter().find(|m| m.name == n).with_context(|| format!("there is no monitor called {n}")),
        None => {
            let i = all.iter().position(|m| m.primary).unwrap_or(0);
            all.into_iter().nth(i).context("no monitor found")
        }
    }
}

/// Xorg stamps events with the low 32 bits of monotonic milliseconds.
fn server_ns(ms: u32, now: i64) -> i64 {
    let now_ms = now / 1_000_000;
    let age = (now_ms as u32).wrapping_sub(ms) as i32;
    (now_ms - i64::from(age)) * 1_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_time_survives_wraparound() {
        let now_ms = (1i64 << 32) + 5;
        assert_eq!(server_ns(u32::MAX, now_ms * 1_000_000), ((1i64 << 32) - 1) * 1_000_000);
        assert_eq!(server_ns(3, now_ms * 1_000_000), ((1i64 << 32) + 3) * 1_000_000);
    }

    #[test]
    fn areas_overlap() {
        let a = Area { x: 0, y: 0, width: 100, height: 50 };
        let b = Area { x: -10, y: 20, width: 60, height: 100 };
        assert_eq!(b.within(a), Area { x: 0, y: 20, width: 50, height: 30 });
        assert_eq!(Area { x: 200, y: 0, width: 5, height: 5 }.within(a).width, 0);
    }
}

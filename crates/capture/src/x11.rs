//! X11: shared-memory pictures, XFixes cursor, XInput2 raw clicks and keys.

mod keys;

use crate::{Buffers, CaptureBackend, Captured, CursorImage, End, Frame, Size, Ticker, now_ns, straight};
use anyhow::{Context, bail, ensure};
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::Event;
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xinput::{ConnectionExt as _, Device, EventMask as XiMask, XIEventMask};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, EventMask, ImageFormat, KeyButMask, MapState, PropMode, Rectangle, Window,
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
    pub fn within(self, other: Area) -> Area {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = (self.x + self.width as i32).min(other.x + other.width as i32);
        let bottom = (self.y + self.height as i32).min(other.y + other.height as i32);
        Area { x, y, width: (right - x).max(0) as u32, height: (bottom - y).max(0) as u32 }
    }

    pub fn holds(self, x: i32, y: i32) -> bool {
        (self.x..self.x + self.width as i32).contains(&x) && (self.y..self.y + self.height as i32).contains(&y)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    pub name: String,
    pub area: Area,
    /// `area` without docks and panels.
    pub work: Area,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: Window,
    pub title: String,
    /// The app's own name for itself, such as "firefox".
    pub app: String,
    pub pid: Option<u32>,
    /// Exactly what a recording of it would show. `None` while it is minimised
    /// or on another workspace.
    pub area: Option<Area>,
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
    /// C10. Report shortcuts, and also the keys that write nothing.
    keys: Option<bool>,
}

impl X11 {
    pub fn connect(target: Target) -> anyhow::Result<Self> {
        let (conn, root) = open()?;
        conn.composite_query_version(0, 4)?.reply().context("this X server has no Composite extension")?;
        conn.xfixes_query_version(5, 0)?.reply().context("this X server has no XFixes extension")?;
        let shm = conn.shm_query_version()?.reply().context("this X server has no shared memory")?;
        ensure!((shm.major_version, shm.minor_version) >= (1, 2), "this X server is too old: it needs MIT-SHM 1.2");
        Ok(Self { conn: Arc::new(conn), root, target, keys: None })
    }
}

/// The X server that `DISPLAY` or this name says. Programs reach it through a file in
/// `/tmp`, and on Linux also without one. `x11rb` knows only the file, which can be
/// missing: something has cleaned up, or put another one in its place. The window
/// library and nearly all other programs do not notice that.
pub fn connect(display: Option<&str>) -> anyhow::Result<(RustConnection, usize)> {
    x11rb::connect(display).or_else(|e| without_file(display).ok_or(e)).context("cannot reach an X server")
}

fn without_file(display: Option<&str>) -> Option<(RustConnection, usize)> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixStream};
    use x11rb::reexports::x11rb_protocol::{parse_display::{ConnectAddress, parse_display}, xauth::get_auth};
    use x11rb::rust_connection::DefaultStream;
    let d = parse_display(display).ok()?;
    let name = d.connect_instruction().find_map(|a| if let ConnectAddress::Socket(p) = a { Some(p) } else { None })?;
    let stream = UnixStream::connect_addr(&SocketAddr::from_abstract_name(name).ok()?).ok()?;
    let (stream, (family, address)) = DefaultStream::from_unix_stream(stream).ok()?;
    let (kind, key) = get_auth(family, &address, d.display).ok().flatten().unwrap_or_default();
    let screen = usize::from(d.screen);
    Some((RustConnection::connect_to_stream_with_auth_info(stream, screen, kind, key).ok()?, screen))
}

fn open() -> anyhow::Result<(RustConnection, Window)> {
    let (conn, screen) = connect(None)?;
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
            let area = Area { x: m.x.into(), y: m.y.into(), width: m.width.into(), height: m.height.into() };
            found.push(Monitor { name: String::from_utf8_lossy(&name).into_owned(), area, work: area, primary: m.primary });
        }
    }
    if found.is_empty() {
        let g = conn.get_geometry(root)?.reply()?;
        let area = Area { x: 0, y: 0, width: g.width.into(), height: g.height.into() };
        found.push(Monitor { name: "Screen".into(), area, work: area, primary: true });
    }
    let desktop = numbers(conn, root, "_NET_CURRENT_DESKTOP")?.first().copied().unwrap_or(0) as usize;
    let areas = |v: Vec<u32>| v.as_chunks::<4>().0.iter().map(|a| Area { x: a[0] as i32, y: a[1] as i32, width: a[2], height: a[3] }).collect();
    // GNOME says it for each screen. Others give one area around all screens.
    let each: Vec<Area> = areas(numbers(conn, root, &format!("_GTK_WORKAREAS_D{desktop}"))?);
    let all: Vec<Area> = areas(numbers(conn, root, "_NET_WORKAREA")?);
    for m in &mut found {
        m.work = free_part(m.area, &each, all.get(desktop).or(all.first()).copied());
    }
    Ok(found)
}

/// U10. The width, the height and the pictures a second of every active screen. 0
/// pictures if nobody knows.
pub fn sizes() -> anyhow::Result<Vec<(u32, u32, f64)>> {
    let (conn, root) = open()?;
    let all = conn.randr_get_screen_resources_current(root)?.reply()?;
    let mut found = vec![];
    for c in all.crtcs {
        let i = conn.randr_get_crtc_info(c, 0)?.reply()?;
        if i.width == 0 || i.height == 0 || i.outputs.is_empty() {
            continue;
        }
        let mode = all.modes.iter().find(|m| m.id == i.mode);
        let hz = mode.map_or(0.0, |m| f64::from(m.dot_clock) / (f64::from(m.htotal) * f64::from(m.vtotal)).max(1.0));
        found.push((i.width.into(), i.height.into(), hz));
    }
    Ok(found)
}

/// How many active outputs the X server lists before the one that shows this
/// place. The window library counts screens in the same way.
pub fn output_index(area: Area) -> Option<usize> {
    let ask = || -> anyhow::Result<Option<usize>> {
        let (conn, root) = open()?;
        let mut n = 0;
        for c in conn.randr_get_screen_resources_current(root)?.reply()?.crtcs {
            let i = conn.randr_get_crtc_info(c, 0)?.reply()?;
            if i.width == 0 || i.height == 0 || i.outputs.is_empty() {
                continue;
            }
            if (i32::from(i.x), i32::from(i.y), u32::from(i.width), u32::from(i.height)) == (area.x, area.y, area.width, area.height) {
                return Ok(Some(n));
            }
            n += 1;
        }
        Ok(None)
    };
    ask().ok().flatten()
}

/// The part of a screen that docks and panels leave free.
fn free_part(screen: Area, each: &[Area], all: Option<Area>) -> Area {
    let size = |a: &Area| u64::from(a.width) * u64::from(a.height);
    let best = each.iter().map(|w| screen.within(*w)).max_by_key(size).filter(|w| size(w) > 0);
    let best = best.or(all.map(|a| screen.within(a)));
    // Nonsense from an old window manager must not hide the bar.
    best.filter(|w| w.width >= screen.width / 2 && w.height >= screen.height / 2).unwrap_or(screen)
}

/// A property that holds numbers. Empty when it is not there.
fn numbers(conn: &RustConnection, w: Window, name: &str) -> anyhow::Result<Vec<u32>> {
    let r = conn.get_property(false, w, atom(conn, name)?, AtomEnum::ANY, 0, 4096)?.reply();
    Ok(r.ok().and_then(|r| r.value32().map(Iterator::collect)).unwrap_or_default())
}

/// Open windows, the front one first.
pub fn windows() -> anyhow::Result<Vec<WindowInfo>> {
    let (conn, root) = open()?;
    let mut ids = numbers(&conn, root, "_NET_CLIENT_LIST_STACKING")?;
    if ids.is_empty() {
        ids = numbers(&conn, root, "_NET_CLIENT_LIST")?;
    }
    let desktop = numbers(&conn, root, "_NET_CURRENT_DESKTOP")?.first().copied();
    let (name, utf8) = (atom(&conn, "_NET_WM_NAME")?, atom(&conn, "UTF8_STRING")?);
    let (hidden, dock, wallpaper) = (atom(&conn, "_NET_WM_STATE_HIDDEN")?, atom(&conn, "_NET_WM_WINDOW_TYPE_DOCK")?, atom(&conn, "_NET_WM_WINDOW_TYPE_DESKTOP")?);
    let mut out = vec![];
    for id in ids.into_iter().rev() {
        // Windows can close while we ask about them.
        let text = |property: u32, kind: u32| -> Option<String> {
            let r = conn.get_property(false, id, property, kind, 0, 1024).ok()?.reply().ok()?;
            (!r.value.is_empty()).then(|| String::from_utf8_lossy(&r.value).into_owned())
        };
        let Some(title) = text(name, utf8).or_else(|| text(AtomEnum::WM_NAME.into(), AtomEnum::ANY.into())) else { continue };
        let kind = numbers(&conn, id, "_NET_WM_WINDOW_TYPE")?;
        if kind.contains(&dock) || kind.contains(&wallpaper) {
            continue;
        }
        // Two names, each with a zero at its end. The second is the app's.
        let class = text(AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into()).unwrap_or_default();
        let app = class.split('\0').rfind(|c| !c.is_empty()).unwrap_or_default().to_owned();
        let elsewhere = numbers(&conn, id, "_NET_WM_DESKTOP")?.first().is_some_and(|d| *d != u32::MAX && Some(*d) != desktop);
        let away = elsewhere || numbers(&conn, id, "_NET_WM_STATE")?.contains(&hidden);
        let area = if away { None } else { outermost(&conn, root, id).and_then(|o| place(&conn, root, id, o)).ok().flatten().map(|p| p.1) };
        out.push(WindowInfo { id, title, app, pid: numbers(&conn, id, "_NET_WM_PID")?.first().copied(), area });
    }
    Ok(out)
}

/// Whether something draws see-through windows. Without it, they are black.
pub fn has_compositor() -> bool {
    let ask = || -> anyhow::Result<bool> {
        let (conn, screen) = connect(None)?;
        Ok(conn.get_selection_owner(atom(&conn, &format!("_NET_WM_CM_S{screen}"))?)?.reply()?.owner != 0)
    };
    ask().unwrap_or(false)
}

/// Gives our own window another outline than its rectangle.
pub struct Outline {
    conn: Arc<RustConnection>,
    root: Window,
    window: Window,
}

impl Outline {
    pub fn new(window: Window) -> anyhow::Result<Self> {
        let (conn, screen) = connect(None)?;
        Ok(Self { root: conn.setup().roots[screen].root, conn: Arc::new(conn), window })
    }

    /// Only these parts take clicks. `cut` also removes the rest from view.
    /// In pixels of the window.
    pub fn set(&self, parts: &[Area], cut: bool) -> anyhow::Result<()> {
        use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
        let parts: Vec<Rectangle> = parts.iter().map(|a| Rectangle { x: a.x as i16, y: a.y as i16, width: a.width as u16, height: a.height as u16 }).collect();
        for kind in [Some(SK::INPUT), cut.then_some(SK::BOUNDING)].into_iter().flatten() {
            self.conn.shape_rectangles(SO::SET, kind, ClipOrdering::UNSORTED, self.window, 0, 0, &parts)?;
        }
        self.conn.flush()?;
        Ok(())
    }

    /// Where the pointer is, in pixels of the window.
    pub fn pointer(&self) -> Option<(i32, i32)> {
        let p = self.conn.query_pointer(self.window).ok()?.reply().ok()?;
        Some((p.win_x.into(), p.win_y.into()))
    }

    /// Where the pointer is, in pixels of all screens together.
    pub fn pointer_on_screen(&self) -> Option<(i32, i32)> {
        let p = self.conn.query_pointer(self.window).ok()?.reply().ok()?;
        Some((p.root_x.into(), p.root_y.into()))
    }

    /// Hears each press of a pointer button on the screens, or stops doing so.
    pub fn hear_presses(&self, on: bool) -> anyhow::Result<()> {
        let mask = if on { XIEventMask::RAW_BUTTON_PRESS } else { XIEventMask::default() };
        self.conn.xinput_xi_query_version(2, 2)?.reply()?;
        self.conn.xinput_xi_select_events(self.root, &[XiMask { deviceid: Device::ALL_MASTER.into(), mask: vec![mask] }])?.check()?;
        self.pressed();
        Ok(())
    }

    /// Whether there was one since the last time.
    pub fn pressed(&self) -> bool {
        let mut any = false;
        while let Ok(Some(event)) = self.conn.poll_for_event() {
            // Buttons 4 to 7 are scrolling.
            any |= matches!(event, Event::XinputRawButtonPress(e) if !(4..=7).contains(&e.detail));
        }
        any
    }

    /// Moves the window with the pointer until the first button goes up, without
    /// waiting for new pictures. `corner` says where the window belongs when the
    /// pointer is at a place on the screen.
    pub fn follow(&self, corner: impl Fn(i32, i32) -> Option<(i32, i32)> + Send + 'static) {
        let (conn, window) = (self.conn.clone(), self.window);
        std::thread::spawn(move || -> anyhow::Result<()> {
            let mut last = None;
            loop {
                let p = conn.query_pointer(window)?.reply()?;
                if !p.mask.contains(KeyButMask::BUTTON1) {
                    return Ok(());
                }
                let at = corner(p.root_x.into(), p.root_y.into());
                if at != last
                    && let Some((x, y)) = at
                {
                    conn.configure_window(window, &ConfigureWindowAux::new().x(x).y(y))?.ignore_error();
                    conn.flush()?;
                    last = at;
                }
                std::thread::sleep(Duration::from_millis(6));
            }
        });
    }

    /// How much of the window is only shadow. Desktops that know this keep the
    /// rest on the screen, instead of the whole window. In pixels.
    pub fn margins(&self, sides: u32, top: u32, bottom: u32) -> anyhow::Result<()> {
        use x11rb::wrapper::ConnectionExt as _;
        let name = atom(&self.conn, "_GTK_FRAME_EXTENTS")?;
        self.conn.change_property32(PropMode::REPLACE, self.window, name, AtomEnum::CARDINAL, &[sides, sides, top, bottom])?;
        self.conn.flush()?;
        Ok(())
    }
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

/// The outermost window around `client`, which holds its title bar.
fn outermost(conn: &RustConnection, root: Window, client: Window) -> anyhow::Result<Window> {
    let mut outer = client;
    loop {
        let tree = conn.query_tree(outer)?.reply().context("this window is no longer open")?;
        if tree.parent == root || tree.parent == 0 {
            return Ok(outer);
        }
        outer = tree.parent;
    }
}

/// Where a window is: all of it, and the part without shadows and invisible
/// borders. `None` while it is not shown.
fn place(conn: &RustConnection, root: Window, client: Window, outer: Window) -> anyhow::Result<Option<(Area, Area)>> {
    if conn.get_window_attributes(outer)?.reply()?.map_state != MapState::VIEWABLE {
        return Ok(None);
    }
    let g = conn.get_geometry(outer)?.reply()?;
    let border = i32::from(g.border_width);
    // A window's picture includes its border.
    let whole = Area {
        x: g.x.into(),
        y: g.y.into(),
        width: u32::from(g.width) + 2 * border as u32,
        height: u32::from(g.height) + 2 * border as u32,
    };
    let c = conn.get_geometry(client)?.reply()?;
    let at = conn.translate_coordinates(client, root, 0, 0)?.reply()?;
    let extents = |name: &str| -> anyhow::Result<Option<[i32; 4]>> {
        let r = conn.get_property(false, client, atom(conn, name)?, AtomEnum::CARDINAL, 0, 4)?.reply()?;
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
    Ok(Some((whole, visible)))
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
        let outer = outermost(conn, root, self.client)?;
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
        let Some((whole, visible)) = place(conn, root, self.client, self.outer)? else { return Ok(()) };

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

    fn hear_keys(&mut self, alone: bool) -> bool {
        self.keys = Some(alone);
        self.has_clicks()
    }

    fn run(&mut self, out: &mut dyn FnMut(Captured), stop: &AtomicBool) -> anyhow::Result<End> {
        let (conn, root) = (self.conn.clone(), self.root);
        let mut keyboard = None;
        if self.has_clicks() {
            let mut wanted = XIEventMask::RAW_BUTTON_PRESS;
            if let Some(alone) = self.keys {
                keyboard = Some(keys::Keyboard::new(&conn, alone)?);
                wanted = wanted | XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE;
            }
            let mask = XiMask { deviceid: Device::ALL_MASTER.into(), mask: vec![wanted] };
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
                if let Some(k) = &mut keyboard
                    && let Some((time, keys)) = k.follow(&conn, root, &event)?
                {
                    out(Captured::Keys { t: server_ns(time, now_ns()), keys });
                }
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
            if let Some(k) = &mut keyboard {
                k.check(&conn)?;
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
    fn r9_the_bar_stays_clear_of_docks() {
        let area = |x, y, width, height| Area { x, y, width, height };
        let (left, right) = (area(0, 0, 1920, 1080), area(1920, 0, 2560, 1440));
        // GNOME names a free part for each screen.
        let each = [area(0, 27, 1920, 1015), area(1920, 0, 2560, 1440)];
        assert_eq!(free_part(left, &each, None), each[0]);
        assert_eq!(free_part(right, &each, None), right);
        // One area around both: only the outer edges are known.
        assert_eq!(free_part(left, &[], Some(area(0, 30, 4480, 1410))), area(0, 30, 1920, 1050));
        assert_eq!(free_part(left, &[], None), left);
        assert_eq!(free_part(left, &[], Some(area(0, 0, 0, 0))), left);
    }

    #[test]
    fn areas_overlap() {
        let a = Area { x: 0, y: 0, width: 100, height: 50 };
        let b = Area { x: -10, y: 20, width: 60, height: 100 };
        assert_eq!(b.within(a), Area { x: 0, y: 20, width: 50, height: 30 });
        assert_eq!(Area { x: 200, y: 0, width: 5, height: 5 }.within(a).width, 0);
    }
}

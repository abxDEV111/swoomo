//! Wayland: pictures and cursor from the ScreenCast portal, through PipeWire.
//! Clicks come from the `swoomo-input` helper, and shortcuts from `swoomo-keys`,
//! if they may read them.

mod clicks;
mod keys;
mod pointer;

use crate::frame::Buffers;
use crate::{CaptureBackend, Captured, CursorImage, End, Size, now_ns};
use anyhow::{Context, anyhow, bail};
use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::{PersistMode, ResponseError, Session};
use clicks::Clicks;
use keys::Keys;
use pointer::{Found, Pointer};
pub use keys::{ALLOWED, may_hear_keys};
use std::ffi::{c_char, c_int, c_void};
use std::os::fd::{IntoRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// GNOME 42 gives no time with its pictures. They arrive this long after the
/// app drew them, measured with `spikes/capture-check.sh`.
const GNOME_42_DELAY_NS: i64 = 23_000_000;
const BUFFERS: usize = 10;

#[repr(C)]
struct CapFrame {
    time_ns: i64,
    pts_ns: i64,
    pixels: *const u8,
    width: u32,
    height: u32,
    stride: u32,
    swap_red_blue: i32,
    cursor: i32,
    x: i32,
    y: i32,
    hot_x: i32,
    hot_y: i32,
    bitmap: *const u8,
    bmp_w: u32,
    bmp_h: u32,
    bmp_stride: u32,
    bmp_rgba: i32,
}

unsafe extern "C" {
    fn swoomo_pw_load() -> c_int;
    fn swoomo_cap_run(
        fd: c_int,
        node: u32,
        cb: extern "C" fn(*mut c_void, *const CapFrame) -> c_int,
        user: *mut c_void,
        error: *mut c_char,
        error_len: usize,
    ) -> c_int;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Screen,
    Window,
}

#[derive(Debug, Clone)]
pub struct Choice {
    pub kind: Kind,
    /// Show the desktop's picker even if an earlier choice was remembered.
    pub ask: bool,
    /// Folder that remembers the choice between recordings.
    pub memory: PathBuf,
}

/// The user closed the desktop's picker.
#[derive(Debug)]
pub struct NotChosen;

impl std::fmt::Display for NotChosen {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("nothing was chosen to record")
    }
}

impl std::error::Error for NotChosen {}

pub struct Portal {
    /// Keeps the D-Bus connection served.
    _runtime: tokio::runtime::Runtime,
    _session: Session<Screencast>,
    source: Option<(OwnedFd, u32)>,
    clicks: Option<Clicks>,
    keys: Option<Keys>,
    says: Says,
}

/// C1. How a desktop says where the pointer is.
enum Says {
    /// Beside each picture: GNOME and KDE.
    Portal,
    /// With a protocol of its own: new versions of Sway and Hyprland.
    Itself(Pointer),
    /// Not at all. It is a part of the pictures.
    Nothing,
}

impl Portal {
    /// Asks the desktop for a source. Blocks while the user chooses.
    pub fn connect(choice: &Choice) -> anyhow::Result<Self> {
        // SAFETY: loads a library once, on this thread, before any other use.
        match unsafe { swoomo_pw_load() } {
            0 => {}
            -1 => bail!("recording on Wayland needs PipeWire, which is not installed"),
            _ => bail!("the installed PipeWire is too old for recording"),
        }
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build()?;
        let shared = match runtime.block_on(negotiate(choice, true))? {
            None => runtime.block_on(negotiate(choice, false))?,
            some => some,
        };
        let (session, fd, node, says) = shared.context("no source was chosen")?;
        // Without a pointer, nobody knows where a click was.
        let clicks = if matches!(says, Says::Nothing) { None } else { Clicks::start() };
        Ok(Self { _runtime: runtime, _session: session, source: Some((fd, node)), clicks, keys: None, says })
    }
}

type Shared = (Session<Screencast>, OwnedFd, u32, Says);

/// `first`: may leave the pointer out of the pictures and follow it itself. If that
/// then fails, there is nothing, and a second try takes it into the pictures. The
/// desktop remembers the choice, so most do not ask again.
async fn negotiate(choice: &Choice, first: bool) -> anyhow::Result<Option<Shared>> {
    let proxy = Screencast::new().await.context("this desktop has no screen recording portal")?;
    let modes = proxy.available_cursor_modes().await?;
    let fake = std::env::var("SWOOMO_FAKE_POINTER").unwrap_or_default();
    let itself = || first && choice.kind == Kind::Screen && fake != "none" && pointer::is_told();
    let mode = if modes.contains(CursorMode::METADATA) {
        CursorMode::METADATA
    } else if modes.contains(CursorMode::HIDDEN) && itself() {
        CursorMode::HIDDEN
    } else if modes.contains(CursorMode::EMBEDDED) {
        CursorMode::EMBEDDED
    } else {
        bail!("this desktop cannot record the pointer");
    };
    let (kind, name) = match choice.kind {
        Kind::Screen => (SourceType::MONITOR, "screen-token"),
        Kind::Window => (SourceType::WINDOW, "window-token"),
    };
    let file = choice.memory.join(name);
    let token = if choice.ask && first { None } else { std::fs::read_to_string(&file).ok() };
    let session = proxy.create_session(Default::default()).await?;
    let options = SelectSourcesOptions::default()
        .set_cursor_mode(mode)
        .set_sources(kind)
        .set_multiple(false)
        .set_restore_token(token.as_deref())
        .set_persist_mode(PersistMode::ExplicitlyRevoked);
    proxy.select_sources(&session, options).await?;
    let reply = proxy.start(&session, None, Default::default()).await?.response();
    let reply = reply.map_err(|e| match e {
        ashpd::Error::Response(ResponseError::Cancelled) => anyhow::Error::new(NotChosen),
        e => anyhow!("the desktop did not share a source ({e})"),
    })?;
    // Each token works once, so keep the new one.
    if let Some(t) = reply.restore_token() {
        let _ = std::fs::create_dir_all(&choice.memory);
        let _ = std::fs::write(&file, t);
    }
    let stream = reply.streams().first().context("no source was chosen")?;
    let node = stream.pipe_wire_node_id();
    let says = match mode {
        CursorMode::METADATA => Says::Portal,
        CursorMode::HIDDEN => match Pointer::start(stream.mapping_id(), stream.position()) {
            Ok(p) if fake != "lost" => Says::Itself(p),
            _ => {
                let _ = session.close().await;
                return Ok(None);
            }
        },
        _ => Says::Nothing,
    };
    let fd = proxy.open_pipe_wire_remote(&session, Default::default()).await?;
    Ok(Some((session, fd, node, says)))
}

struct Out<'a> {
    out: &'a mut dyn FnMut(Captured),
    stop: &'a AtomicBool,
    clicks: Option<&'a mut Clicks>,
    keys: Option<&'a mut Keys>,
    pointer: Option<&'a Pointer>,
    buffers: Option<(usize, Buffers<Vec<u8>>)>,
    size: Size,
    serial: u64,
    sent: Option<(i32, i32, u64)>,
    hidden: bool,
}

extern "C" fn on_frame(user: *mut c_void, f: *const CapFrame) -> c_int {
    // SAFETY: `user` is the `Out` passed to `swoomo_cap_run`, used only on its
    // thread. `f` and its pointers are valid during this call; the C side
    // checked every size.
    let (o, f) = unsafe { (&mut *user.cast::<Out>(), f.as_ref()) };
    if let Some(f) = f {
        o.take(f);
    }
    // Before the clicks, which happen where the pointer is.
    for found in o.pointer.map(Pointer::take).unwrap_or_default() {
        match found {
            Found::At { t, x, y } => o.place(t, x, y),
            Found::Gone { t } => o.gone(t),
            Found::Image(i) => o.image(i.width, i.height, i.hot, i.rgba),
        }
    }
    if let Some(c) = &mut o.clicks {
        for (t, button) in c.take() {
            (o.out)(Captured::Click { t, button });
        }
    }
    if let Some(k) = &mut o.keys {
        for (t, keys) in k.take() {
            (o.out)(Captured::Keys { t, keys });
        }
    }
    o.stop.load(Relaxed).into()
}

/// When the app drew this picture.
fn drawn_at(arrived: i64, pts: i64) -> i64 {
    // Newer desktops say when. The time may lie slightly ahead.
    if (0..200_000_000).contains(&(arrived - pts)) { pts } else { arrived - GNOME_42_DELAY_NS }
}

impl Out<'_> {
    fn take(&mut self, f: &CapFrame) {
        let t = drawn_at(f.time_ns, f.pts_ns);
        if !f.pixels.is_null() && self.size.accept((f.width, f.height), now_ns()) {
            self.picture(f, t);
        }
        match f.cursor {
            1 => self.cursor(f, t),
            -1 => self.gone(t),
            _ => {}
        }
    }

    fn gone(&mut self, t: i64) {
        self.sent = None;
        if !std::mem::replace(&mut self.hidden, true) {
            (self.out)(Captured::CursorHidden { t });
        }
    }

    fn picture(&mut self, f: &CapFrame, t: i64) {
        let (row, height, stride) = (f.width as usize * 4, f.height as usize, f.stride as usize);
        let len = row * height;
        if self.buffers.as_ref().is_none_or(|(size, _)| *size < len) {
            self.buffers = Some((len, Buffers::new((0..BUFFERS).map(|_| vec![0; len]))));
        }
        let Some((_, pool)) = &self.buffers else { return };
        let Some(mut b) = pool.take() else {
            (self.out)(Captured::Dropped { t });
            return;
        };
        // SAFETY: see `on_frame`. The last row may end without padding.
        let pixels = unsafe { std::slice::from_raw_parts(f.pixels, stride * (height - 1) + row) };
        if stride == row {
            b[..len].copy_from_slice(pixels);
        } else {
            for (to, from) in b.chunks_exact_mut(row).zip(pixels.chunks(stride)) {
                to.copy_from_slice(&from[..row]);
            }
        }
        if f.swap_red_blue != 0 {
            b[..len].as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
        }
        (self.out)(Captured::Frame(pool.lend(b, t, f.width, f.height, row)));
    }

    fn cursor(&mut self, f: &CapFrame, t: i64) {
        if !f.bitmap.is_null() && f.bmp_w > 0 && f.bmp_h > 0 {
            let (row, stride) = (f.bmp_w as usize * 4, f.bmp_stride as usize);
            // SAFETY: see `on_frame`.
            let raw = unsafe { std::slice::from_raw_parts(f.bitmap, stride * f.bmp_h as usize) };
            let mut rgba: Vec<u8> = raw.chunks_exact(stride).flat_map(|r| &r[..row]).copied().collect();
            for p in rgba.as_chunks_mut::<4>().0 {
                if f.bmp_rgba == 0 {
                    p.swap(0, 2);
                }
                *p = crate::straight(*p);
            }
            self.image(f.bmp_w, f.bmp_h, (f.hot_x, f.hot_y), rgba);
        }
        self.place(t, f.x, f.y);
    }

    fn image(&mut self, width: u32, height: u32, (hot_x, hot_y): (i32, i32), rgba: Vec<u8>) {
        self.serial += 1;
        (self.out)(Captured::CursorImage(CursorImage { serial: self.serial, width, height, hot_x, hot_y, rgba }));
    }

    fn place(&mut self, t: i64, x: i32, y: i32) {
        self.hidden = false;
        if self.sent != Some((x, y, self.serial)) {
            self.sent = Some((x, y, self.serial));
            (self.out)(Captured::Cursor { t, x: x as f32, y: y as f32, serial: self.serial });
        }
    }
}

impl CaptureBackend for Portal {
    fn has_clicks(&self) -> bool {
        self.clicks.is_some()
    }

    fn has_pointer(&self) -> bool {
        !matches!(self.says, Says::Nothing)
    }

    fn hear_keys(&mut self, alone: bool) -> bool {
        self.keys = Keys::start(alone);
        self.keys.is_some()
    }

    fn run(&mut self, out: &mut dyn FnMut(Captured), stop: &AtomicBool) -> anyhow::Result<End> {
        let (fd, node) = self.source.take().context("this source was already recorded")?;
        let mut o = Out {
            out,
            stop,
            clicks: self.clicks.as_mut(),
            keys: self.keys.as_mut(),
            pointer: if let Says::Itself(p) = &self.says { Some(p) } else { None },
            buffers: None,
            size: Size::default(),
            serial: 0,
            sent: None,
            hidden: false,
        };
        let mut error = [0u8; 256];
        // SAFETY: the C side owns the fd, and `o` outlives this blocking call.
        let r = unsafe {
            swoomo_cap_run(fd.into_raw_fd(), node, on_frame, (&raw mut o).cast(), error.as_mut_ptr().cast(), error.len())
        };
        match r {
            0 => Ok(End::Stopped),
            1 => Ok(End::SourceGone),
            _ => {
                let text = error.split(|b| *b == 0).next().unwrap_or_default();
                bail!("{}", String::from_utf8_lossy(text))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_time_uses_the_desktops_clock_when_it_has_one() {
        let now = 50_000_000_000;
        assert_eq!(drawn_at(now, now - 9_000_000), now - 9_000_000);
        for useless in [0, now - 5_000_000_000, now + 30_000_000, -1] {
            assert_eq!(drawn_at(now, useless), now - GNOME_42_DELAY_NS);
        }
    }
}

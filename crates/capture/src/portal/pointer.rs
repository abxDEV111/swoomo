//! C1. Where the pointer is on desktops whose portal cannot say it, such as Sway and
//! Hyprland. New versions of them have a protocol of its own for that,
//! `ext-image-copy-capture`: it tells the place, and gives the pointer's picture. The
//! portal then leaves the pointer out of its pictures.

use crate::{now_ns, straight};
use anyhow::Context;
use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer::WlBuffer, wl_output, wl_pointer::WlPointer, wl_registry, wl_seat, wl_shm, wl_shm_pool::WlShmPool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_cursor_session_v1::{self as cursor, ExtImageCopyCaptureCursorSessionV1};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1, FailureReason};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::{self as place, ZxdgOutputV1};

/// The largest pointer that is taken.
const MOST: u32 = 1024;

pub enum Found {
    At { t: i64, x: i32, y: i32 },
    Gone { t: i64 },
    Image(Image),
}

#[derive(PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub hot: (i32, i32),
    /// Straight alpha.
    pub rgba: Vec<u8>,
}

pub struct Pointer {
    found: Receiver<Found>,
    stop: Arc<AtomicBool>,
}

/// Whether this desktop can tell where the pointer is.
pub fn is_told() -> bool {
    Ears::open(None).is_ok()
}

struct Screen {
    output: wl_output::WlOutput,
    name: String,
    /// Its corner, among all screens.
    at: Option<(i32, i32)>,
}

impl Pointer {
    /// Follows the pointer on the screen that has this name or lies at this place.
    /// Hyprland's portal says the name, and Sway's only the place. If neither fits
    /// exactly one, there must be only one.
    pub fn start(name: Option<&str>, at: Option<(i32, i32)>) -> anyhow::Result<Self> {
        let (tx, found) = channel();
        let (conn, globals, mut queue, mut ears) = Ears::open(Some(tx))?;
        let only = |fits: &dyn Fn(&Screen) -> bool| {
            let mut all = ears.outputs.iter().filter(|s| fits(s));
            all.next().filter(|_| all.next().is_none())
        };
        let output = only(&|s| name == Some(&s.name)).or_else(|| only(&|s| name.is_none() && at.is_some() && at == s.at)).or_else(|| only(&|_| true));
        let output = output.context("it is not known which screen is recorded")?.output.clone();
        ears.follow(&globals, &queue.handle(), &output)?;
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        std::thread::Builder::new().name("pointer".into()).spawn(move || {
            while !done.load(Relaxed) && !ears.ended && ears.wait(&conn, &mut queue).is_ok() {}
        })?;
        Ok(Self { found, stop })
    }

    pub fn take(&self) -> Vec<Found> {
        self.found.try_iter().collect()
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// What the desktop has said so far.
#[derive(Default)]
struct Ears {
    out: Option<Sender<Found>>,
    outputs: Vec<Screen>,
    has_pointer: bool,
    shm: Option<wl_shm::WlShm>,
    session: Option<ExtImageCopyCaptureSessionV1>,
    /// The next picture of the pointer, as the desktop wants it.
    size: (u32, u32),
    format: Option<wl_shm::Format>,
    sheet: Option<Sheet>,
    waits: bool,
    hot: (i32, i32),
    last: Option<Image>,
    ended: bool,
}

/// Memory that the desktop draws into.
struct Sheet {
    file: File,
    buffer: WlBuffer,
    size: (u32, u32),
    format: wl_shm::Format,
}

type Opened = (Connection, GlobalList, EventQueue<Ears>, Ears);

impl Ears {
    fn open(out: Option<Sender<Found>>) -> anyhow::Result<Opened> {
        let conn = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Self>(&conn)?;
        let q = queue.handle();
        let mut ears = Self { out, ..Default::default() };
        // Both must be there, before anything else counts.
        globals.bind::<ExtImageCopyCaptureManagerV1, _, _>(&q, 1..=1, ())?.destroy();
        globals.bind::<ExtOutputImageCaptureSourceManagerV1, _, _>(&q, 1..=1, ())?.destroy();
        let named: Vec<_> = globals.contents().with_list(|l| l.iter().filter(|g| g.interface == wl_output::WlOutput::interface().name).map(|g| (g.name, g.version)).collect());
        for (name, version) in named {
            // Only the fourth version says a name.
            let output = globals.registry().bind::<wl_output::WlOutput, _, _>(name, version.min(4), &q, ());
            ears.outputs.push(Screen { output, name: String::new(), at: None });
        }
        // The screens themselves all say 0, 0 on Sway.
        if let Ok(places) = globals.bind::<ZxdgOutputManagerV1, _, _>(&q, 1..=3, ()) {
            for s in &ears.outputs {
                places.get_xdg_output(&s.output, &q, s.output.clone());
            }
        }
        let _: wl_seat::WlSeat = globals.bind(&q, 1..=1, ())?;
        ears.shm = Some(globals.bind(&q, 1..=1, ())?);
        queue.roundtrip(&mut ears)?;
        anyhow::ensure!(ears.has_pointer, "there is no mouse");
        Ok((conn, globals, queue, ears))
    }

    fn follow(&mut self, globals: &GlobalList, q: &QueueHandle<Self>, output: &wl_output::WlOutput) -> anyhow::Result<()> {
        let copies: ExtImageCopyCaptureManagerV1 = globals.bind(q, 1..=1, ())?;
        let sources: ExtOutputImageCaptureSourceManagerV1 = globals.bind(q, 1..=1, ())?;
        let seat: wl_seat::WlSeat = globals.bind(q, 1..=1, ())?;
        let source = sources.create_source(output, q, ());
        let pointer = copies.create_pointer_cursor_session(&source, &seat.get_pointer(q, ()), q, ());
        self.session = Some(pointer.get_capture_session(q, ()));
        Ok(())
    }

    /// Up to a tenth of a second.
    fn wait(&mut self, conn: &Connection, queue: &mut EventQueue<Self>) -> anyhow::Result<()> {
        queue.dispatch_pending(self)?;
        conn.flush()?;
        if let Some(guard) = conn.prepare_read() {
            let fd = guard.connection_fd();
            let mut one = [rustix::event::PollFd::new(&fd, rustix::event::PollFlags::IN)];
            let tenth = Duration::from_millis(100).try_into()?;
            if rustix::event::poll(&mut one, Some(&tenth))? > 0 {
                guard.read()?;
            }
        }
        queue.dispatch_pending(self)?;
        Ok(())
    }

    fn say(&mut self, f: Found) {
        self.ended |= self.out.as_ref().is_some_and(|o| o.send(f).is_err());
    }

    /// Asks for the next picture of the pointer. It comes when it has changed.
    fn ask(&mut self, q: &QueueHandle<Self>) {
        let (Some(shm), Some(session), Some(format), (w, h)) = (&self.shm, &self.session, self.format, self.size) else { return };
        if self.waits || w == 0 || h == 0 || w > MOST || h > MOST {
            return;
        }
        if self.sheet.as_ref().is_none_or(|s| s.size != self.size || s.format != format) {
            let made = || -> anyhow::Result<Sheet> {
                let file = File::from(rustix::fs::memfd_create("swoomo-pointer", rustix::fs::MemfdFlags::CLOEXEC)?);
                file.set_len(u64::from(w * h * 4))?;
                let pool = shm.create_pool(file.as_fd(), (w * h * 4) as i32, q, ());
                let buffer = pool.create_buffer(0, w as i32, h as i32, w as i32 * 4, format, q, ());
                pool.destroy();
                Ok(Sheet { file, buffer, size: (w, h), format })
            };
            let Ok(new) = made() else { return };
            if let Some(old) = self.sheet.replace(new) {
                old.buffer.destroy();
            }
        }
        let Some(sheet) = &self.sheet else { return };
        let frame = session.create_frame(q, ());
        frame.attach_buffer(&sheet.buffer);
        frame.damage_buffer(0, 0, w as i32, h as i32);
        frame.capture();
        self.waits = true;
    }

    fn picture(&mut self) {
        let Some(s) = &self.sheet else { return };
        let mut rgba = vec![0; (s.size.0 * s.size.1 * 4) as usize];
        if s.file.read_exact_at(&mut rgba, 0).is_err() {
            return;
        }
        for p in rgba.as_chunks_mut::<4>().0 {
            if s.format == wl_shm::Format::Argb8888 {
                p.swap(0, 2);
            }
            *p = straight(*p);
        }
        let new = Image { width: s.size.0, height: s.size.1, hot: self.hot, rgba };
        if self.last.as_ref() != Some(&new) {
            self.say(Found::Image(Image { rgba: new.rgba.clone(), ..new }));
            self.last = Some(new);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Ears {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_output::WlOutput, ()> for Ears {
    fn event(me: &mut Self, output: &wl_output::WlOutput, e: wl_output::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        if let (wl_output::Event::Name { name }, Some(s)) = (e, me.outputs.iter_mut().find(|s| s.output == *output)) {
            s.name = name;
        }
    }
}

impl Dispatch<ZxdgOutputV1, wl_output::WlOutput> for Ears {
    fn event(me: &mut Self, _: &ZxdgOutputV1, e: place::Event, output: &wl_output::WlOutput, _: &Connection, _: &QueueHandle<Self>) {
        if let (place::Event::LogicalPosition { x, y }, Some(s)) = (e, me.outputs.iter_mut().find(|s| s.output == *output)) {
            s.at = Some((x, y));
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Ears {
    fn event(me: &mut Self, _: &wl_seat::WlSeat, e: wl_seat::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = e {
            me.has_pointer = c.contains(wl_seat::Capability::Pointer);
        }
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, ()> for Ears {
    fn event(me: &mut Self, _: &ExtImageCopyCaptureCursorSessionV1, e: cursor::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            cursor::Event::Position { x, y } => me.say(Found::At { t: now_ns(), x, y }),
            cursor::Event::Leave => me.say(Found::Gone { t: now_ns() }),
            cursor::Event::Hotspot { x, y } => me.hot = (x, y),
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Ears {
    fn event(me: &mut Self, _: &ExtImageCopyCaptureSessionV1, e: session::Event, (): &(), _: &Connection, q: &QueueHandle<Self>) {
        match e {
            session::Event::BufferSize { width, height } => (me.size, me.format) = ((width, height), None),
            session::Event::ShmFormat { format: WEnum::Value(f @ (wl_shm::Format::Argb8888 | wl_shm::Format::Abgr8888)) } if me.format.is_none() => me.format = Some(f),
            session::Event::Done => me.ask(q),
            session::Event::Stopped => me.session = None,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for Ears {
    fn event(me: &mut Self, f: &ExtImageCopyCaptureFrameV1, e: frame::Event, (): &(), _: &Connection, q: &QueueHandle<Self>) {
        match e {
            frame::Event::Ready => me.picture(),
            // The desktop then says the new size, and that asks again.
            frame::Event::Failed { reason: WEnum::Value(FailureReason::BufferConstraints) } => {
                (me.waits, me.sheet) = (false, None);
                return f.destroy();
            }
            frame::Event::Failed { .. } => {
                me.waits = false;
                return f.destroy();
            }
            _ => return,
        }
        f.destroy();
        me.waits = false;
        me.ask(q);
    }
}

delegate_noop!(Ears: ignore ZxdgOutputManagerV1);
delegate_noop!(Ears: ignore WlPointer);
delegate_noop!(Ears: ignore wl_shm::WlShm);
delegate_noop!(Ears: ignore WlBuffer);
delegate_noop!(Ears: WlShmPool);
delegate_noop!(Ears: ExtImageCaptureSourceV1);
delegate_noop!(Ears: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Ears: ExtImageCopyCaptureManagerV1);

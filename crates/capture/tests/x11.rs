//! Needs an X11 desktop with a window manager, and moves its pointer, so these
//! only run through `scripts/test-x11.sh`, which starts an invisible one.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};
use swoomo_capture::x11::{self, Target, X11};
use swoomo_capture::{CaptureBackend, Captured, End, now_ns};
use x11rb::COPY_DEPTH_FROM_PARENT;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// The tests share one screen and pointer.
static SCREEN: Mutex<()> = Mutex::new(());
fn alone() -> MutexGuard<'static, ()> {
    SCREEN.lock().unwrap_or_else(|e| e.into_inner())
}

struct Desk {
    conn: RustConnection,
    root: Window,
    gc: Gcontext,
}

impl Desk {
    fn new() -> Self {
        let (conn, screen) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[screen].root;
        let gc = conn.generate_id().unwrap();
        conn.create_gc(gc, root, &CreateGCAux::new()).unwrap();
        Self { conn, root, gc }
    }

    fn window(&self, title: &str, x: i16, y: i16, w: u16, h: u16, colour: u32) -> Window {
        let id = self.conn.generate_id().unwrap();
        let aux = CreateWindowAux::new().background_pixel(colour);
        self.conn.create_window(COPY_DEPTH_FROM_PARENT, id, self.root, x, y, w, h, 0, WindowClass::INPUT_OUTPUT, 0, &aux).unwrap();
        self.conn.change_property8(PropMode::REPLACE, id, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes()).unwrap();
        // WM_NORMAL_HINTS with a user position, so openbox does not move it.
        let mut hints = [0u32; 18];
        hints[0] = 1 | 4;
        self.conn.change_property32(PropMode::REPLACE, id, AtomEnum::WM_NORMAL_HINTS, AtomEnum::WM_SIZE_HINTS, &hints).unwrap();
        self.conn.map_window(id).unwrap();
        self.conn.sync().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        id
    }

    fn fill(&self, w: Window, x: i16, y: i16, width: u16, height: u16, colour: u32) {
        self.conn.change_gc(self.gc, &ChangeGCAux::new().foreground(colour)).unwrap();
        self.conn.poly_fill_rectangle(w, self.gc, &[Rectangle { x, y, width, height }]).unwrap();
        self.conn.sync().unwrap();
    }

    fn point(&self, x: i16, y: i16) {
        self.conn.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, 0, self.root, x, y, 0).unwrap();
        self.conn.sync().unwrap();
    }

    fn click(&self) {
        for kind in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
            self.conn.xtest_fake_input(kind, 1, 0, self.root, 0, 0, 0).unwrap();
        }
        self.conn.sync().unwrap();
    }
}

struct Running {
    got: mpsc::Receiver<Captured>,
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<anyhow::Result<End>>,
    /// The newest picture. Unchanged ones are not sent again.
    latest: std::cell::RefCell<Option<swoomo_capture::Frame>>,
}

fn start(target: Target) -> Running {
    let mut x = X11::connect(target).unwrap();
    assert!(x.has_clicks());
    let (tx, got) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let thread = std::thread::spawn(move || x.run(&mut |c| drop(tx.send(c)), &s));
    std::thread::sleep(Duration::from_millis(300));
    Running { got, stop, thread, latest: Default::default() }
}

impl Running {
    fn events(&self) -> Vec<Captured> {
        std::thread::sleep(Duration::from_millis(150));
        let events: Vec<_> = self.got.try_iter().collect();
        for e in &events {
            if let Captured::Frame(f) = e {
                *self.latest.borrow_mut() = Some(f.clone());
            }
        }
        events
    }

    fn picture(&self) -> swoomo_capture::Frame {
        self.latest.borrow().clone().expect("no picture yet")
    }

    fn finish(self) -> End {
        self.stop.store(true, Relaxed);
        self.thread.join().unwrap().unwrap()
    }
}

fn last_frame(events: &[Captured]) -> &swoomo_capture::Frame {
    events.iter().rev().find_map(|e| if let Captured::Frame(f) = e { Some(f) } else { None }).expect("no new picture")
}

fn colour(f: &swoomo_capture::Frame, x: usize, y: usize) -> u32 {
    let p = &f.data()[y * f.stride + x * 4..];
    u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0])
}

#[test]
#[ignore = "needs scripts/test-x11.sh"]
fn r1_screen_pictures_cursor_and_clicks() {
    let _alone = alone();
    let d = Desk::new();
    let w = d.window("screen test", 100, 100, 400, 300, 0x202020);
    let run = start(Target::Monitor(None));
    let first = run.events();
    let size = x11::monitors().unwrap()[0].area;
    let f = last_frame(&first);
    assert_eq!((f.width, f.height), (size.width, size.height));

    // Nothing moves: no pictures.
    let still = run.events();
    assert!(!still.iter().any(|e| matches!(e, Captured::Frame(_))), "an unchanged screen sent pictures");

    // Something changes on every refresh for two seconds.
    let begin = Instant::now();
    let mut n = 0u32;
    let (mut pictures, mut dropped) = (0, 0);
    while begin.elapsed() < Duration::from_secs(2) {
        n += 1;
        d.fill(w, 0, 0, 200, 200, 0x100000 + n * 5);
        std::thread::sleep(Duration::from_millis(3));
        for e in run.got.try_iter() {
            match e {
                Captured::Frame(_) => pictures += 1,
                Captured::Dropped { .. } => dropped += 1,
                _ => {}
            }
        }
    }
    println!("{pictures} pictures in 2 s, {dropped} dropped");
    assert!(pictures >= 114 && dropped == 0);
    drop(first);
    run.events();

    // R13, C1: the pointer and clicks land where and when they happened.
    let mut worst = 0;
    for (x, y) in [(150, 160), (777, 333), (12, 500), (400, 299)] {
        d.point(x, y);
        std::thread::sleep(Duration::from_millis(40));
        let at = now_ns();
        d.click();
        let events = run.events();
        let cursor = events.iter().find_map(|e| if let Captured::Cursor { x, y, .. } = e { Some((*x, *y)) } else { None });
        assert_eq!(cursor, Some((x.into(), y.into())));
        let clicks: Vec<i64> = events.iter().filter_map(|e| if let Captured::Click { t, button: 1 } = e { Some(*t) } else { None }).collect();
        assert_eq!(clicks.len(), 1, "one click must be seen once");
        worst = worst.max((clicks[0] - at).abs());
    }
    println!("clicks timed within {:.1} ms", worst as f64 / 1e6);
    assert!(worst < 8_000_000);
    d.conn.destroy_window(w).unwrap();
    d.conn.sync().unwrap();
    assert_eq!(run.finish(), End::Stopped);
}

#[test]
#[ignore = "needs scripts/test-x11.sh"]
fn r2_window_is_followed_until_it_closes() {
    let _alone = alone();
    let d = Desk::new();
    let w = d.window("window test", 200, 150, 320, 240, 0x3040c0);
    assert!(x11::windows().unwrap().iter().any(|i| i.id == w && i.title == "window test"));
    let run = start(Target::Window(w));
    let events = run.events();
    let f = last_frame(&events);
    // The title bar is part of the picture. Its height depends on the theme.
    let (fw, fh) = (f.width, f.height);
    println!("a 320x240 window gives a {fw}x{fh} picture");
    assert!((320..=340).contains(&fw) && (250..=290).contains(&fh));
    assert_eq!(colour(f, fw as usize / 2, fh as usize - 40), 0x3040c0);

    // Covered by another window: still recorded, without the other window.
    let cover = d.window("cover", 180, 120, 500, 400, 0xff0000);
    d.fill(w, 0, 0, 320, 240, 0x11aa22);
    let events = run.events();
    assert_eq!(colour(last_frame(&events), fw as usize / 2, fh as usize - 40), 0x11aa22);
    d.conn.destroy_window(cover).unwrap();
    d.conn.sync().unwrap();
    run.events();

    // The pointer is measured from the picture's corner, also after a move.
    for (x, y) in [(200, 150), (420, 260)] {
        d.conn.configure_window(w, &ConfigureWindowAux::new().x(x).y(y)).unwrap();
        d.conn.sync().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let at = d.conn.translate_coordinates(w, d.root, 0, 0).unwrap().reply().unwrap();
        // The pointer must land on a mark painted in the window.
        d.fill(w, 0, 0, 320, 240, 0x11aa22);
        d.fill(w, 50, 60, 1, 1, 0xff00ff);
        d.point(at.dst_x + 50, at.dst_y + 60);
        let events = run.events();
        let c = events.iter().rev().find_map(|e| if let Captured::Cursor { x, y, .. } = e { Some((*x, *y)) } else { None });
        let (cx, cy) = c.expect("the pointer is inside the window");
        assert_eq!(colour(&run.picture(), cx as usize, cy as usize), 0xff00ff, "the pointer is off the mark");
    }
    d.point(5, 5);
    assert!(run.events().iter().any(|e| matches!(e, Captured::CursorHidden { .. })));

    // A new size gives pictures of the new size.
    d.conn.configure_window(w, &ConfigureWindowAux::new().width(500).height(200)).unwrap();
    d.conn.sync().unwrap();
    std::thread::sleep(Duration::from_millis(250));
    let events = run.events();
    let f = last_frame(&events);
    assert_eq!((f.width, f.height), (fw + 180, fh - 40));
    drop(events);

    // Minimised, or hidden by the app, and shown again: pictures continue.
    let iconify = d.conn.intern_atom(false, b"WM_CHANGE_STATE").unwrap().reply().unwrap().atom;
    for (minimise, colour_after) in [(true, 0xabcdef), (false, 0x123456)] {
        if minimise {
            let m = ClientMessageEvent::new(32, w, iconify, [3u32, 0, 0, 0, 0]);
            let mask = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
            d.conn.send_event(false, d.root, mask, m).unwrap();
        } else {
            d.conn.unmap_window(w).unwrap();
        }
        d.conn.sync().unwrap();
        run.events();
        assert!(!run.thread.is_finished(), "hiding a window must not end the recording");
        d.conn.map_window(w).unwrap();
        d.conn.sync().unwrap();
        std::thread::sleep(Duration::from_millis(900)); // the window manager animates this
        d.fill(w, 0, 0, 500, 200, colour_after);
        let sizes: std::collections::HashSet<_> = run.events().iter()
            .filter_map(|e| if let Captured::Frame(f) = e { Some((f.width, f.height)) } else { None }).collect();
        assert_eq!(sizes, [(fw + 180, fh - 40)].into(), "the animation must not add sizes");
        let f = run.picture();
        assert_eq!(colour(&f, f.width as usize / 2, f.height as usize - 40), colour_after, "minimise: {minimise}");
    }

    d.conn.destroy_window(w).unwrap();
    d.conn.sync().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(run.thread.is_finished(), "closing the window must end the recording");
    assert_eq!(run.finish(), End::SourceGone);
}

#[test]
#[ignore = "needs scripts/test-x11.sh"]
fn r2_windows_say_where_they_are() {
    let _alone = alone();
    let d = Desk::new();
    let behind = d.window("behind", 200, 150, 320, 240, 0x3040c0);
    let front = d.window("front", 260, 200, 500, 300, 0xff0000);
    d.conn.change_property8(PropMode::REPLACE, front, AtomEnum::WM_CLASS, AtomEnum::STRING, b"nav\0Test-app\0").unwrap();
    d.conn.sync().unwrap();
    let all = x11::windows().unwrap();
    let at = |id| all.iter().position(|w| w.id == id).expect("listed");
    assert!(at(front) < at(behind), "the front window comes first");
    assert_eq!(all[at(front)].app, "Test-app");
    // The marked place is exactly what a recording shows.
    for id in [behind, front] {
        let run = start(Target::Window(id));
        let events = run.events();
        let f = last_frame(&events);
        let a = all[at(id)].area.expect("it is on the screen");
        assert_eq!((a.width, a.height), (f.width, f.height));
        run.finish();
    }
    // A minimised window has no place, and a closed one is gone.
    let iconify = d.conn.intern_atom(false, b"WM_CHANGE_STATE").unwrap().reply().unwrap().atom;
    let mask = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
    d.conn.send_event(false, d.root, mask, ClientMessageEvent::new(32, front, iconify, [3u32, 0, 0, 0, 0])).unwrap();
    d.conn.destroy_window(behind).unwrap();
    d.conn.sync().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let all = x11::windows().unwrap();
    assert!(all.iter().all(|w| w.id != behind));
    assert_eq!(all.iter().find(|w| w.id == front).expect("still open").area, None);

    // A dock takes its part of the screen, and is no window to record.
    let whole = x11::monitors().unwrap()[0].clone();
    assert_eq!(whole.work, whole.area);
    let dock = d.conn.generate_id().unwrap();
    let (w, h) = (whole.area.width as u16, whole.area.height as i16);
    d.conn.create_window(COPY_DEPTH_FROM_PARENT, dock, d.root, 0, h - 50, w, 50, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap();
    let atom = |n: &str| d.conn.intern_atom(false, n.as_bytes()).unwrap().reply().unwrap().atom;
    d.conn.change_property32(PropMode::REPLACE, dock, atom("_NET_WM_WINDOW_TYPE"), AtomEnum::ATOM, &[atom("_NET_WM_WINDOW_TYPE_DOCK")]).unwrap();
    d.conn.change_property32(PropMode::REPLACE, dock, atom("_NET_WM_STRUT"), AtomEnum::CARDINAL, &[0, 0, 0, 50]).unwrap();
    d.conn.change_property8(PropMode::REPLACE, dock, AtomEnum::WM_NAME, AtomEnum::STRING, b"dock").unwrap();
    d.conn.map_window(dock).unwrap();
    d.conn.sync().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(x11::monitors().unwrap()[0].work.height, whole.area.height - 50);
    assert!(x11::windows().unwrap().iter().all(|w| w.title != "dock"));
    for w in [front, dock] {
        d.conn.destroy_window(w).unwrap();
    }
    d.conn.sync().unwrap();
}

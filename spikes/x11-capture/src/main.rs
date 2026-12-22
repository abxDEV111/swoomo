//! X11 capture: MIT-SHM frames, XFixes cursor, XInput2 raw clicks.
//!
//! Usage: x11-capture [seconds]   (default 60)

use anyhow::{Context, bail};
use rustix::mm::{MapFlags, ProtFlags, mmap};
use spike_common::{Csv, Marker, now_ns, run_dir, write_png};
use std::collections::HashSet;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::{
    Event,
    shm::ConnectionExt as _,
    xfixes::ConnectionExt as _,
    xinput::{ConnectionExt as _, Device, EventMask, XIEventMask},
    xproto::ImageFormat,
};

const FRAME_NS: i64 = 1_000_000_000 / 60;

fn main() -> anyhow::Result<()> {
    if std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") {
        bail!("this is a Wayland session; XWayland cannot capture the desktop. Log into \"Ubuntu on Xorg\".");
    }
    let secs: i64 = std::env::args().nth(1).map_or(Ok(60), |s| s.parse())?;
    let dir = run_dir()?;
    let end = now_ns() + secs * 1_000_000_000;

    let clicks_dir = dir.clone();
    let clicks = std::thread::spawn(move || record_clicks(&clicks_dir, end));

    let (conn, screen) = x11rb::connect(None)?;
    let root = &conn.setup().roots[screen];
    let (w, h) = (root.width_in_pixels, root.height_in_pixels);
    let v = conn.shm_query_version()?.reply().context("MIT-SHM is missing")?;
    if (v.major_version, v.minor_version) < (1, 2) {
        bail!("MIT-SHM 1.2 is needed, found {}.{}", v.major_version, v.minor_version);
    }
    conn.xfixes_query_version(5, 0)?.reply()?;

    let (stride, len) = (w as usize * 4, w as usize * h as usize * 4);
    let fd = rustix::fs::memfd_create("swoomo-shm", rustix::fs::MemfdFlags::CLOEXEC)?;
    rustix::fs::ftruncate(&fd, len as u64)?;
    // SAFETY: a fresh shared mapping of `len` bytes that lives until exit. The
    // server writes to it only between a request and its reply; we read after.
    let pixels: &[u8] = unsafe {
        let p = mmap(std::ptr::null_mut(), len, ProtFlags::READ, MapFlags::SHARED, &fd, 0)?;
        std::slice::from_raw_parts(p.cast(), len)
    };
    let seg = conn.generate_id()?;
    conn.shm_attach_fd(seg, fd, false)?.check()?;

    let mut frames = Csv::create(&dir, "frames.csv", "time_ns,target_frame,target_clicks")?;
    let mut cursor = Csv::create(&dir, "cursor.csv", "time_ns,x,y,hot_x,hot_y,image")?;
    let mut images = HashSet::new();
    let (mut count, mut late, mut marked) = (0u64, 0u64, 0u64);
    let start = now_ns();
    let mut due = start;
    while now_ns() < end {
        let t = now_ns();
        conn.shm_get_image(root.root, 0, 0, w, h, !0, ImageFormat::Z_PIXMAP.into(), seg, 0)?
            .reply()?;
        match Marker::read(pixels, stride) {
            Some(m) => {
                marked += 1;
                frames.row(format_args!("{t},{},{}", m.frame, m.clicks))?;
            }
            None => frames.row(format_args!("{t},,"))?,
        }

        let tc = now_ns();
        let c = conn.xfixes_get_cursor_image()?.reply()?;
        cursor.row(format_args!("{tc},{},{},{},{},{}", c.x, c.y, c.xhot, c.yhot, c.cursor_serial))?;
        if images.insert(c.cursor_serial) {
            let rgba: Vec<u8> = c.cursor_image.iter()
                .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8])
                .collect();
            write_png(&dir.join(format!("cursor-{}.png", c.cursor_serial)), c.width.into(), c.height.into(), &rgba)?;
        }
        if count == 120 {
            let rgba: Vec<u8> = pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            write_png(&dir.join("frame-120.png"), w.into(), h.into(), &rgba)?;
        }
        count += 1;
        due += FRAME_NS;
        let wait = due - now_ns();
        if wait > 0 {
            std::thread::sleep(Duration::from_nanos(wait as u64));
        } else {
            // Skip the deadlines already missed instead of bunching frames.
            let missed = -wait / FRAME_NS;
            late += missed as u64;
            due += missed * FRAME_NS;
        }
    }
    let took = (now_ns() - start) as f64 / 1e9;
    frames.flush()?;
    cursor.flush()?;
    let clicks = clicks.join().expect("click thread")?;
    println!("{w}x{h}: {count} frames in {took:.1} s = {:.1} fps", count as f64 / took);
    println!("missed deadlines: {late}; frames with a readable marker: {marked}");
    println!("cursor images: {}; clicks: {clicks}", images.len());
    Ok(())
}

fn record_clicks(dir: &std::path::Path, end: i64) -> anyhow::Result<u64> {
    let (conn, screen) = x11rb::connect(None)?;
    conn.xinput_xi_query_version(2, 2)?.reply().context("XInput2 is missing")?;
    let mask = EventMask {
        deviceid: Device::ALL_MASTER.into(),
        mask: vec![XIEventMask::RAW_BUTTON_PRESS],
    };
    conn.xinput_xi_select_events(conn.setup().roots[screen].root, &[mask])?.check()?;
    let mut csv = Csv::create(dir, "clicks.csv", "time_ns,received_ns,button,device")?;
    let mut n = 0;
    while now_ns() < end {
        while let Some(ev) = conn.poll_for_event()? {
            if let Event::XinputRawButtonPress(e) = ev {
                // Buttons 4 to 7 are scrolling.
                if (4..=7).contains(&e.detail) {
                    continue;
                }
                let got = now_ns();
                csv.row(format_args!("{},{got},{},{}", server_ns(e.time, got), e.detail, e.sourceid))?;
                n += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    csv.flush()?;
    Ok(n)
}

/// Xorg stamps events with the low 32 bits of monotonic milliseconds.
fn server_ns(ms: u32, now: i64) -> i64 {
    let now_ms = now / 1_000_000;
    let age = (now_ms as u32).wrapping_sub(ms) as i32;
    (now_ms - age as i64) * 1_000_000
}

#[cfg(test)]
mod tests {
    #[test]
    fn server_time_survives_wraparound() {
        let now_ms = (1i64 << 32) + 5;
        assert_eq!(super::server_ns(u32::MAX, now_ms * 1_000_000), ((1i64 << 32) - 1) * 1_000_000);
        assert_eq!(super::server_ns(3, now_ms * 1_000_000), ((1i64 << 32) + 3) * 1_000_000);
    }
}

//! Wayland capture through the ScreenCast portal in Metadata cursor mode.
//!
//! Usage: portal-capture [seconds] [shm|dmabuf]   (default 60 shm)

use anyhow::{Context, bail};
use ashpd::desktop::{
    PersistMode,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use spike_common::{Csv, Marker, now_ns, run_dir, write_png};
use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::os::fd::IntoRawFd;
use std::path::PathBuf;

#[repr(C)]
struct CapFrame {
    time_ns: i64,
    pts_ns: i64,
    pixels: *const u8,
    width: u32,
    height: u32,
    stride: u32,
    format: u32,
    buffer_type: u32,
    has_cursor: i32,
    x: i32,
    y: i32,
    bitmap: *const u8,
    hot_x: i32,
    hot_y: i32,
    bmp_w: u32,
    bmp_h: u32,
    bmp_stride: u32,
    bmp_format: u32,
}

unsafe extern "C" {
    fn cap_run(fd: c_int, node: u32, dmabuf: c_int, seconds: c_int,
        cb: extern "C" fn(*mut c_void, *const CapFrame), user: *mut c_void) -> c_int;
}

struct Out {
    dir: PathBuf,
    frames: Csv,
    cursor: Csv,
    images: HashMap<Vec<u8>, usize>,
    image: usize,
    hot: (i32, i32),
    pictures: u64,
    cursor_only: u64,
    marked: u64,
    positions: u64,
    buffer_type: u32,
}

extern "C" fn on_frame(user: *mut c_void, f: *const CapFrame) {
    // SAFETY: `user` is the `Out` passed to `cap_run`, used only on its thread.
    // `f` and its pointers are valid during this call; the shim checked sizes.
    let (o, f) = unsafe { (&mut *user.cast::<Out>(), &*f) };
    if let Err(e) = o.take(f) {
        eprintln!("frame: {e:#}");
    }
}

impl Out {
    fn take(&mut self, f: &CapFrame) -> anyhow::Result<()> {
        if f.pixels.is_null() {
            self.cursor_only += 1;
        } else {
            self.buffer_type = f.buffer_type;
            let len = f.stride as usize * f.height as usize;
            // SAFETY: see `on_frame`.
            let px = unsafe { std::slice::from_raw_parts(f.pixels, len) };
            match Marker::read(px, f.stride as usize) {
                Some(m) => {
                    self.marked += 1;
                    self.frames.row(format_args!("{},{},{},{}", f.time_ns, m.frame, m.clicks, f.pts_ns))?;
                }
                None => self.frames.row(format_args!("{},,,{}", f.time_ns, f.pts_ns))?,
            }
            // Reading a whole DMA-BUF (type 3) with the CPU stalls capture for over a second.
            if self.pictures == 120 && f.buffer_type != 3 {
                let rgba = bgr_to_rgba(px, f.stride, f.width, f.height, false);
                write_png(&self.dir.join("frame-120.png"), f.width, f.height, &rgba)?;
            }
            self.pictures += 1;
        }
        if f.has_cursor != 0 {
            if !f.bitmap.is_null() {
                let len = f.bmp_stride as usize * f.bmp_h as usize;
                // SAFETY: see `on_frame`.
                let raw = unsafe { std::slice::from_raw_parts(f.bitmap, len) };
                let next = self.images.len();
                self.image = *self.images.entry(raw.to_vec()).or_insert(next);
                self.hot = (f.hot_x, f.hot_y);
                if self.image == next {
                    // SPA_VIDEO_FORMAT_RGBA is 11 and BGRA is 12.
                    let rgba = if f.bmp_format == 11 {
                        raw.chunks_exact(f.bmp_stride as usize).flat_map(|r| &r[..f.bmp_w as usize * 4]).copied().collect()
                    } else {
                        bgr_to_rgba(raw, f.bmp_stride, f.bmp_w, f.bmp_h, true)
                    };
                    write_png(&self.dir.join(format!("cursor-{next}.png")), f.bmp_w, f.bmp_h, &rgba)?;
                }
            }
            self.positions += 1;
            self.cursor.row(format_args!("{},{},{},{},{},{}", f.time_ns, f.x, f.y, self.hot.0, self.hot.1, self.image))?;
        }
        Ok(())
    }
}

fn bgr_to_rgba(px: &[u8], stride: u32, w: u32, h: u32, alpha: bool) -> Vec<u8> {
    px.chunks_exact(stride as usize).take(h as usize)
        .flat_map(|r| r[..w as usize * 4].as_chunks::<4>().0)
        .flat_map(|p| [p[2], p[1], p[0], if alpha { p[3] } else { 255 }])
        .collect()
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let secs: i32 = args.next().map_or(Ok(60), |s| s.parse())?;
    let dmabuf = match args.next().as_deref() {
        None | Some("shm") => false,
        Some("dmabuf") => true,
        Some(o) => bail!("unknown buffer type {o}"),
    };
    let dir = run_dir()?;
    let token_file = PathBuf::from("target/spikes/restore-token");
    let token = std::fs::read_to_string(&token_file).ok();

    let proxy = Screencast::new().await?;
    let modes = proxy.available_cursor_modes().await?;
    if !modes.contains(CursorMode::METADATA) {
        bail!("this portal has no Metadata cursor mode: {modes:?}");
    }
    let session = proxy.create_session(Default::default()).await?;
    let asked = now_ns();
    proxy.select_sources(&session, SelectSourcesOptions::default()
        .set_cursor_mode(CursorMode::METADATA)
        .set_sources(SourceType::MONITOR | SourceType::WINDOW)
        .set_multiple(false)
        .set_restore_token(token.as_deref())
        .set_persist_mode(PersistMode::ExplicitlyRevoked)).await?;
    let reply = proxy.start(&session, None, Default::default()).await?.response()?;
    println!("token sent: {}; portal answered in {:.2} s", token.is_some(), (now_ns() - asked) as f64 / 1e9);
    // Tokens work once, so keep the new one.
    if let Some(t) = reply.restore_token() {
        std::fs::write(&token_file, t)?;
    }
    let stream = reply.streams().first().context("no source chosen")?;
    println!("source: {:?}, size {:?}, position {:?}", stream.source_type(), stream.size(), stream.position());
    let node = stream.pipe_wire_node_id();
    let fd = proxy.open_pipe_wire_remote(&session, Default::default()).await?;

    let mut out = Out {
        frames: Csv::create(&dir, "frames.csv", "time_ns,target_frame,target_clicks,pts_ns")?,
        cursor: Csv::create(&dir, "cursor.csv", "time_ns,x,y,hot_x,hot_y,image")?,
        dir, images: HashMap::new(), image: 0, hot: (0, 0), pictures: 0, cursor_only: 0,
        marked: 0, positions: 0, buffer_type: 0,
    };
    let start = now_ns();
    // SAFETY: the shim owns the fd, and `out` outlives this blocking call.
    let code = tokio::task::block_in_place(|| unsafe {
        cap_run(fd.into_raw_fd(), node, dmabuf.into(), secs, on_frame, (&raw mut out).cast())
    });
    let took = (now_ns() - start) as f64 / 1e9;
    session.close().await?;
    out.frames.flush()?;
    out.cursor.flush()?;
    let kind = match out.buffer_type { 1 => "MemPtr", 2 => "MemFd", 3 => "DmaBuf", _ => "none" };
    println!("{} pictures in {took:.1} s = {:.1} fps; buffers: {kind}", out.pictures, out.pictures as f64 / took);
    println!("readable markers: {}; cursor-only updates: {}", out.marked, out.cursor_only);
    println!("cursor positions: {}; cursor images: {}", out.positions, out.images.len());
    if code != 0 || out.pictures == 0 {
        bail!("capture failed");
    }
    Ok(())
}

//! The part of the kernel's camera interface (V4L2) that Swoomo needs. Layouts
//! follow linux/videodev2.h on 64-bit systems. Any Linux since 2014 has them.

use crate::{Shot, stamps::Stamps};
use anyhow::{Context, anyhow, bail, ensure};
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};
use swoomo_media::{Image, JpegEncoder};
use yuv::{YuvBiPlanarImage, YuvConversionMode, YuvPackedImage, YuvPlanarImage, YuvRange, YuvStandardMatrix};

const CAPTURE: u32 = 1;
const MMAP: u32 = 1;
const BUFFERS: u32 = 5;

/// How the camera sends its pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Used as it is.
    Jpeg,
    Yuyv,
    I420,
    Nv12,
}

const FORMATS: [(&[u8; 4], Format); 5] =
    [(b"MJPG", Format::Jpeg), (b"JPEG", Format::Jpeg), (b"YUYV", Format::Yuyv), (b"YU12", Format::I420), (b"NV12", Format::Nv12)];

/// One way the camera can work.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mode {
    pub code: u32,
    pub format: Format,
    pub width: u32,
    pub height: u32,
    /// The fastest at this size. None when the camera does not say.
    pub fps: Option<f32>,
}

#[repr(C)]
struct Capability {
    driver: [u8; 16],
    card: [u8; 32],
    bus: [u8; 32],
    version: u32,
    capabilities: u32,
    device: u32,
    reserved: [u32; 3],
}

#[repr(C)]
struct FormatInfo {
    index: u32,
    kind: u32,
    flags: u32,
    description: [u8; 32],
    code: u32,
    reserved: [u32; 4],
}

/// `v4l2_format` with its picture part. The rest of the union is padding.
#[repr(C, align(8))]
struct PictureFormat {
    kind: u32,
    _gap: u32,
    width: u32,
    height: u32,
    code: u32,
    field: u32,
    row: u32,
    size: u32,
    colorspace: u32,
    private: u32,
    flags: u32,
    matrix: u32,
    range: u32,
    transfer: u32,
    _rest: [u32; 38],
}

#[repr(C)]
struct Request {
    count: u32,
    kind: u32,
    memory: u32,
    capabilities: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Buffer {
    index: u32,
    kind: u32,
    used: u32,
    flags: u32,
    field: u32,
    _gap: u32,
    seconds: i64,
    micros: i64,
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    /// The rest of the union is a pointer that Swoomo does not use.
    offset: u32,
    _union: u32,
    length: u32,
    reserved: [u32; 3],
}

#[repr(C)]
struct Parameters {
    kind: u32,
    capability: u32,
    mode: u32,
    numerator: u32,
    denominator: u32,
    _rest: [u32; 46],
}

#[repr(C)]
struct SizeInfo {
    index: u32,
    code: u32,
    kind: u32,
    /// Width and height, or smallest, largest and step of both.
    v: [u32; 6],
    reserved: [u32; 2],
}

#[repr(C)]
struct IntervalInfo {
    index: u32,
    code: u32,
    width: u32,
    height: u32,
    kind: u32,
    /// Numerator and denominator, or smallest, largest and step.
    v: [u32; 6],
    reserved: [u32; 2],
}

const fn code<T>(direction: u64, number: u64) -> libc::Ioctl {
    (direction << 30 | (size_of::<T>() as u64) << 16 | (b'V' as u64) << 8 | number) as libc::Ioctl
}
const QUERYCAP: libc::Ioctl = code::<Capability>(2, 0);
const ENUM_FMT: libc::Ioctl = code::<FormatInfo>(3, 2);
const S_FMT: libc::Ioctl = code::<PictureFormat>(3, 5);
const REQBUFS: libc::Ioctl = code::<Request>(3, 8);
const QUERYBUF: libc::Ioctl = code::<Buffer>(3, 9);
const QBUF: libc::Ioctl = code::<Buffer>(3, 15);
const DQBUF: libc::Ioctl = code::<Buffer>(3, 17);
const STREAMON: libc::Ioctl = code::<i32>(1, 18);
const STREAMOFF: libc::Ioctl = code::<i32>(1, 19);
const S_PARM: libc::Ioctl = code::<Parameters>(3, 22);
const FRAMESIZES: libc::Ioctl = code::<SizeInfo>(3, 74);
const INTERVALS: libc::Ioctl = code::<IntervalInfo>(3, 75);

/// SAFETY: every structure above holds only numbers, so all zeros is valid.
fn zeroed<T>() -> T {
    unsafe { std::mem::zeroed() }
}

fn ask<T>(f: &File, request: libc::Ioctl, v: &mut T) -> std::io::Result<()> {
    debug_assert!(size_of::<T>() == (request >> 16 & 0x3fff) as usize);
    loop {
        // SAFETY: `v` has the size that the request says, checked above.
        if unsafe { libc::ioctl(f.as_raw_fd(), request, v as *mut T) } >= 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

fn open(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(path)
}

/// Whether this is a camera with pictures Swoomo understands. Some devices
/// only carry data about the pictures, or decode videos. Others are single
/// parts of a camera, which another program has to put together first.
pub fn is_camera(path: &Path) -> std::io::Result<bool> {
    let f = open(path)?;
    let mut c: Capability = zeroed();
    ask(&f, QUERYCAP, &mut c)?;
    let can = if c.capabilities & 0x8000_0000 != 0 { c.device } else { c.capabilities };
    let (capture, streaming, output, part) = (can & 1 != 0, can & 0x0400_0000 != 0, can & 2 != 0, can & 0x2000_0000 != 0);
    Ok(capture && streaming && !output && !part && !modes(&f).is_empty())
}

fn modes(f: &File) -> Vec<Mode> {
    let mut out = vec![];
    for index in 0..64 {
        let mut i = FormatInfo { index, kind: CAPTURE, ..zeroed() };
        if ask(f, ENUM_FMT, &mut i).is_err() {
            break;
        }
        let Some((_, format)) = FORMATS.iter().find(|(c, _)| u32::from_le_bytes(**c) == i.code) else { continue };
        for (width, height) in sizes(f, i.code) {
            out.push(Mode { code: i.code, format: *format, width, height, fps: fastest(f, i.code, width, height) });
        }
    }
    out
}

fn sizes(f: &File, code: u32) -> Vec<(u32, u32)> {
    let mut out = vec![];
    for index in 0..256 {
        let mut s = SizeInfo { index, code, ..zeroed() };
        if ask(f, FRAMESIZES, &mut s).is_err() {
            break;
        }
        if s.kind == 1 {
            out.push((s.v[0], s.v[1]));
            continue;
        }
        // Any size within limits.
        let [w0, w1, w2, h0, h1, h2] = s.v;
        let fits = |v: u32, (low, high, step): (u32, u32, u32)| v >= low && v <= high && (v - low).is_multiple_of(step.max(1));
        out.extend([(1920, 1080), (1280, 720), (640, 480)].into_iter().filter(|(w, h)| fits(*w, (w0, w1, w2)) && fits(*h, (h0, h1, h2))));
        out.push((w1, h1));
        break;
    }
    if out.is_empty() {
        out.push((1280, 720)); // it then answers with what it has
    }
    out
}

fn fastest(f: &File, code: u32, width: u32, height: u32) -> Option<f32> {
    let mut best: Option<f32> = None;
    for index in 0..64 {
        let mut i = IntervalInfo { index, code, width, height, ..zeroed() };
        if ask(f, INTERVALS, &mut i).is_err() {
            break;
        }
        let fps = i.v[1] as f32 / i.v[0].max(1) as f32;
        best = Some(best.map_or(fps, |b| b.max(fps)));
        if i.kind != 1 {
            break;
        }
    }
    best
}

/// The best mode: smooth, ready-made JPEG, then large, up to full HD.
pub fn best(modes: &[Mode]) -> Option<Mode> {
    let score = |m: &Mode| {
        let pixels = i64::from(m.width) * i64::from(m.height);
        let fits = m.width <= 1920 && m.height <= 1200;
        let smooth = m.fps.is_none_or(|f| f >= 23.9);
        (fits, smooth, m.format == Format::Jpeg, if fits { pixels } else { -pixels }, m.fps.map_or(0, |f| f.min(30.5) as i64))
    };
    modes.iter().copied().max_by_key(score)
}

struct Mapped(*mut c_void, usize);
// SAFETY: the memory belongs to this value alone and may be read from anywhere.
unsafe impl Send for Mapped {}
impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: exactly what mmap gave.
        unsafe { libc::munmap(self.0, self.1) };
    }
}

/// A camera that is sending pictures.
pub struct Device {
    file: File,
    mapped: Vec<Mapped>,
    pub mode: Mode,
    row: usize,
    colors: (YuvRange, YuvStandardMatrix),
    encoder: Option<(JpegEncoder, Image)>,
    stamps: Stamps,
}

/// Another app has it, or we may not use it.
pub fn is_refused(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(libc::EBUSY | libc::EACCES | libc::EPERM))
}

pub fn explain(e: std::io::Error) -> anyhow::Error {
    match e.raw_os_error() {
        Some(libc::EBUSY) => anyhow!("another app is using the camera"),
        Some(libc::ENODEV | libc::ENXIO | libc::ENOENT | libc::EIO) => anyhow!("the camera was unplugged"),
        Some(libc::EACCES | libc::EPERM) => anyhow!("you may not use the camera. Add yourself to the group \"video\""),
        Some(libc::ENOSPC) => anyhow!("the USB port is too busy for the camera. Try another port"),
        _ => anyhow!(e).context("the camera does not work"),
    }
}

impl Device {
    /// Another program may need a moment to let go of the camera.
    pub fn start(path: &Path) -> std::io::Result<Self> {
        let begun = Instant::now();
        loop {
            match Self::try_start(path) {
                Err(e) if e.raw_os_error() == Some(libc::EBUSY) && begun.elapsed() < Duration::from_millis(1500) => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                r => return r,
            }
        }
    }

    fn try_start(path: &Path) -> std::io::Result<Self> {
        let file = open(path)?;
        let wrong = |why: &str| std::io::Error::other(why.to_owned());
        let wanted = best(&modes(&file)).ok_or_else(|| wrong("its pictures have an unknown format"))?;
        let mut f = PictureFormat { kind: CAPTURE, width: wanted.width, height: wanted.height, code: wanted.code, field: 0, ..zeroed() };
        ask(&file, S_FMT, &mut f)?;
        let format = FORMATS.iter().find(|(c, _)| u32::from_le_bytes(**c) == f.code).ok_or_else(|| wrong("it changed its format"))?.1;
        if !(16..=8192).contains(&f.width) || !(16..=8192).contains(&f.height) {
            return Err(wrong("its pictures have an impossible size"));
        }
        let mut mode = Mode { format, width: f.width, height: f.height, ..wanted };
        // Not every camera lets us choose the rate, and that is fine.
        let mut p = Parameters { kind: CAPTURE, numerator: 1, denominator: mode.fps.unwrap_or(30.0).min(30.0).round().max(1.0) as u32, ..zeroed() };
        if ask(&file, S_PARM, &mut p).is_ok() && p.numerator > 0 && p.denominator > 0 {
            mode.fps = Some(p.denominator as f32 / p.numerator as f32);
        }
        let mut r = Request { count: BUFFERS, kind: CAPTURE, memory: MMAP, ..zeroed() };
        ask(&file, REQBUFS, &mut r)?;
        if r.count < 2 {
            return Err(wrong("it has no room for pictures"));
        }
        let mut mapped = vec![];
        for index in 0..r.count {
            let mut b = Buffer { index, kind: CAPTURE, memory: MMAP, ..zeroed() };
            ask(&file, QUERYBUF, &mut b)?;
            // SAFETY: the kernel says where the buffer is and how long.
            let at = unsafe { libc::mmap(std::ptr::null_mut(), b.length as usize, libc::PROT_READ, libc::MAP_SHARED, file.as_raw_fd(), b.offset.into()) };
            if at == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error());
            }
            mapped.push(Mapped(at, b.length as usize));
            ask(&file, QBUF, &mut b)?;
        }
        ask(&file, STREAMON, &mut (CAPTURE as i32))?;
        let encoder = match format {
            Format::Jpeg => None,
            _ => Some((JpegEncoder::new(90).map_err(std::io::Error::other)?, Image::default())),
        };
        let range = if f.range == 1 { YuvRange::Full } else { YuvRange::Limited };
        let matrix = if f.matrix == 2 { YuvStandardMatrix::Bt709 } else { YuvStandardMatrix::Bt601 };
        let row = (f.row as usize).max(f.width as usize * if format == Format::Yuyv { 2 } else { 1 });
        Ok(Self { file, mapped, mode, row, colors: (range, matrix), encoder, stamps: Stamps::default() })
    }

    /// Waits up to `wait` for a picture. An error means the camera is gone.
    pub fn next(&mut self, wait: Duration) -> anyhow::Result<Option<Shot>> {
        let mut p = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid entry.
        if unsafe { libc::poll(&mut p, 1, wait.as_millis() as i32) } <= 0 {
            return Ok(None);
        }
        let mut b = Buffer { kind: CAPTURE, memory: MMAP, ..zeroed() };
        match ask(&self.file, DQBUF, &mut b) {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                ensure!(p.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) == 0, "the camera was unplugged");
                return Ok(None);
            }
            r => r.map_err(explain)?,
        }
        let shot = self.shot(&b);
        ask(&self.file, QBUF, &mut b).map_err(explain)?;
        shot
    }

    /// A damaged picture is left out. The next one is there soon.
    fn shot(&mut self, b: &Buffer) -> anyhow::Result<Option<Shot>> {
        let t = self.stamps.time(b.seconds * 1_000_000_000 + b.micros * 1000, b.flags & 0xe000 == 0x2000, crate::now_ns());
        let m = self.mapped.get(b.index as usize).context("the camera sent an unknown picture")?;
        if b.flags & 0x40 != 0 || b.used == 0 {
            return Ok(None);
        }
        // SAFETY: the kernel leaves this buffer alone until it is queued again.
        let data = unsafe { std::slice::from_raw_parts(m.0 as *const u8, (b.used as usize).min(m.1)) };
        let Some((encoder, image)) = &mut self.encoder else {
            // Some cameras fill the rest of the buffer with zeros.
            let whole = data.starts_with(&[0xff, 0xd8]) && data.len() > 100;
            let end = data.iter().rposition(|v| *v != 0).map_or(0, |n| n + 1);
            return Ok(whole.then(|| Shot { t, jpeg: data[..end].to_vec() }));
        };
        if to_image(data, &self.mode, self.row, self.colors, image).is_err() {
            return Ok(None);
        }
        Ok(Some(Shot { t, jpeg: encoder.encode(&image.as_picture())? }))
    }
}

/// Turns the camera's own picture into BGRx.
pub fn to_image(data: &[u8], m: &Mode, row: usize, (range, matrix): (YuvRange, YuvStandardMatrix), out: &mut Image) -> anyhow::Result<()> {
    let (w, h) = (m.width as usize, m.height as usize);
    (out.width, out.height) = (m.width, m.height);
    out.data.resize(w * h * 4, 0);
    let (width, height, stride, to) = (m.width, m.height, m.width * 4, &mut out.data[..]);
    let part = |from: usize, len: usize| data.get(from..from + len).context("the picture is incomplete");
    let done = match m.format {
        Format::Jpeg => bail!("not a plain picture"),
        Format::Yuyv => {
            let img = YuvPackedImage { yuy: part(0, row * h)?, yuy_stride: row as u32, width, height };
            yuv::yuyv422_to_bgra(&img, to, stride, range, matrix)
        }
        Format::Nv12 => {
            let img = YuvBiPlanarImage { y_plane: part(0, row * h)?, y_stride: row as u32, uv_plane: part(row * h, row * h.div_ceil(2))?, uv_stride: row as u32, width, height };
            yuv::yuv_nv12_to_bgra(&img, to, stride, range, matrix, YuvConversionMode::Balanced)
        }
        Format::I420 => {
            let (half, rows) = (row / 2, h.div_ceil(2));
            let (u, v) = (part(row * h, half * rows)?, part(row * h + half * rows, half * rows)?);
            let img = YuvPlanarImage { y_plane: part(0, row * h)?, y_stride: row as u32, u_plane: u, u_stride: half as u32, v_plane: v, v_stride: half as u32, width, height };
            yuv::yuv420_to_bgra(&img, to, stride, range, matrix)
        }
    };
    done.map_err(|e| anyhow!("colour conversion failed: {e}"))
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = ask(&self.file, STREAMOFF, &mut (CAPTURE as i32));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    /// The numbers come from a C program with linux/videodev2.h.
    #[test]
    fn r5_structures_are_the_kernels() {
        let codes = [QUERYCAP, ENUM_FMT, S_FMT, REQBUFS, QUERYBUF, QBUF, DQBUF, STREAMON, STREAMOFF, S_PARM, FRAMESIZES, INTERVALS];
        let real = [0x80685600u64, 0xc0405602, 0xc0d05605, 0xc0145608, 0xc0585609, 0xc058560f, 0xc0585611, 0x40045612, 0x40045613, 0xc0cc5616, 0xc02c564a, 0xc034564b];
        assert!(codes.iter().zip(real).all(|(a, b)| *a as u32 == b as u32));
        assert_eq!([offset_of!(Capability, card), offset_of!(Capability, capabilities), offset_of!(Capability, device), offset_of!(FormatInfo, code)], [16, 84, 88, 44]);
        assert_eq!([offset_of!(PictureFormat, width), offset_of!(PictureFormat, row), offset_of!(PictureFormat, matrix), offset_of!(PictureFormat, range)], [8, 24, 44, 48]);
        assert_eq!([offset_of!(Buffer, used), offset_of!(Buffer, flags), offset_of!(Buffer, seconds), offset_of!(Buffer, sequence), offset_of!(Buffer, memory), offset_of!(Buffer, offset), offset_of!(Buffer, length)], [8, 12, 24, 56, 60, 64, 72]);
        assert_eq!([offset_of!(Parameters, numerator), offset_of!(SizeInfo, v), offset_of!(IntervalInfo, v)], [12, 12, 20]);
    }

    #[test]
    fn r5_the_best_mode_is_smooth_jpeg_up_to_full_hd() {
        let mode = |format, width, height, fps| Mode { code: 0, format, width, height, fps };
        use Format::*;
        let size = |m: &[Mode]| best(m).map(|m| (m.format, m.width, m.fps));
        // A usual laptop camera.
        let laptop = [mode(Yuyv, 640, 480, Some(30.0)), mode(Yuyv, 1280, 720, Some(10.0)), mode(Jpeg, 640, 480, Some(30.0)), mode(Jpeg, 1280, 720, Some(30.0))];
        assert_eq!(size(&laptop), Some((Jpeg, 1280, Some(30.0))));
        // 4K is too much, and full HD is too slow here.
        let large = [mode(Jpeg, 3840, 2160, Some(30.0)), mode(Jpeg, 1920, 1080, Some(15.0)), mode(Jpeg, 1280, 720, Some(60.0))];
        assert_eq!(size(&large), Some((Jpeg, 1280, Some(60.0))));
        assert_eq!(size(&laptop[..2]), Some((Yuyv, 640, Some(30.0))));
        assert_eq!(size(&[mode(Jpeg, 3840, 2160, None), mode(Jpeg, 2560, 1440, None)]), Some((Jpeg, 2560, None)));
        assert_eq!(size(&[]), None);
    }

    #[test]
    fn r5_plain_pictures_keep_their_colours() {
        // Grey with 128 has no colour, and red in BT.601 is 81, 90, 240.
        let m = |format| Mode { code: 0, format, width: 32, height: 16, fps: None };
        let colors = (YuvRange::Limited, YuvStandardMatrix::Bt601);
        let near = |i: &Image| i.data.as_chunks::<4>().0.iter().all(|p| p[2] > 250 && p[0] < 6 && p[1] < 6);
        let mut out = Image::default();
        // 40 bytes a row: some cameras leave room at the end.
        let yuyv: Vec<u8> = (0..16).flat_map(|_| [81, 90, 81, 240].repeat(16).into_iter().chain([0; 16])).collect();
        to_image(&yuyv, &m(Format::Yuyv), 80, colors, &mut out).unwrap();
        assert!(near(&out));
        let nv12 = [vec![81; 512], [90, 240].repeat(128)].concat();
        to_image(&nv12, &m(Format::Nv12), 32, colors, &mut out).unwrap();
        assert!(near(&out));
        let i420 = [vec![81; 512], vec![90; 128], vec![240; 128]].concat();
        to_image(&i420, &m(Format::I420), 32, colors, &mut out).unwrap();
        assert!(near(&out));
        assert!(to_image(&i420[..700], &m(Format::I420), 32, colors, &mut out).is_err());
    }
}

//! The smallest useful part of Matroska: one video track, written so that a
//! crash at any moment leaves a readable file.
//!
//! Each frame is one `write` call at the end of the file. Sizes that would
//! only be known later are stored as "unknown", which the format allows.

use crate::{Codec, Packet};
use anyhow::{Context, bail, ensure};
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Timestamps count in tenths of a millisecond.
pub const TICK_NS: i64 = 100_000;
/// Block times are 16-bit offsets from their cluster.
const MAX_CLUSTER_TICKS: i64 = 30_000;
const UNKNOWN: [u8; 8] = [1, 255, 255, 255, 255, 255, 255, 255];

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_A966;
const TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const DURATION: u32 = 0x4489;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK: u32 = 0xAE;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63A2;
const VIDEO: u32 = 0xE0;
const WIDTH: u32 = 0xB0;
const HEIGHT: u32 = 0xBA;
const CLUSTER: u32 = 0x1F43_B675;
const CLUSTER_TIME: u32 = 0xE7;
const SIMPLE_BLOCK: u32 = 0xA3;
// These only come from other programs.
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const DISPLAY_WIDTH: u32 = 0x54B0;
const DISPLAY_HEIGHT: u32 = 0x54BA;
const INTERLACED: u32 = 0x9A;
const COLOR: u32 = 0x55B0;

fn id(out: &mut Vec<u8>, id: u32) {
    let b = id.to_be_bytes();
    out.extend(&b[id.leading_zeros() as usize / 8..]);
}

fn element(out: &mut Vec<u8>, name: u32, data: &[u8]) {
    id(out, name);
    out.extend((data.len() as u64 | 1 << 56).to_be_bytes());
    out.extend(data);
}

fn uint(out: &mut Vec<u8>, name: u32, v: u64) {
    element(out, name, &v.to_be_bytes());
}

pub struct MkvWriter {
    file: File,
    duration_at: u64,
    cluster: Option<i64>,
    last: i64,
    buf: Vec<u8>,
}

impl MkvWriter {
    pub fn create(path: &Path, codec: Codec, private: &[u8], width: u32, height: u32) -> anyhow::Result<Self> {
        let mut file = File::create_new(path).with_context(|| format!("cannot create {}", path.display()))?;
        let mut out = vec![];
        let mut head = vec![];
        uint(&mut head, 0x4286, 1); // version
        uint(&mut head, 0x42F7, 1); // read version
        uint(&mut head, 0x42F2, 4); // longest id
        uint(&mut head, 0x42F3, 8); // longest size
        element(&mut head, 0x4282, b"matroska");
        uint(&mut head, 0x4287, 4); // document version
        uint(&mut head, 0x4285, 2); // document read version
        element(&mut out, EBML, &head);
        id(&mut out, SEGMENT);
        out.extend(UNKNOWN);

        let mut info = vec![];
        uint(&mut info, TIMESTAMP_SCALE, TICK_NS as u64);
        element(&mut info, 0x4D80, b"Swoomo"); // muxer
        element(&mut info, 0x5741, b"Swoomo"); // writer
        element(&mut info, DURATION, &0f64.to_be_bytes()); // last, so `finish` can find it
        element(&mut out, INFO, &info);
        let duration_at = out.len() as u64 - 8;

        let mut video = vec![];
        uint(&mut video, WIDTH, width.into());
        uint(&mut video, HEIGHT, height.into());
        let mut track = vec![];
        uint(&mut track, 0xD7, 1); // number
        uint(&mut track, 0x73C5, 1); // unique id
        uint(&mut track, 0x83, 1); // video
        uint(&mut track, 0x9C, 0); // no lacing
        element(&mut track, CODEC_ID, if codec == Codec::H264 { b"V_MPEG4/ISO/AVC" } else { b"V_MJPEG" });
        if !private.is_empty() {
            element(&mut track, CODEC_PRIVATE, private);
        }
        element(&mut track, VIDEO, &video);
        let mut tracks = vec![];
        element(&mut tracks, TRACK, &track);
        element(&mut out, TRACKS, &tracks);
        file.write_all(&out)?;
        Ok(Self { file, duration_at, cluster: None, last: 0, buf: vec![] })
    }

    /// A second handle, so another thread can flush to disk without blocking.
    pub fn sync_handle(&self) -> anyhow::Result<File> {
        Ok(self.file.try_clone()?)
    }

    pub fn write(&mut self, p: &Packet) -> anyhow::Result<()> {
        let tick = p.t / TICK_NS;
        ensure!(tick >= self.last, "frames must be written in order");
        self.last = tick;
        self.buf.clear();
        let start = match self.cluster {
            Some(c) if tick - c < MAX_CLUSTER_TICKS && !p.key => c,
            // JPEG frames are all key frames: start clusters by time only.
            Some(c) if tick - c < MAX_CLUSTER_TICKS / 3 => c,
            _ => {
                id(&mut self.buf, CLUSTER);
                self.buf.extend(UNKNOWN);
                uint(&mut self.buf, CLUSTER_TIME, tick as u64);
                self.cluster = Some(tick);
                tick
            }
        };
        id(&mut self.buf, SIMPLE_BLOCK);
        self.buf.extend(((p.data.len() + 4) as u64 | 1 << 56).to_be_bytes());
        self.buf.push(0x81); // track 1
        self.buf.extend(((tick - start) as i16).to_be_bytes());
        self.buf.push(if p.key { 0x80 } else { 0 });
        self.buf.extend(&p.data);
        self.file.write_all(&self.buf)?;
        Ok(())
    }

    /// Stores the length. The caller decides when to wait for the disk, because
    /// syncing a large file can take seconds.
    pub fn finish(mut self, end_ns: i64) -> anyhow::Result<File> {
        self.file.seek(SeekFrom::Start(self.duration_at))?;
        self.file.write_all(&(end_ns as f64 / TICK_NS as f64).to_be_bytes())?;
        Ok(self.file)
    }
}

/// Where a frame lies in its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameAt {
    /// Nanoseconds since the start of the file.
    pub t: i64,
    /// Decoding can start here.
    pub key: bool,
    at: u64,
    cluster: i64,
}

impl FrameAt {
    /// R17. In a video of another program. Only FFmpeg knows where it lies.
    pub fn elsewhere(t: i64, key: bool) -> Self {
        Self { t, key, at: 0, cluster: 0 }
    }
}

/// Reads files made by `MkvWriter`, including ones cut short by a crash.
pub struct MkvReader {
    file: BufReader<File>,
    left: u64,
    whole: u64,
    cluster: i64,
    pub codec: Codec,
    pub private: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl MkvReader {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::with_buffer(path, 1 << 20)
    }

    fn with_buffer(path: &Path, size: usize) -> anyhow::Result<Self> {
        let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let left = file.metadata()?.len();
        let mut r = Self {
            file: BufReader::with_capacity(size, file),
            left,
            whole: left,
            cluster: 0,
            codec: Codec::Jpeg,
            private: vec![],
            width: 0,
            height: 0,
        };
        let (first, len) = r.header()?.context("the video file is empty")?;
        ensure!(first == EBML, "this is not a Swoomo video file");
        r.skip(len)?;
        ensure!(r.header()?.is_some_and(|h| h.0 == SEGMENT), "this is not a Swoomo video file");
        loop {
            let (name, len) = r.header()?.context("the video file has no track")?;
            if name != TRACKS {
                r.skip(len)?;
                continue;
            }
            ensure!(len < 1 << 20, "bad video file");
            let tracks = r.read(len)?.context("the video file is cut short")?;
            let track = find(&tracks, TRACK).context("the video file has no track")?;
            r.codec = match find(track, CODEC_ID) {
                Some(b"V_MPEG4/ISO/AVC") => Codec::H264,
                Some(b"V_MJPEG") => Codec::Jpeg,
                _ => bail!("unknown video type"),
            };
            r.private = find(track, CODEC_PRIVATE).unwrap_or_default().to_vec();
            let video = find(track, VIDEO).context("the video file has no size")?;
            r.width = number(find(video, WIDTH)) as u32;
            r.height = number(find(video, HEIGHT)) as u32;
            return Ok(r);
        }
    }

    /// All frames of a file, without reading the pictures.
    pub fn frames(path: &Path) -> anyhow::Result<Vec<FrameAt>> {
        // A small buffer, because most of the file is skipped.
        let mut r = Self::with_buffer(path, 4096)?;
        let mut out = vec![];
        loop {
            let at = r.whole - r.left;
            let Some((name, len)) = r.header()? else { break };
            match name {
                CLUSTER => {}
                CLUSTER_TIME => {
                    let Some(d) = r.read(len.min(9))? else { break };
                    r.cluster = number(Some(&d)) as i64;
                }
                _ if len > r.left => break,
                SIMPLE_BLOCK => {
                    ensure!(len >= 4, "bad video file");
                    let Some(d) = r.read(4)? else { break };
                    out.push(FrameAt { t: r.time(&d)?, key: d[3] & 0x80 != 0, at, cluster: r.cluster });
                    r.skip(len - 4)?;
                }
                _ => r.skip(len)?,
            }
        }
        Ok(out)
    }

    /// Goes to a frame of this file, so that `next_packet` returns it.
    pub fn jump(&mut self, to: &FrameAt) -> anyhow::Result<()> {
        ensure!(to.at <= self.whole, "the video file is cut short");
        self.file.seek(SeekFrom::Start(to.at))?;
        (self.left, self.cluster) = (self.whole - to.at, to.cluster);
        Ok(())
    }

    /// Time of a block, from its first four bytes.
    fn time(&self, block: &[u8]) -> anyhow::Result<i64> {
        let offset = i16::from_be_bytes([block[1], block[2]]);
        let t = self.cluster.checked_add(offset.into()).and_then(|t| t.checked_mul(TICK_NS));
        t.context("bad video file")
    }

    /// The next frame, or `None` at the end. A torn last frame counts as the end.
    pub fn next_packet(&mut self) -> anyhow::Result<Option<Packet>> {
        while let Some((name, len)) = self.header()? {
            match name {
                CLUSTER => {}
                CLUSTER_TIME => {
                    let Some(d) = self.read(len.min(9))? else { break };
                    self.cluster = number(Some(&d)) as i64;
                }
                SIMPLE_BLOCK => {
                    let Some(mut d) = self.read(len)? else { break };
                    ensure!(d.len() >= 4, "bad video file");
                    let (t, key) = (self.time(&d)?, d[3] & 0x80 != 0);
                    d.drain(..4);
                    return Ok(Some(Packet { t, key, data: d }));
                }
                _ if len > self.left => break,
                _ => self.skip(len)?,
            }
        }
        Ok(None)
    }

    /// Element id and size. `None` at the end of the file.
    fn header(&mut self) -> anyhow::Result<Option<(u32, u64)>> {
        let Some(name) = self.vint(false)? else { return Ok(None) };
        let Some(len) = self.vint(true)? else { return Ok(None) };
        Ok(Some((name as u32, len)))
    }

    fn vint(&mut self, value: bool) -> anyhow::Result<Option<u64>> {
        let Some(first) = self.read(1)? else { return Ok(None) };
        let extra = first[0].leading_zeros() as u64;
        // A power cut can leave zeros at the end of the file.
        if extra > 7 {
            return Ok(None);
        }
        let start = if value { u64::from(first[0]) & ((1 << (7 - extra)) - 1) } else { first[0].into() };
        let Some(rest) = self.read(extra)? else { return Ok(None) };
        Ok(Some(rest.iter().fold(start, |n, b| n << 8 | u64::from(*b))))
    }

    /// `None` when the file ends first.
    fn read(&mut self, len: u64) -> anyhow::Result<Option<Vec<u8>>> {
        if len > self.left {
            self.left = 0;
            return Ok(None);
        }
        let mut out = Vec::with_capacity(len as usize);
        while (out.len() as u64) < len {
            let chunk = self.file.fill_buf()?;
            if chunk.is_empty() {
                self.left = 0;
                return Ok(None);
            }
            let n = chunk.len().min(len as usize - out.len());
            out.extend(&chunk[..n]);
            self.file.consume(n);
        }
        self.left -= len;
        Ok(Some(out))
    }

    fn skip(&mut self, len: u64) -> anyhow::Result<()> {
        ensure!(len <= self.left, "the video file is cut short");
        self.file.seek_relative(len as i64)?;
        self.left -= len;
        Ok(())
    }
}

/// What a file says about its pictures. Colours have the numbers of H.273, where 2
/// means that nobody knows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Head {
    pub width: u32,
    pub height: u32,
    /// How wide one pixel shows if it is 1.0 high.
    pub pixel: f64,
    pub interlaced: bool,
    pub matrix: u64,
    pub transfer: u64,
    pub primaries: u64,
}

/// R17. Reads a Matroska file while another program is still writing it into a
/// pipe. So it can never go back.
pub struct MkvStream<R> {
    from: BufReader<R>,
    pub head: Head,
    /// Nanoseconds in one step of its clock.
    tick: i64,
    cluster: i64,
}

impl<R: Read> MkvStream<R> {
    /// Reads until the pictures begin.
    pub fn open(from: R) -> anyhow::Result<Self> {
        let mut this = Self {
            from: BufReader::with_capacity(1 << 16, from),
            head: Head { width: 0, height: 0, pixel: 1.0, interlaced: false, matrix: 2, transfer: 2, primaries: 2 },
            tick: 1_000_000,
            cluster: 0,
        };
        loop {
            match this.header()?.context("no picture")? {
                (EBML, len) => this.skip(len)?,
                (SEGMENT, _) => {}
                (INFO, len) => {
                    let info = this.small(len)?;
                    this.tick = find(&info, TIMESTAMP_SCALE).map_or(1_000_000, |v| number(Some(v)) as i64);
                }
                (TRACKS, len) => {
                    let tracks = this.small(len)?;
                    let video = find(&tracks, TRACK).and_then(|t| find(t, VIDEO)).context("no picture")?;
                    let get = |name: u32| find(video, name).map(|v| number(Some(v)));
                    let color = |name: u32| find(video, COLOR).and_then(|c| find(c, name)).map_or(2, |v| number(Some(v)));
                    let (width, height) = (get(WIDTH).unwrap_or(0) as u32, get(HEIGHT).unwrap_or(0) as u32);
                    let shape = |a: Option<u64>, b: Option<u64>| Some(a? as f64 / b.filter(|b| *b > 0)? as f64);
                    let pixel = shape(get(DISPLAY_WIDTH), get(DISPLAY_HEIGHT)).map_or(1.0, |s| s * f64::from(height) / f64::from(width.max(1)));
                    this.head = Head { width, height, pixel, interlaced: get(INTERLACED) == Some(1), matrix: color(0x55B1), transfer: color(0x55BA), primaries: color(0x55BB) };
                    return Ok(this);
                }
                (_, len) => this.skip(len)?,
            }
        }
    }

    /// The time of the next picture and how many bytes it has. All of them must be
    /// read before the next call. None at the end.
    pub fn next_picture(&mut self) -> anyhow::Result<Option<(i64, usize)>> {
        while let Some((name, len)) = self.header()? {
            match name {
                SEGMENT | CLUSTER | BLOCK_GROUP => {}
                CLUSTER_TIME => self.cluster = number(Some(&self.small(len)?)) as i64,
                SIMPLE_BLOCK | BLOCK => {
                    ensure!(len > 4, "the picture is empty");
                    let mut d = [0; 4];
                    self.from.read_exact(&mut d)?;
                    let t = self.cluster.checked_add(i16::from_be_bytes([d[1], d[2]]).into()).and_then(|t| t.checked_mul(self.tick));
                    return Ok(Some((t.context("bad video file")?, usize::try_from(len - 4)?)));
                }
                _ => self.skip(len)?,
            }
        }
        Ok(None)
    }

    pub fn read(&mut self, out: &mut [u8]) -> std::io::Result<()> {
        self.from.read_exact(out)
    }

    fn small(&mut self, len: u64) -> anyhow::Result<Vec<u8>> {
        ensure!(len < 1 << 20, "bad video file");
        let mut out = vec![0; len as usize];
        self.from.read_exact(&mut out)?;
        Ok(out)
    }

    fn skip(&mut self, len: u64) -> anyhow::Result<()> {
        ensure!(std::io::copy(&mut self.from.by_ref().take(len), &mut std::io::sink())? == len, "the video file is cut short");
        Ok(())
    }

    /// Name and size of what comes next. None at the end.
    fn header(&mut self) -> anyhow::Result<Option<(u32, u64)>> {
        let mut first = [0];
        match self.from.read_exact(&mut first) {
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
            r => r?,
        }
        let name = self.vint(first[0], false)?;
        self.from.read_exact(&mut first)?;
        Ok(Some((name as u32, self.vint(first[0], true)?)))
    }

    fn vint(&mut self, first: u8, value: bool) -> anyhow::Result<u64> {
        let extra = first.leading_zeros() as usize;
        ensure!(extra < 8, "bad video file");
        let mut rest = [0; 7];
        self.from.read_exact(&mut rest[..extra])?;
        let start = if value { u64::from(first) & ((1 << (7 - extra)) - 1) } else { first.into() };
        Ok(rest[..extra].iter().fold(start, |n, b| n << 8 | u64::from(*b)))
    }
}

/// First child element called `name`.
fn find(mut data: &[u8], name: u32) -> Option<&[u8]> {
    let vint = |data: &mut &[u8], value: bool| -> Option<u64> {
        let first = *data.first()?;
        let extra = first.leading_zeros() as usize;
        if extra > 7 {
            return None;
        }
        let start = if value { u64::from(first) & ((1 << (7 - extra)) - 1) } else { first.into() };
        let n = data.get(1..=extra)?.iter().fold(start, |n, b| n << 8 | u64::from(*b));
        *data = &data[1 + extra..];
        Some(n)
    };
    loop {
        let this = vint(&mut data, false)?;
        let len = usize::try_from(vint(&mut data, true)?).ok()?;
        let body = data.get(..len)?;
        if this == u64::from(name) {
            return Some(body);
        }
        data = &data[len..];
    }
}

fn number(data: Option<&[u8]>) -> u64 {
    data.unwrap_or_default().iter().take(8).fold(0, |n, b| n << 8 | u64::from(*b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: u32, body: &[u8]) -> Vec<u8> {
        let len = (body.len() as u32 | 0x1000_0000).to_be_bytes();
        let name = name.to_be_bytes();
        [&name[name.iter().take_while(|b| **b == 0).count()..], &len[..], body].concat()
    }

    /// Like `part`, but nobody knows yet how long it will be.
    fn open_part(name: u32, body: &[u8]) -> Vec<u8> {
        [&name.to_be_bytes()[..], &UNKNOWN, body].concat()
    }

    fn block(name: u32, at: i16, picture: &[u8]) -> Vec<u8> {
        part(name, &[&[0x81][..], &at.to_be_bytes(), &[0], picture].concat())
    }

    fn stream() -> Vec<u8> {
        let color = [part(0x55B1, &[9]), part(0x55BA, &[18]), part(0x55BB, &[9])].concat();
        // 720 columns that show as 1024.
        let sizes = [part(WIDTH, &[2, 208]), part(HEIGHT, &[2, 64]), part(DISPLAY_WIDTH, &[4, 0]), part(DISPLAY_HEIGHT, &[2, 64])].concat();
        let video = [part(INTERLACED, &[1]), sizes, part(COLOR, &color)].concat();
        let tracks = part(TRACKS, &part(TRACK, &[part(CODEC_ID, b"V_UNCOMPRESSED"), part(VIDEO, &video)].concat()));
        let first = [part(CLUSTER_TIME, &[0]), block(SIMPLE_BLOCK, 0, b"one"), block(SIMPLE_BLOCK, 40, b"two!")].concat();
        let second = [part(CLUSTER_TIME, &[39, 16]), part(BLOCK_GROUP, &block(BLOCK, -20, b"three")), block(SIMPLE_BLOCK, 25, b"4")].concat();
        let info = part(INFO, &part(TIMESTAMP_SCALE, &[15, 66, 64]));
        // Something that nobody here knows, between the others.
        let strange = part(0xEC, &[7; 300]);
        [part(EBML, b"what kind of file"), open_part(SEGMENT, &[strange.clone(), info, tracks, strange].concat()), open_part(CLUSTER, &first), part(CLUSTER, &second)].concat()
    }

    type Pictures = Vec<(i64, Vec<u8>)>;

    fn read(from: &[u8]) -> anyhow::Result<(Head, Pictures)> {
        let (mut s, mut all) = (MkvStream::open(from)?, vec![]);
        while let Some((t, len)) = s.next_picture()? {
            ensure!(len < 1000, "far too large");
            let mut picture = vec![0; len];
            s.read(&mut picture)?;
            all.push((t / 1_000_000, picture));
        }
        Ok((s.head, all))
    }

    #[test]
    fn r17_pictures_come_out_of_a_pipe() {
        let all = stream();
        let (head, pictures) = read(&all).unwrap();
        assert_eq!((head.width, head.height, head.interlaced), (720, 576, true));
        assert_eq!((head.matrix, head.transfer, head.primaries), (9, 18, 9));
        assert!((head.pixel - 1024.0 / 720.0).abs() < 1e-9, "{}", head.pixel);
        let wanted: Pictures = [(0, &b"one"[..]), (40, b"two!"), (9980, b"three"), (10025, b"4")].map(|(t, p)| (t, p.to_vec())).into();
        assert_eq!(pictures, wanted);
        let empty = [&all[..], &block(SIMPLE_BLOCK, 30, b"")].concat();
        assert!(read(&empty).is_err_and(|e| e.to_string() == "the picture is empty"));
    }

    /// The other program can end at any moment, and what it says can be nonsense.
    #[test]
    fn r17_a_broken_pipe_is_an_error_and_no_crash() {
        let all = stream();
        let whole = read(&all).unwrap().1;
        for n in 0..all.len() {
            match read(&all[..n]) {
                Ok((_, some)) => assert!(whole.starts_with(&some) && some.len() < whole.len(), "cut at {n}"),
                Err(e) => assert!(!e.to_string().is_empty()),
            }
        }
        let mut seed = 7u64;
        for _ in 0..20_000 {
            let mut bad = all.clone();
            for _ in 0..3 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                let at = (seed >> 33) as usize % bad.len();
                bad[at] = (seed >> 24) as u8;
            }
            let _ = read(&bad);
        }
        assert!(read(b"").is_err_and(|e| e.to_string() == "no picture"));
    }
}

//! Encodes one section's pictures and writes them in order.

use crate::disk::{LateFile, Later};
use anyhow::{Context, anyhow};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use swoomo_capture::Frame;
use swoomo_media::{Codec, H264Encoder, H264Settings, JpegEncoder, MkvWriter, Packet, Picture, TICK_NS};

const QP: i32 = 24;
const JPEG_QUALITY: i32 = 90;

fn picture(f: &Frame) -> Picture<'_> {
    Picture { data: f.data(), stride: f.stride, width: f.width, height: f.height }
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get()).min(4)
}

struct Encoded {
    number: u64,
    t: i64,
    data: anyhow::Result<Vec<u8>>,
}

/// JPEG threads. Each picture is independent, so they work side by side.
pub struct JpegPool {
    jobs: Sender<(u64, i64, Frame)>,
    done: Receiver<Encoded>,
}

impl JpegPool {
    pub fn new() -> anyhow::Result<Self> {
        let (jobs, inbox) = channel::<(u64, i64, Frame)>();
        let (tx, done) = channel();
        let inbox = Arc::new(Mutex::new(inbox));
        for _ in 0..threads() {
            let (inbox, tx, mut e) = (inbox.clone(), tx.clone(), JpegEncoder::new(JPEG_QUALITY)?);
            std::thread::Builder::new().name("jpeg".into()).spawn(move || {
                loop {
                    let job = crate::lock(&inbox).recv();
                    let Ok((number, t, f)) = job else { break };
                    let data = e.encode(&picture(&f));
                    drop(f); // gives the buffer back before the disk is involved
                    if tx.send(Encoded { number, t, data }).is_err() {
                        break;
                    }
                }
            })?;
        }
        Ok(Self { jobs, done })
    }
}

enum Codecs {
    H264(Box<H264Encoder>),
    /// Next number to hand out and to write, and pictures that came back early.
    Jpeg { pool: JpegPool, sent: u64, written: u64, early: BTreeMap<u64, Encoded> },
}

/// The video file of one section.
pub struct Video {
    pub start: i64,
    pub width: u32,
    pub height: u32,
    codecs: Codecs,
    path: PathBuf,
    file: Option<LateFile<MkvWriter>>,
    later: Later,
    last: i64,
    /// Size of the file.
    pub bytes: u64,
}

/// An H.264 encoder that is ready to go.
pub struct Spare {
    encoder: H264Encoder,
    size: (u32, u32),
}

impl Spare {
    pub fn new(f: &Frame) -> anyhow::Result<Self> {
        let (width, height) = (f.width, f.height);
        let s = H264Settings { width, height, fps: 60.0, qp: QP, threads: threads() as u16, careful: false };
        Ok(Self { encoder: H264Encoder::new(s)?, size: (width, height) })
    }

    pub fn fits(&self, f: &Frame) -> bool {
        self.size == (f.width, f.height)
    }
}

impl Video {
    /// Uses JPEG when given its threads, otherwise H.264.
    pub fn new(
        later: Later,
        path: PathBuf,
        start: i64,
        first: &Frame,
        jpeg: Option<JpegPool>,
        spare: Option<Spare>,
    ) -> anyhow::Result<Self> {
        let codecs = match (jpeg, spare) {
            (Some(pool), _) => Codecs::Jpeg { pool, sent: 0, written: 0, early: BTreeMap::new() },
            (None, Some(s)) if s.fits(first) => Codecs::H264(Box::new(s.encoder)),
            (None, _) => Codecs::H264(Box::new(Spare::new(first)?.encoder)),
        };
        Ok(Self { start, width: first.width, height: first.height, codecs, path, file: None, later, last: -TICK_NS, bytes: 0 })
    }

    pub fn is_jpeg(&self) -> bool {
        matches!(self.codecs, Codecs::Jpeg { .. })
    }

    pub fn add(&mut self, f: Frame) -> anyhow::Result<()> {
        // Times must rise, also when the first picture is older than the section.
        // The file must show them apart, too.
        let t = (f.t - self.start).max(0).max(self.last + TICK_NS);
        self.last = t;
        if let Codecs::H264(e) = &mut self.codecs {
            let (data, key) = e.encode(&picture(&f), t)?;
            drop(f);
            let private = e.private().to_vec();
            self.write(Codec::H264, &private, Packet { t, key, data });
            return Ok(());
        }
        if let Codecs::Jpeg { pool, sent, .. } = &mut self.codecs {
            pool.jobs.send((*sent, t, f)).map_err(|_| anyhow!("the JPEG threads stopped"))?;
            *sent += 1;
        }
        self.collect(false)
    }

    /// Writes finished JPEG pictures. With `all`, waits for every one.
    pub fn collect(&mut self, all: bool) -> anyhow::Result<()> {
        loop {
            let Codecs::Jpeg { pool, sent, written, early } = &mut self.codecs else { return Ok(()) };
            if let Some(e) = early.remove(written) {
                *written += 1;
                let data = e.data?;
                self.write(Codec::Jpeg, &[], Packet { t: e.t, key: true, data });
                continue;
            }
            if written == sent {
                return Ok(());
            }
            let e = if all {
                pool.done.recv().context("the JPEG threads stopped")?
            } else {
                match pool.done.try_recv() {
                    Ok(e) => e,
                    Err(_) => return Ok(()),
                }
            };
            early.insert(e.number, e);
        }
    }

    fn write(&mut self, codec: Codec, private: &[u8], p: Packet) {
        let file = match &mut self.file {
            Some(f) => f,
            None => {
                let (path, private, width, height) = (self.path.clone(), private.to_vec(), self.width, self.height);
                let make = move || MkvWriter::create(&path, codec, &private, width, height);
                self.file.insert(self.later.create(make, MkvWriter::sync_handle))
            }
        };
        self.bytes += p.data.len() as u64;
        file.run(p.data.len(), move |f| f.write(&p));
    }

    /// Returns the JPEG threads, if any, for the next section.
    pub fn finish(mut self, end: i64) -> anyhow::Result<Option<JpegPool>> {
        self.collect(true)?;
        if let Some(f) = self.file.take() {
            let length = end - self.start;
            f.finish(move |f| f.finish(length));
        }
        Ok(match self.codecs {
            Codecs::H264(_) => None,
            Codecs::Jpeg { pool, .. } => Some(pool),
        })
    }
}

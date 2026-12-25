//! Video encoding for recordings and export.
//!
//! OpenH264 makes small files and is fast enough for normal desktop work.
//! x264 makes smaller files still, for exports.
//! JPEG makes large files, but its speed barely depends on the picture, so it
//! takes over when H.264 cannot keep up. `docs/decisions.md` has the numbers.

mod foreign;
mod h264;
mod hdr;
mod hide;
mod jpeg;
mod mkv;
mod x264;
mod yuv;

pub use foreign::{Colors, Foreign, ForeignReader, complaint, look_at};
pub use h264::{H264Decoder, H264Encoder, H264Settings};
pub use hide::{Hide, Mask};
pub use jpeg::{JpegDecoder, JpegEncoder};
pub use mkv::{FrameAt, Head, MkvReader, MkvStream, MkvWriter, TICK_NS};
pub use x264::{X264, X264Settings};
pub use yuv::{Yuv, bgrx_to_yuv};

use anyhow::ensure;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    Jpeg,
}

/// A borrowed BGRx picture, as both X11 and the portal deliver it.
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    pub data: &'a [u8],
    pub stride: usize,
    pub width: u32,
    pub height: u32,
}

impl Picture<'_> {
    fn check(&self) -> anyhow::Result<()> {
        let row = self.width as usize * 4;
        ensure!(self.width > 0 && self.height > 0 && self.width <= 16384 && self.height <= 16384, "bad picture size");
        ensure!(
            self.stride >= row && self.data.len() >= self.stride * (self.height as usize - 1) + row,
            "picture data is too short"
        );
        Ok(())
    }
}

/// An owned BGRx picture without row padding.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Image {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Image {
    pub fn as_picture(&self) -> Picture<'_> {
        Picture { data: &self.data, stride: self.width as usize * 4, width: self.width, height: self.height }
    }

    /// `k` times smaller each way, with even sizes.
    fn smaller(&self, k: usize, out: &mut Self) -> anyhow::Result<()> {
        self.as_picture().check()?;
        ensure!((1..=16).contains(&k), "bad factor");
        let small = |v: u32| (v as usize).div_ceil(k).next_multiple_of(2);
        let (width, height) = (small(self.width), small(self.height));
        out.resize(width as u32, height as u32);
        yuv::squares::<4>(&self.data, (self.width as usize, self.height as usize), self.width as usize * 4, k, &mut out.data, (width, height), width * 4, &mut vec![]);
        Ok(())
    }

    fn resize(&mut self, width: u32, height: u32) {
        (self.width, self.height) = (width, height);
        self.data.resize(width as usize * height as usize * 4, 0);
    }
}

/// One encoded frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    /// Nanoseconds since the start of its file.
    pub t: i64,
    /// Decoding can start here.
    pub key: bool,
    pub data: Vec<u8>,
}

/// A decoded picture, in the form its codec gives.
#[derive(Clone, PartialEq, Eq)]
pub enum Frame {
    Yuv(Yuv),
    Bgrx(Image),
}

impl Default for Frame {
    fn default() -> Self {
        Self::Bgrx(Image::default())
    }
}

impl Frame {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Self::Yuv(p) => (p.width, p.height),
            Self::Bgrx(p) => (p.width, p.height),
        }
    }

    /// E21. `k` times smaller each way.
    pub fn smaller(&self, k: usize, out: &mut Self) -> anyhow::Result<()> {
        match self {
            Self::Yuv(p) => {
                if !matches!(out, Self::Yuv(_)) {
                    *out = Self::Yuv(Yuv::default());
                }
                let Self::Yuv(out) = out else { return Ok(()) };
                p.smaller(k, out)
            }
            Self::Bgrx(p) => {
                if !matches!(out, Self::Bgrx(_)) {
                    *out = Self::default();
                }
                let Self::Bgrx(out) = out else { return Ok(()) };
                p.smaller(k, out)
            }
        }
    }

    pub fn check(&self) -> anyhow::Result<()> {
        match self {
            Self::Yuv(p) => p.check(),
            Self::Bgrx(p) => p.as_picture().check(),
        }
    }
}

/// Decodes either codec.
pub enum Decoder {
    H264(H264Decoder, Yuv),
    Jpeg(JpegDecoder),
}

impl Decoder {
    /// `private` is the codec data stored in the recording file.
    pub fn new(codec: Codec, private: &[u8]) -> anyhow::Result<Self> {
        Ok(match codec {
            Codec::H264 => Self::H264(H264Decoder::new(private)?, Yuv::default()),
            Codec::Jpeg => Self::Jpeg(JpegDecoder::new()?),
        })
    }

    /// Gives BGRx for either codec.
    pub fn decode(&mut self, data: &[u8], out: &mut Image) -> anyhow::Result<()> {
        match self {
            Self::H264(d, yuv) => {
                d.decode(data, yuv)?;
                yuv.to_image(out)
            }
            Self::Jpeg(d) => d.decode(data, out),
        }
    }

    /// Faster, because it converts nothing.
    pub fn decode_frame(&mut self, data: &[u8], out: &mut Frame) -> anyhow::Result<()> {
        match self {
            Self::H264(d, _) => {
                if !matches!(out, Frame::Yuv(_)) {
                    *out = Frame::Yuv(Yuv::default());
                }
                if let Frame::Yuv(p) = out {
                    d.decode(data, p)?;
                }
            }
            Self::Jpeg(d) => {
                if !matches!(out, Frame::Bgrx(_)) {
                    *out = Frame::default();
                }
                if let Frame::Bgrx(p) = out {
                    d.decode(data, p)?;
                }
            }
        }
        Ok(())
    }
}

//! Video encoding for recordings and export.
//!
//! OpenH264 makes small files and is fast enough for normal desktop work.
//! JPEG makes large files, but its speed barely depends on the picture, so it
//! takes over when H.264 cannot keep up. `docs/decisions.md` has the numbers.

mod h264;
mod jpeg;
mod mkv;

pub use h264::{H264Decoder, H264Encoder, H264Settings};
pub use jpeg::{JpegDecoder, JpegEncoder};
pub use mkv::{MkvReader, MkvWriter};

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

/// Decodes either codec into BGRx.
pub enum Decoder {
    H264(H264Decoder),
    Jpeg(JpegDecoder),
}

impl Decoder {
    /// `private` is the codec data stored in the recording file.
    pub fn new(codec: Codec, private: &[u8]) -> anyhow::Result<Self> {
        Ok(match codec {
            Codec::H264 => Self::H264(H264Decoder::new(private)?),
            Codec::Jpeg => Self::Jpeg(JpegDecoder::new()?),
        })
    }

    pub fn decode(&mut self, data: &[u8], out: &mut Image) -> anyhow::Result<()> {
        match self {
            Self::H264(d) => d.decode(data, out),
            Self::Jpeg(d) => d.decode(data, out),
        }
    }
}

use crate::{Image, Picture};
use anyhow::ensure;
use turbojpeg::{Compressor, Decompressor, Image as Raw, PixelFormat, Subsamp};

/// One JPEG per frame. Frames are independent, so several of these can work
/// side by side, each on its own thread.
pub struct JpegEncoder(Compressor);

impl JpegEncoder {
    pub fn new(quality: i32) -> anyhow::Result<Self> {
        let mut inner = Compressor::new()?;
        inner.set_quality(quality)?;
        inner.set_subsamp(Subsamp::Sub2x2)?;
        Ok(Self(inner))
    }

    pub fn encode(&mut self, p: &Picture) -> anyhow::Result<Vec<u8>> {
        p.check()?;
        let raw = Raw {
            pixels: p.data,
            width: p.width as usize,
            pitch: p.stride,
            height: p.height as usize,
            format: PixelFormat::BGRX,
        };
        Ok(self.0.compress_to_owned(raw)?.to_vec())
    }
}

pub struct JpegDecoder(Decompressor);

impl JpegDecoder {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self(Decompressor::new()?))
    }

    pub fn decode(&mut self, data: &[u8], out: &mut Image) -> anyhow::Result<()> {
        let h = self.0.read_header(data)?;
        ensure!(h.width <= 16384 && h.height <= 16384, "picture is too large");
        out.resize(h.width as u32, h.height as u32);
        let raw =
            Raw { pixels: &mut out.data[..], width: h.width, pitch: h.width * 4, height: h.height, format: PixelFormat::BGRX };
        Ok(self.0.decompress(data, raw)?)
    }
}

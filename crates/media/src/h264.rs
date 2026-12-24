//! OpenH264, called directly. FFmpeg's wrapper hides the fast settings and
//! was slower at four times the CPU.

use crate::{Picture, Yuv, yuv as colors};
use anyhow::{Context, bail, ensure};
use openh264_sys2::*;
use std::ptr;
use yuv::YuvPlanarImageMut;

/// The copy built into the program. Loading Cisco's own copy instead, which
/// their patent licence covers, only needs a change here.
fn api() -> DynamicAPI {
    DynamicAPI::from_source()
}

const START: [u8; 4] = [0, 0, 0, 1];

#[derive(Debug, Clone, Copy)]
pub struct H264Settings {
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    /// Lower looks better and makes larger files.
    pub qp: i32,
    pub threads: u16,
    /// Smaller files for more work. For export, not recording.
    pub careful: bool,
}

pub struct H264Encoder {
    raw: *mut ISVCEncoder,
    yuv: YuvPlanarImageMut<'static, u8>,
    /// Holds a copy when the size is odd, because H.264 needs even sizes.
    padded: Vec<u8>,
    settings: H264Settings,
    private: Vec<u8>,
}

// The encoder has no thread affinity; `&mut self` keeps calls one at a time.
unsafe impl Send for H264Encoder {}

impl H264Encoder {
    /// Two seconds from one whole picture to the next.
    pub fn new(s: H264Settings) -> anyhow::Result<Self> {
        Self::with(s, (s.fps * 2.0) as u32, true)
    }

    /// E21. For pictures that must be quick to read, in any order. Many are
    /// whole, which makes them large, but a jump reads only from the last one
    /// on. The edges of blocks are not smoothed: reading takes less time then.
    pub fn for_jumps(s: H264Settings, every: u32) -> anyhow::Result<Self> {
        Self::with(s, every, false)
    }

    fn with(s: H264Settings, every: u32, smooth: bool) -> anyhow::Result<Self> {
        ensure!(s.width >= 16 && s.height >= 16, "the picture is too small to record");
        let (w, h) = (s.width.next_multiple_of(2), s.height.next_multiple_of(2));
        let mut raw = ptr::null_mut();
        // SAFETY: plain C calls on a handle owned by the returned value.
        unsafe {
            ensure!(api().WelsCreateSVCEncoder(&mut raw) == 0 && !raw.is_null(), "cannot start the H.264 encoder");
            let this = Self {
                raw,
                yuv: colors::planes(w, h),
                padded: vec![],
                settings: s,
                private: vec![],
            };
            let v = &**raw;
            let mut quiet = WELS_LOG_QUIET;
            v.SetOption.context("broken H.264 encoder")?(raw, ENCODER_OPTION_TRACE_LEVEL, ptr::from_mut(&mut quiet).cast());
            let mut p = SEncParamExt::default();
            v.GetDefaultParams.context("broken H.264 encoder")?(raw, &mut p);
            p.iUsageType = CAMERA_VIDEO_REAL_TIME; // the "screen content" mode is slower
            (p.iPicWidth, p.iPicHeight, p.fMaxFrameRate) = (w as i32, h as i32, s.fps);
            p.iComplexityMode = if s.careful { MEDIUM_COMPLEXITY } else { LOW_COMPLEXITY };
            p.iEntropyCodingModeFlag = s.careful.into();
            p.uiIntraPeriod = every;
            p.iMultipleThreadIdc = s.threads;
            p.iLoopFilterDisableIdc = i32::from(!smooth);
            p.iRCMode = RC_OFF_MODE;
            // Every key frame must match the one header stored in the file.
            p.eSpsPpsIdStrategy = CONSTANT_ID;
            p.bEnableFrameSkip = false;
            p.bEnableDenoise = false;
            p.bEnableBackgroundDetection = false;
            p.bEnableAdaptiveQuant = false;
            p.bEnableSceneChangeDetect = false;
            let l = &mut p.sSpatialLayers[0];
            (l.iVideoWidth, l.iVideoHeight, l.fFrameRate, l.iDLayerQp) = (w as i32, h as i32, s.fps, s.qp);
            if s.careful {
                l.uiProfileIdc = PRO_HIGH;
            }
            l.sSliceArgument.uiSliceMode = SM_FIXEDSLCNUM_SLICE;
            l.sSliceArgument.uiSliceNum = s.threads.into();
            // Say which colours these are (BT.709), or players guess wrong.
            l.bVideoSignalTypePresent = true;
            l.uiVideoFormat = 5;
            l.bColorDescriptionPresent = true;
            (l.uiColorPrimaries, l.uiTransferCharacteristics, l.uiColorMatrix) = (1, 1, 1);
            let r = v.InitializeExt.context("broken H.264 encoder")?(raw, &p);
            ensure!(r == 0, "the H.264 encoder rejected {}x{} (error {r})", s.width, s.height);
            Ok(this)
        }
    }

    /// The next picture will be a whole one.
    pub fn whole_next(&mut self) -> anyhow::Result<()> {
        // SAFETY: a plain C call on the handle that `self` owns.
        let r = unsafe { (**self.raw).ForceIntraFrame.context("broken H.264 encoder")?(self.raw, true) };
        ensure!(r == 0, "the H.264 encoder failed (error {r})");
        Ok(())
    }

    /// Data for the file header (avcC). Known after the first frame.
    pub fn private(&self) -> &[u8] {
        &self.private
    }

    /// Returns the frame as length-prefixed units, and whether it is a key frame.
    pub fn encode(&mut self, p: &Picture, t_ns: i64) -> anyhow::Result<(Vec<u8>, bool)> {
        p.check()?;
        ensure!((p.width, p.height) == (self.settings.width, self.settings.height), "the picture size changed");
        let (w, h) = (self.yuv.width as usize, self.yuv.height as usize);
        let (data, stride) = if (w, h) == (p.width as usize, p.height as usize) {
            (p.data, p.stride)
        } else {
            pad(p, w, h, &mut self.padded);
            (&self.padded[..], w * 4)
        };
        colors::to_planes(&Picture { data, stride, width: w as u32, height: h as u32 }, &mut self.yuv)?;
        let strides = [self.yuv.y_stride, self.yuv.u_stride, self.yuv.v_stride];
        let planes = [self.yuv.y_plane.borrow(), self.yuv.u_plane.borrow(), self.yuv.v_plane.borrow()].map(<[u8]>::as_ptr);
        // SAFETY: the planes belong to `self` and have the encoder's size.
        unsafe { self.encode_planes(planes, strides, t_ns) }
    }

    /// The same for a picture that is already in the video's format.
    pub fn encode_yuv(&mut self, p: &Yuv, t_ns: i64) -> anyhow::Result<(Vec<u8>, bool)> {
        p.check()?;
        ensure!((p.width, p.height) == (self.yuv.width, self.yuv.height), "the picture size changed");
        let (light, color) = p.planes();
        let planes = [light, color, &color[p.width as usize / 2..]].map(<[u8]>::as_ptr);
        // SAFETY: `check` made sure that every row is there.
        unsafe { self.encode_planes(planes, [p.width; 3], t_ns) }
    }

    /// The planes must hold a whole picture of the encoder's size.
    unsafe fn encode_planes(&mut self, planes: [*const u8; 3], strides: [u32; 3], t_ns: i64) -> anyhow::Result<(Vec<u8>, bool)> {
        let mut src = SSourcePicture { iColorFormat: videoFormatI420, ..Default::default() };
        (src.iPicWidth, src.iPicHeight, src.uiTimeStamp) = (self.yuv.width as i32, self.yuv.height as i32, t_ns / 1_000_000);
        for i in 0..3 {
            // The encoder only reads them.
            (src.pData[i], src.iStride[i]) = (planes[i].cast_mut(), strides[i] as i32);
        }
        let mut info = SFrameBSInfo::default();
        // SAFETY: the planes outlive the call. The output belongs to the
        // encoder until the next call, and is copied before that.
        unsafe {
            let v = &**self.raw;
            let r = v.EncodeFrame.context("broken H.264 encoder")?(self.raw, &src, &mut info);
            ensure!(r == 0, "the H.264 encoder failed (error {r})");
            let mut out = Vec::with_capacity(info.iFrameSizeInBytes as usize);
            let (mut sps, mut pps) = (None, None);
            for l in &info.sLayerInfo[..info.iLayerNum as usize] {
                let mut at = l.pBsBuf.cast_const();
                for i in 0..l.iNalCount as usize {
                    let len = *l.pNalLengthInByte.add(i) as usize;
                    let nal = std::slice::from_raw_parts(at, len);
                    at = at.add(len);
                    let nal = nal.strip_prefix(&START).or(nal.strip_prefix(&START[1..])).context("bad H.264 output")?;
                    match nal.first().map(|b| b & 31) {
                        Some(7) => sps = Some(nal.to_vec()),
                        Some(8) => pps = Some(nal.to_vec()),
                        Some(_) => {
                            out.extend((nal.len() as u32).to_be_bytes());
                            out.extend(nal);
                        }
                        None => bail!("empty H.264 unit"),
                    }
                }
            }
            if let (Some(sps), Some(pps)) = (sps, pps)
                && self.private.is_empty()
            {
                self.private = avcc(&sps, &pps)?;
            }
            Ok((out, info.eFrameType == videoFrameTypeIDR))
        }
    }
}

impl Drop for H264Encoder {
    fn drop(&mut self) {
        // SAFETY: the handle came from WelsCreateSVCEncoder and is used once.
        unsafe {
            if let Some(f) = (**self.raw).Uninitialize {
                f(self.raw);
            }
            api().WelsDestroySVCEncoder(self.raw);
        }
    }
}

/// Repeats the last column and row to reach an even size.
fn pad(p: &Picture, w: usize, h: usize, out: &mut Vec<u8>) {
    out.clear();
    let row = p.width as usize * 4;
    for y in 0..h {
        let y = y.min(p.height as usize - 1);
        let line = &p.data[y * p.stride..][..row];
        out.extend(line);
        for _ in p.width as usize..w {
            out.extend(&line[row - 4..]);
        }
    }
}

fn avcc(sps: &[u8], pps: &[u8]) -> anyhow::Result<Vec<u8>> {
    ensure!(sps.len() > 3 && sps.len() < 1 << 16 && pps.len() < 1 << 16, "bad H.264 header");
    let mut out = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    out.extend((sps.len() as u16).to_be_bytes());
    out.extend(sps);
    out.push(1);
    out.extend((pps.len() as u16).to_be_bytes());
    out.extend(pps);
    if sps[1] == 100 {
        out.extend([0xfd, 0xf8, 0xf8, 0]); // High profile adds: 4:2:0, 8 bit
    }
    Ok(out)
}

/// Reads one length-prefixed unit.
fn unit<'a>(data: &mut &'a [u8], prefix: usize) -> anyhow::Result<&'a [u8]> {
    let (len, rest) = data.split_at_checked(prefix).context("H.264 data is cut short")?;
    let len = len.iter().fold(0usize, |n, b| n << 8 | usize::from(*b));
    let (unit, rest) = rest.split_at_checked(len).context("H.264 data is cut short")?;
    *data = rest;
    Ok(unit)
}

pub struct H264Decoder {
    raw: *mut ISVCDecoder,
    /// Header units with start codes, sent before the first frame.
    head: Vec<u8>,
    buf: Vec<u8>,
}

unsafe impl Send for H264Decoder {}

impl H264Decoder {
    pub fn new(private: &[u8]) -> anyhow::Result<Self> {
        let mut head = vec![];
        let mut rest = private.get(6..).context("bad H.264 header")?;
        for part in 0..2 {
            if part == 1 {
                rest = rest.get(1..).context("bad H.264 header")?;
            }
            head.extend(START);
            head.extend(unit(&mut rest, 2)?);
        }
        let mut raw = ptr::null_mut();
        // SAFETY: plain C calls on a handle owned by the returned value.
        unsafe {
            ensure!(api().WelsCreateDecoder(&mut raw) == 0 && !raw.is_null(), "cannot start the H.264 decoder");
            let this = Self { raw, head, buf: vec![] };
            let mut quiet = WELS_LOG_QUIET;
            (**raw).SetOption.context("broken H.264 decoder")?(raw, DECODER_OPTION_TRACE_LEVEL, ptr::from_mut(&mut quiet).cast());
            let mut p = SDecodingParam::default();
            p.sVideoProperty.eVideoBsType = VIDEO_BITSTREAM_AVC;
            let r = (**raw).Initialize.context("broken H.264 decoder")?(raw, &p);
            ensure!(r == 0, "cannot start the H.264 decoder (error {r})");
            Ok(this)
        }
    }

    pub fn decode(&mut self, data: &[u8], out: &mut Yuv) -> anyhow::Result<()> {
        self.buf.clear();
        self.buf.append(&mut self.head);
        let mut data = data;
        while !data.is_empty() {
            let u = unit(&mut data, 4)?;
            self.buf.extend(START);
            self.buf.extend(u);
        }
        let mut planes = [ptr::null_mut(); 3];
        let mut info = SBufferInfo::default();
        // SAFETY: the decoder's planes stay valid until the next call. Sizes
        // and strides come from the decoder itself.
        unsafe {
            let f = (**self.raw).DecodeFrameNoDelay.context("broken H.264 decoder")?;
            let r = f(self.raw, self.buf.as_ptr(), self.buf.len() as i32, planes.as_mut_ptr(), &mut info);
            ensure!(r == 0, "cannot decode this frame (error {r})");
            ensure!(info.iBufferStatus == 1 && planes.iter().all(|p| !p.is_null()), "the decoder returned no picture");
            let b = info.UsrData.sSystemBuffer;
            let (w, h) = (b.iWidth as u32, b.iHeight as u32);
            ensure!(w > 1 && h > 1, "the decoder returned no picture");
            let (ys, cs) = (b.iStride[0] as usize, b.iStride[1] as usize);
            let half = (h / 2) as usize;
            let planes = [
                std::slice::from_raw_parts(planes[0], ys * (h as usize - 1) + w as usize),
                std::slice::from_raw_parts(planes[1], cs * (half - 1) + w as usize / 2),
                std::slice::from_raw_parts(planes[2], cs * (half - 1) + w as usize / 2),
            ];
            colors::from_planes(planes, [ys, cs, cs], (w, h), out)
        }
    }
}

impl Drop for H264Decoder {
    fn drop(&mut self) {
        // SAFETY: the handle came from WelsCreateDecoder and is used once.
        unsafe {
            if let Some(f) = (**self.raw).Uninitialize {
                f(self.raw);
            }
            api().WelsDestroyDecoder(self.raw);
        }
    }
}

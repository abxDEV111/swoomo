//! R17. Pictures of videos that Swoomo did not make, such as MP4, MOV, MKV and
//! WebM files. FFmpeg reads them, in a program of its own: it knows all these
//! formats, and a damaged file cannot harm this program. The pictures come
//! through a pipe, with their times, and already in our colours and one size.

use crate::Yuv;
use crate::hdr::{Curve, table};
use crate::mkv::{Head, MkvStream};
use anyhow::{Context, bail, ensure};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

/// Pictures that wait for being shown. More would only cost memory.
const WAITING: usize = 3;
/// The pipe counts in whole milliseconds, and a file mostly does not.
const NEAR_NS: i64 = 1_000_000;
/// Nobody asks again before that, also if there is no time left.
const LEAST: Duration = Duration::from_millis(2);
const CANCELLED: &str = "cancelled";

/// What the colours of a video mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    /// The file says it.
    Said,
    /// Those of old television.
    Bt601,
    /// The same as ours.
    Bt709,
    /// Much brighter and stronger ones, as new phones have them.
    Hlg,
    /// The same, as films have them.
    Pq,
}

/// A video, and how to read it.
#[derive(Debug, Clone, PartialEq)]
pub struct Foreign {
    pub ffmpeg: PathBuf,
    pub path: PathBuf,
    /// Every picture gets this size. Both are even.
    pub width: u32,
    pub height: u32,
    pub colors: Colors,
    /// Each picture has two moments, line by line, as in old television.
    pub interlaced: bool,
}

impl Foreign {
    fn filters(&self) -> String {
        let (w, h) = (self.width, self.height);
        let lines = if self.interlaced { "bwdif=mode=send_frame:deint=interlaced," } else { "" };
        let (from, to) = match self.colors {
            Colors::Said => ("auto", "bt709"),
            Colors::Bt601 => ("bt601", "bt709"),
            Colors::Bt709 => ("bt709", "bt709"),
            Colors::Hlg | Colors::Pq => ("auto", "bt2020nc"),
        };
        // An odd size loses a line. Fitting it would make every line soft.
        format!("{lines}crop=floor(iw/2)*2:floor(ih/2)*2:0:0,scale={w}:{h}:in_color_matrix={from}:out_color_matrix={to}:out_range=tv")
    }

    /// How its light becomes ours, if a usual screen cannot show it.
    fn curve(&self) -> Option<Curve> {
        match self.colors {
            Colors::Hlg => Some(Curve::Hlg),
            Colors::Pq => Some(Curve::Pq),
            _ => None,
        }
    }
}

/// What the first picture says about a video. Turned videos are upright here.
/// `go_on` is asked all the time, because a file can lie on a disk that hangs.
pub fn look_at(ffmpeg: &Path, path: &Path, go_on: &mut dyn FnMut() -> bool) -> anyhow::Result<Head> {
    let mut child = command(ffmpeg, path, None, 1).args(["-frames:v", "1"]).args(out(false)).stderr(Stdio::piped()).spawn().context("cannot start FFmpeg")?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let (head, why) = std::thread::scope(|scope| {
        // Both at once. If nobody reads one of them, FFmpeg waits for ever.
        let why = scope.spawn(|| err.map(complaint));
        // The size is all that is of interest, and not the picture.
        let head = scope.spawn(|| out.context("no pipe").and_then(MkvStream::open).map(|s| s.head));
        let mut wanted = true;
        while !head.is_finished() && wanted {
            std::thread::sleep(Duration::from_millis(4));
            wanted = go_on();
        }
        let _ = child.kill();
        let head = if wanted { head.join().unwrap_or_else(|_| Err(anyhow::anyhow!("bad video file"))) } else { Err(anyhow::anyhow!(CANCELLED)) };
        (head, why.join().ok().flatten().unwrap_or_default())
    });
    child.wait()?;
    match head {
        Err(e) if e.to_string() == CANCELLED => Err(e),
        Ok(h) if h.width > 0 && h.height > 0 => Ok(h),
        _ => bail!("{}", why.lines().next().unwrap_or("no picture")),
    }
}

/// What a program complains about, to its end. Only the beginning is kept, because
/// a damaged file can cause endless complaints.
pub fn complaint(mut from: impl Read) -> String {
    let mut first = vec![];
    let _ = from.by_ref().take(10_000).read_to_end(&mut first);
    let _ = std::io::copy(&mut from, &mut std::io::sink());
    String::from_utf8_lossy(&first).into_owned()
}

/// HDR needs finer steps. FFmpeg writes those only if it is told that this is meant.
fn out(hdr: bool) -> [&'static str; 9] {
    ["-c:v", "rawvideo", "-pix_fmt", if hdr { "yuv420p10le" } else { "yuv420p" }, "-allow_raw_vfw", "1", "-f", "matroska", "pipe:1"]
}

fn command(ffmpeg: &Path, path: &Path, from: Option<i64>, threads: usize) -> Command {
    let mut c = Command::new(ffmpeg);
    c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-threads", &threads.to_string()]);
    if let Some(t) = from {
        // A little earlier, because FFmpeg rounds.
        c.args(["-ss", &format!("{:.6}", (t - NEAR_NS / 2).max(0) as f64 / 1e9)]);
    }
    c.args(["-copyts", "-start_at_zero", "-i"]).arg(path).args(["-map", "0:V:0", "-fps_mode", "passthrough"]);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    c
}

/// Reads on from one moment.
pub struct ForeignReader {
    child: Child,
    ready: Receiver<anyhow::Result<(i64, Yuv)>>,
    used: SyncSender<Yuv>,
    /// Has arrived, but shows later than what was asked for.
    next: Option<(i64, Yuv)>,
    /// The time of the picture that was given last.
    shown: Option<i64>,
    end: bool,
}

impl ForeignReader {
    /// `from` is the time of the first picture, in nanoseconds. FFmpeg finds the
    /// picture before it that is whole, and reads on from there by itself.
    pub fn start(video: &Foreign, from: i64, threads: usize) -> anyhow::Result<Self> {
        ensure!(video.width > 0 && video.height > 0 && video.width.is_multiple_of(2) && video.height.is_multiple_of(2), "bad picture size");
        let mut c = command(&video.ffmpeg, &video.path, Some(from).filter(|t| *t > 0), threads);
        let mut child = c.args(["-vf", &video.filters()]).args(out(video.curve().is_some())).spawn().context("cannot start FFmpeg")?;
        let pipe = child.stdout.take().context("no pipe")?;
        // A usual one holds a hundredth of a picture, so that both programs would
        // wake each other all the time. Not every system allows more.
        let _ = rustix::pipe::fcntl_setpipe_size(&pipe, 1 << 20);
        let (give, ready) = sync_channel(WAITING);
        let (used, spare) = sync_channel(WAITING + 2);
        let (size, curve) = ((video.width, video.height), video.curve());
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        let threads = if threads == 0 { cores } else { threads.min(cores) };
        let read = move || {
            if let Err(e) = send_all(pipe, size, curve.map(|c| (c, threads)), &give, &spare) {
                let _ = give.send(Err(e));
            }
        };
        std::thread::Builder::new().name("foreign".into()).spawn(read).context("cannot read the recording")?;
        Ok(Self { child, ready, used, next: None, shown: None, end: false })
    }

    /// Goes on to the picture that shows at `t`, and puts it into `out`. At the end
    /// of the video, the last one stays. Returns false if it did not arrive until
    /// this moment. Then `out` may already be nearer to it.
    pub fn show(&mut self, t: i64, until: Option<Instant>, out: &mut Yuv) -> anyhow::Result<bool> {
        loop {
            if self.shown.is_some_and(|s| s + NEAR_NS >= t) {
                return Ok(true);
            }
            if self.next.is_none() && !self.end {
                self.next = match self.wait(until) {
                    Ok(p) => Some(p?),
                    Err(RecvTimeoutError::Timeout) => return Ok(false),
                    Err(RecvTimeoutError::Disconnected) => None,
                };
                self.end = self.next.is_none();
            }
            // Something has to show, even before the first picture.
            match self.next.take() {
                Some((at, p)) if at <= t + NEAR_NS || self.shown.is_none() => {
                    let old = std::mem::replace(out, p);
                    let _ = self.used.try_send(old);
                    self.shown = Some(at);
                }
                later => {
                    self.next = later;
                    ensure!(self.shown.is_some(), "no picture");
                    return Ok(true);
                }
            }
        }
    }

    /// The time of the picture that was given last.
    pub fn shown(&self) -> Option<i64> {
        self.shown
    }

    fn wait(&self, until: Option<Instant>) -> Result<anyhow::Result<(i64, Yuv)>, RecvTimeoutError> {
        match until {
            None => self.ready.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(u) => match self.ready.try_recv() {
                Ok(p) => Ok(p),
                Err(TryRecvError::Disconnected) => Err(RecvTimeoutError::Disconnected),
                Err(TryRecvError::Empty) => self.ready.recv_timeout(u.saturating_duration_since(Instant::now()).max(LEAST)),
            },
        }
    }
}

impl Drop for ForeignReader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Everything that FFmpeg sends, until it ends or nobody wants more. HDR comes with
/// how many threads may work on it.
fn send_all(pipe: ChildStdout, (width, height): (u32, u32), hdr: Option<(Curve, usize)>, give: &SyncSender<anyhow::Result<(i64, Yuv)>>, spare: &Receiver<Yuv>) -> anyhow::Result<()> {
    let mut from = MkvStream::open(pipe)?;
    ensure!((from.head.width, from.head.height) == (width, height), "a picture has the wrong size");
    let (w, h) = (width as usize, height as usize);
    let mut fine = vec![];
    while let Some((t, len)) = from.next_picture()? {
        ensure!(len == Yuv::len(width, height) * if hdr.is_some() { 2 } else { 1 }, "a picture has the wrong size");
        let mut p = spare.try_recv().unwrap_or_default();
        p.resize(width, height);
        if let Some((curve, threads)) = hdr {
            fine.resize(len, 0);
            from.read(&mut fine)?;
            table(curve).fill(&fine, &mut p, threads);
            if give.send(Ok((t, p))).is_err() {
                break;
            }
            continue;
        }
        let (light, color) = p.data.split_at_mut(w * h);
        from.read(light)?;
        // All of U first, then all of V. Ours stand side by side.
        for side in [0, w / 2] {
            for row in color.chunks_exact_mut(w) {
                from.read(&mut row[side..side + w / 2])?;
            }
        }
        if give.send(Ok((t, p))).is_err() {
            break;
        }
    }
    Ok(())
}

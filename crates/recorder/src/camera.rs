use crate::disk::{LateFile, Later};
use crate::{Msg, Warning, lock};
use anyhow::bail;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use swoomo_camera::{Camera, Choice, Shot};
use swoomo_media::{Codec, MkvWriter, Packet};

/// Kept in memory, because a section starts a little before anyone hears of it.
const RECENT_NS: i64 = 1_200_000_000;
/// A camera that shows nothing for this long does not work.
const PATIENCE: Duration = Duration::from_secs(4);
/// The same for one that does not even answer, such as a broken USB device.
const LONGEST_START: Duration = Duration::from_secs(8);

/// R5. The camera, running from arming to the end. Each section gets a file
/// with its pictures, just as the camera sent them.
pub struct Filmed {
    shared: Arc<Mutex<Shared>>,
    size: (u32, u32),
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    recent: VecDeque<Shot>,
    /// Usually one. Two while the last picture of a section is on its way.
    files: Vec<Part>,
    gone: bool,
}

struct Part {
    file: LateFile<MkvWriter>,
    from: i64,
    to: Option<i64>,
    bytes: u64,
}

impl Part {
    fn take(&mut self, s: &Shot) {
        if self.to.is_none_or(|to| s.t < to) && !self.file.later().half_full() {
            self.bytes += s.jpeg.len() as u64;
            let p = Packet { t: (s.t - self.from).max(0), key: true, data: s.jpeg.clone() };
            self.file.run(p.data.len(), move |f| f.write(&p));
        }
    }
}

impl Shared {
    fn take(&mut self, s: Shot) {
        self.files.iter_mut().for_each(|p| p.take(&s));
        self.finish(s.t);
        while self.recent.front().is_some_and(|r| s.t - r.t > RECENT_NS) {
            self.recent.pop_front();
        }
        self.recent.push_back(s);
    }

    /// Closes files that need nothing after `t`.
    fn finish(&mut self, t: i64) {
        for p in self.files.extract_if(.., |p| p.to.is_some_and(|to| to <= t)) {
            let length = p.to.unwrap_or(t) - p.from;
            p.file.finish(move |f| f.finish(length));
        }
    }
}

/// A camera that is being switched on. That can take seconds, so it happens
/// beside everything else.
pub struct Starting {
    camera: Filmed,
    /// Its size, once the first picture is there.
    ready: Receiver<anyhow::Result<(u32, u32)>>,
}

impl Starting {
    /// Waits until recording can begin.
    pub fn finish(self) -> anyhow::Result<Filmed> {
        self.within(LONGEST_START)
    }

    fn within(mut self, wait: Duration) -> anyhow::Result<Filmed> {
        let Ok(size) = self.ready.recv_timeout(wait) else {
            // Nobody waits for this thread. It ends once the camera answers.
            self.camera.thread = None;
            bail!("the camera does not answer");
        };
        self.camera.size = size?;
        Ok(self.camera)
    }
}

fn first_picture(choice: &Choice, stop: &AtomicBool) -> anyhow::Result<(Camera, Shot)> {
    let mut camera = Camera::open(choice)?;
    let begun = Instant::now();
    while begun.elapsed() < PATIENCE && !stop.load(Relaxed) {
        if let Some(s) = camera.shot()? {
            return Ok((camera, s));
        }
    }
    bail!("the camera sends no pictures")
}

/// Takes pictures until it is stopped, or the camera is gone.
fn film(mut camera: Camera, shared: &Mutex<Shared>, stop: &AtomicBool, out: &Sender<Msg>) {
    let mut last = Instant::now();
    let mut told = false;
    while !stop.load(Relaxed) {
        match camera.shot() {
            Ok(Some(s)) => {
                last = Instant::now();
                lock(shared).take(s);
            }
            Ok(None) if last.elapsed() > PATIENCE && !told => {
                told = true;
                let _ = out.send(Msg::Warn(Warning::CameraStopped("the camera sends no more pictures".into())));
            }
            Ok(None) => {}
            Err(e) => {
                let mut s = lock(shared);
                s.gone = true;
                if !told {
                    let _ = out.send(Msg::Warn(Warning::CameraStopped(format!("{e:#}"))));
                }
                // The pictures so far are good.
                s.files.iter().filter_map(|p| p.to).max().into_iter().for_each(|t| s.finish(t));
                return;
            }
        }
    }
}

impl Filmed {
    pub fn start(choice: Choice, out: Sender<Msg>) -> anyhow::Result<Starting> {
        let (shared, stop) = (Arc::new(Mutex::new(Shared::default())), Arc::new(AtomicBool::new(false)));
        let ((sh, st), (tell, ready)) = ((shared.clone(), stop.clone()), channel());
        let thread = std::thread::Builder::new().name("camera".into()).spawn(move || {
            let (camera, first) = match first_picture(&choice, &st) {
                Ok(c) => c,
                Err(e) => return drop(tell.send(Err(e))),
            };
            lock(&sh).take(first);
            let _ = tell.send(Ok((camera.width, camera.height)));
            film(camera, &sh, &st, &out);
        })?;
        Ok(Starting { camera: Self { shared, size: (0, 0), stop, thread: Some(thread) }, ready })
    }

    /// Starts a new file with the picture that showed at `t`. Returns false if
    /// the camera is gone.
    pub fn open(&self, later: &Later, path: PathBuf, t: i64) -> bool {
        let mut s = lock(&self.shared);
        if s.gone {
            return false;
        }
        let (width, height) = self.size;
        let make = move || MkvWriter::create(&path, Codec::Jpeg, &[], width, height);
        let mut part = Part { file: later.create(make, MkvWriter::sync_handle), from: t, to: None, bytes: 0 };
        let first = s.recent.partition_point(|r| r.t <= t).saturating_sub(1);
        s.recent.iter().skip(first).for_each(|r| part.take(r));
        s.files.push(part);
        true
    }

    /// Size of the open file.
    pub fn bytes(&self) -> u64 {
        lock(&self.shared).files.last().map_or(0, |p| p.bytes)
    }

    /// Ends the open file at `t`. Its last picture may still be on its way.
    pub fn close(&self, t: i64) {
        let mut s = lock(&self.shared);
        if let Some(p) = s.files.last_mut() {
            p.to = Some(t.max(p.from + 1));
        }
        if s.gone {
            s.finish(i64::MAX);
        }
    }

    /// Waits a moment for the last picture, then closes whatever is open.
    pub fn close_all(&self) {
        for _ in 0..30 {
            if lock(&self.shared).files.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        lock(&self.shared).finish(i64::MAX);
    }
}

impl Drop for Filmed {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r5_a_camera_that_never_answers_is_left_behind() {
        let (_tell, ready) = channel();
        let thread = std::thread::spawn(|| std::thread::sleep(Duration::from_secs(60)));
        let camera = Filmed { shared: Arc::default(), size: (0, 0), stop: Arc::default(), thread: Some(thread) };
        let begun = Instant::now();
        let e = Starting { camera, ready }.within(Duration::from_millis(50)).err().unwrap();
        assert!(e.to_string().contains("does not answer") && begun.elapsed() < Duration::from_secs(5));
    }
}

//! Everything that may wait for the disk, on threads of its own, so that
//! pictures and sound never do.
//!
//! One thread creates and writes files, in order. The other pushes them to the
//! disk. While another program writes gigabytes, the system holds up both
//! creating and writing: up to 0.85 s was measured.

use crate::lock;
use anyhow::bail;
use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use swoomo_project::{Project, Recording};

/// New pictures are left out while this many bytes wait in memory.
const MOST_WAITING: usize = 200_000_000;

type Job = Box<dyn FnOnce() -> anyhow::Result<()> + Send>;

#[derive(Default)]
struct Shared {
    /// Bytes in memory that still have to be written.
    waiting: AtomicUsize,
    /// Every open file, and complete ones that still have to reach the disk.
    files: Mutex<Vec<Arc<File>>>,
    error: Mutex<Option<String>>,
}

impl Shared {
    /// The first problem explains more than one it caused.
    fn fail(&self, why: String) {
        lock(&self.error).get_or_insert(why);
    }
}

/// Hands work to the thread that writes.
#[derive(Clone)]
pub struct Later {
    /// `None` ends the thread.
    jobs: Sender<Option<(usize, Job)>>,
    shared: Arc<Shared>,
}

impl Later {
    /// Does `job` after all earlier ones. `bytes` is what it keeps in memory.
    pub fn run(&self, bytes: usize, job: impl FnOnce() -> anyhow::Result<()> + Send + 'static) {
        self.shared.waiting.fetch_add(bytes, Relaxed);
        if self.jobs.send(Some((bytes, Box::new(job)))).is_err() {
            self.shared.fail("the thread that writes has stopped".into());
        }
    }

    /// Creates a file there. `handle` gives a second handle to it.
    pub fn create<W: Send + 'static>(
        &self,
        make: impl FnOnce() -> anyhow::Result<W> + Send + 'static,
        handle: fn(&W) -> anyhow::Result<File>,
    ) -> LateFile<W> {
        let file = LateFile { open: Arc::new(Mutex::new(None)), later: self.clone() };
        let (open, shared) = (file.open.clone(), self.shared.clone());
        self.run(0, move || {
            let w = make()?;
            let handle = Arc::new(handle(&w)?);
            lock(&shared.files).push(handle.clone());
            *lock(&open) = Some((w, handle));
            Ok(())
        });
        file
    }

    /// The disk is so slow that too much waits in memory.
    pub fn full(&self) -> bool {
        self.shared.waiting.load(Relaxed) > MOST_WAITING
    }

    /// The camera gives up here already, because the screen matters more.
    pub fn half_full(&self) -> bool {
        self.shared.waiting.load(Relaxed) > MOST_WAITING / 2
    }
}

/// The writer, and the handle whose existence marks the file as open.
type Open<W> = (W, Arc<File>);

/// A file that is written later.
pub struct LateFile<W> {
    /// Empty after an error, because nothing may follow a torn picture.
    open: Arc<Mutex<Option<Open<W>>>>,
    later: Later,
}

impl<W: Send + 'static> LateFile<W> {
    /// See `Later::run`.
    pub fn run(&self, bytes: usize, job: impl FnOnce(&mut W) -> anyhow::Result<()> + Send + 'static) {
        let open = self.open.clone();
        self.later.run(bytes, move || {
            let mut open = lock(&open);
            let done = open.as_mut().map_or(Ok(()), |(w, _)| job(w));
            if done.is_err() {
                *open = None;
            }
            done
        });
    }

    /// Does the last work on this file.
    pub fn finish(self, last: impl FnOnce(W) -> anyhow::Result<File> + Send + 'static) {
        let Self { open, later } = self;
        later.run(0, move || lock(&open).take().map_or(Ok(()), |(w, _)| last(w).map(drop)));
    }

    pub fn later(&self) -> &Later {
        &self.later
    }
}

/// Files for the disk, and then the project's description.
type Push = (Vec<Arc<File>>, Option<Recording>);

pub struct Disk {
    pub later: Later,
    pushes: Option<Sender<Push>>,
    free: Arc<AtomicU64>,
    busy: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Disk {
    pub fn new(project: Project) -> anyhow::Result<Self> {
        let thread = |name: &str| std::thread::Builder::new().name(name.into());
        let shared = Arc::new(Shared::default());
        let (jobs, inbox) = channel::<Option<(usize, Job)>>();
        let s = shared.clone();
        let writes = thread("files").spawn(move || {
            while let Ok(Some((bytes, job))) = inbox.recv() {
                if let Err(e) = job() {
                    s.fail(format!("{e:#}"));
                }
                s.waiting.fetch_sub(bytes, Relaxed);
            }
        })?;

        let free = Arc::new(AtomicU64::new(free_bytes(project.dir())));
        let busy = Arc::new(AtomicBool::new(false));
        let (pushes, inbox) = channel::<Push>();
        let (f, b) = (free.clone(), busy.clone());
        let syncs = thread("disk").spawn(move || {
            for (files, recording) in inbox {
                for file in files {
                    let _ = file.sync_data();
                }
                if let Some(r) = recording {
                    let _ = project.save(&r);
                }
                f.store(free_bytes(project.dir()), Relaxed);
                b.store(false, Relaxed);
            }
        })?;
        Ok(Self { later: Later { jobs, shared }, pushes: Some(pushes), free, busy, threads: vec![writes, syncs] })
    }

    pub fn free(&self) -> u64 {
        self.free.load(Relaxed)
    }

    /// Still working on the last `push`.
    pub fn busy(&self) -> bool {
        self.busy.load(Relaxed)
    }

    pub fn take_error(&self) -> Option<String> {
        lock(&self.later.shared.error).take()
    }

    /// Pushes everything handed over so far to the disk, then saves `recording`.
    pub fn push(&self, recording: Option<Recording>) {
        let Some(pushes) = self.pushes.clone() else { return };
        self.busy.store(true, Relaxed);
        let shared = self.later.shared.clone();
        self.later.run(0, move || {
            let mut files = lock(&shared.files);
            // Complete files go to the disk one last time.
            let open = files.iter().filter(|f| Arc::strong_count(f) > 1).cloned().collect();
            Ok(pushes.send((std::mem::replace(&mut *files, open), recording))?)
        });
    }

    /// Waits until everything is written and on the disk.
    pub fn finish(&mut self) -> anyhow::Result<()> {
        let _ = self.later.jobs.send(None);
        self.pushes = None;
        for t in self.threads.drain(..) {
            if t.join().is_err() {
                self.later.shared.fail("a thread crashed while saving".into());
            }
        }
        let synced = lock(&self.later.shared.files).drain(..).try_for_each(|f| f.sync_all());
        if let Some(e) = self.take_error() {
            bail!("cannot save the recording: {e}");
        }
        Ok(synced?)
    }
}

/// Unknown counts as plenty: never stop a recording because of a failed check.
pub fn free_bytes(dir: &Path) -> u64 {
    rustix::fs::statvfs(dir).map_or(u64::MAX, |s| s.f_bavail.saturating_mul(s.f_frsize))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, Instant};

    fn create(disk: &Disk, dir: &Path, name: &str) -> LateFile<File> {
        let path = dir.join(name);
        disk.later.create(move || Ok(File::create_new(path)?), |f| Ok(f.try_clone()?))
    }

    /// R11: a slow disk holds up nobody, and everything arrives in order.
    #[test]
    fn nobody_waits_for_a_slow_disk() {
        let dir = tempfile::tempdir().unwrap();
        let mut disk = Disk::new(Project::create(dir.path(), "Test").unwrap()).unwrap();
        let a = create(&disk, dir.path(), "a");
        let begun = Instant::now();
        for i in 0..10u8 {
            a.run(30_000_000, move |f| {
                std::thread::sleep(Duration::from_millis(20));
                Ok(f.write_all(&[i])?)
            });
            assert_eq!((disk.later.half_full(), disk.later.full()), (i > 2, i > 5), "after {i}");
        }
        disk.push(None);
        a.finish(|mut f| {
            f.write_all(b"end")?;
            Ok(f)
        });
        assert!(begun.elapsed() < Duration::from_millis(100), "{:?}", begun.elapsed());
        assert!(disk.busy() && disk.take_error().is_none());
        disk.finish().unwrap();
        assert!(!disk.later.full() && lock(&disk.later.shared.files).is_empty());
        assert_eq!(std::fs::read(dir.path().join("a")).unwrap(), b"\0\x01\x02\x03\x04\x05\x06\x07\x08\tend");
    }

    #[test]
    fn nothing_follows_a_failed_write_and_other_files_go_on() {
        let dir = tempfile::tempdir().unwrap();
        let mut disk = Disk::new(Project::create(dir.path(), "Test").unwrap()).unwrap();
        let (a, b) = (create(&disk, dir.path(), "a"), create(&disk, dir.path(), "b"));
        a.run(0, |f| Ok(f.write_all(b"half")?));
        a.run(0, |_| bail!("no space"));
        a.run(0, |f| Ok(f.write_all(b"more")?));
        b.run(0, |f| Ok(f.write_all(b"whole")?));
        a.finish(Ok);
        b.finish(Ok);
        assert_eq!(disk.finish().unwrap_err().to_string(), "cannot save the recording: no space");
        assert_eq!(std::fs::read(dir.path().join("a")).unwrap(), b"half");
        assert_eq!(std::fs::read(dir.path().join("b")).unwrap(), b"whole");
    }
}

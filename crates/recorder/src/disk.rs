//! Slow disk work on its own thread, so pictures never wait for the disk.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use swoomo_project::{Project, Recording};

pub struct Job {
    /// Flushed to the disk itself.
    pub files: Vec<File>,
    pub save: Option<Recording>,
}

pub struct Disk {
    jobs: Option<Sender<Job>>,
    free: Arc<AtomicU64>,
    busy: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Disk {
    pub fn new(project: Project) -> anyhow::Result<Self> {
        let free = Arc::new(AtomicU64::new(free_bytes(project.dir())));
        let busy = Arc::new(AtomicBool::new(false));
        let (jobs, inbox) = channel::<Job>();
        let (f, b) = (free.clone(), busy.clone());
        let thread = std::thread::Builder::new().name("disk".into()).spawn(move || {
            for job in inbox {
                for file in job.files {
                    let _ = file.sync_data();
                }
                if let Some(r) = job.save {
                    let _ = project.save(&r);
                }
                f.store(free_bytes(project.dir()), Relaxed);
                b.store(false, Relaxed);
            }
        })?;
        Ok(Self { jobs: Some(jobs), free, busy, thread: Some(thread) })
    }

    pub fn free(&self) -> u64 {
        self.free.load(Relaxed)
    }

    /// Still working on the last job.
    pub fn busy(&self) -> bool {
        self.busy.load(Relaxed)
    }

    /// Waits for the last job.
    pub fn finish(&mut self) {
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }

    pub fn submit(&self, job: Job) {
        self.busy.store(true, Relaxed);
        if let Some(j) = &self.jobs {
            let _ = j.send(job);
        }
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Unknown counts as plenty: never stop a recording because of a failed check.
pub fn free_bytes(dir: &Path) -> u64 {
    rustix::fs::statvfs(dir).map_or(u64::MAX, |s| s.f_bavail.saturating_mul(s.f_frsize))
}

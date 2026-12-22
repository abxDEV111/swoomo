use std::fmt;
use std::ops::Deref;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

/// A BGRx picture. Clones share the same memory, which goes back to the
/// capture backend when the last one is dropped.
#[derive(Clone)]
pub struct Frame {
    pub t: i64,
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    data: Arc<dyn Deref<Target = [u8]> + Send + Sync>,
}

impl Frame {
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// The same picture, seen at another time.
    pub fn at(&self, t: i64) -> Self {
        Self { t, ..self.clone() }
    }
}

impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Frame({}x{} at {})", self.width, self.height, self.t)
    }
}

/// A fixed set of picture buffers. Memory use stays bounded: when all are in
/// use, a frame is dropped instead.
pub struct Buffers<B> {
    free: Receiver<B>,
    home: Sender<B>,
}

struct Lent<B> {
    buffer: Option<B>,
    // Sender is not Sync in every Rust version we may meet; the lock is only
    // taken once, on drop.
    home: Mutex<Sender<B>>,
}

impl<B: Deref<Target = [u8]>> Deref for Lent<B> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.buffer.as_deref().unwrap_or_default()
    }
}

impl<B> Drop for Lent<B> {
    fn drop(&mut self) {
        if let (Some(b), Ok(home)) = (self.buffer.take(), self.home.lock()) {
            // Fails only when the capture has ended: the buffer is freed.
            let _ = home.send(b);
        }
    }
}

impl<B: Deref<Target = [u8]> + Send + Sync + 'static> Buffers<B> {
    pub fn new(buffers: impl IntoIterator<Item = B>) -> Self {
        let (home, free) = channel();
        for b in buffers {
            let _ = home.send(b);
        }
        Self { free, home }
    }

    /// A free buffer, or `None` when all are in use.
    pub fn take(&self) -> Option<B> {
        self.free.try_recv().ok()
    }

    /// Returns a buffer that was not used after all.
    pub fn give_back(&self, b: B) {
        let _ = self.home.send(b);
    }

    pub fn lend(&self, b: B, t: i64, width: u32, height: u32, stride: usize) -> Frame {
        let data = Arc::new(Lent { buffer: Some(b), home: Mutex::new(self.home.clone()) });
        Frame { t, width, height, stride, data }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_come_back_after_the_last_clone() {
        let pool = Buffers::new([vec![1u8; 8], vec![2u8; 8]]);
        let a = pool.take().unwrap();
        let f = pool.lend(a, 5, 1, 2, 4);
        let g = f.at(9);
        let b = pool.take().unwrap();
        assert!(pool.take().is_none());
        drop(f);
        assert!(pool.take().is_none(), "a clone still uses it");
        assert_eq!((g.t, g.data()[0]), (9, 1));
        drop(g);
        assert_eq!(pool.take().unwrap()[0], 1);
        pool.give_back(b);
        assert_eq!(pool.take().unwrap()[0], 2);
    }

    #[test]
    fn frames_outlive_the_capture() {
        let pool = Buffers::new([vec![7u8; 4]]);
        let f = pool.lend(pool.take().unwrap(), 0, 1, 1, 4);
        drop(pool);
        assert_eq!(f.data(), [7; 4]);
    }
}

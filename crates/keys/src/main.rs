//! C10. Tells Swoomo on Wayland which shortcuts are pressed while it records.
//!
//! This is the only program of Swoomo that reads a keyboard, and what it passes
//! on is decided in `lib.rs`. Letters that somebody types never leave it.
//!
//! Any program of the user can start it, and it has a right that they do not
//! have: `swoomo allow-keys` puts it into the group `input`. So it takes no
//! wishes besides `--alone`, reads no other file and no variable, starts no
//! other program, and uses nothing but the C library.
//!
//! Prints `ready 1`, then `keys <CLOCK_MONOTONIC ns> <numbers>`: the kernel's
//! numbers of the keys that are down, the pressed one last. Stops when its input
//! closes.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use swoomo_keys::{Held, kind_of_code};

/// New keyboards are looked for this often.
const SCAN: Duration = Duration::from_millis(500);
/// One event of the kernel: the time in two parts, a type, a code and a value.
const EVENT: usize = size_of::<libc::input_event>();
const SYN: u16 = 0;
const SYN_DROPPED: u16 = 3;
const KEY: u16 = 1;

/// Each keyboard has its own modifiers. A made-up keyboard that holds Ctrl must
/// not turn what is typed on the real one into shortcuts.
struct Keyboard {
    file: File,
    held: Held,
}

/// The number of an ioctl: `way` is 2 for reading and 1 for writing.
const fn ioctl(way: u64, number: u64, size: usize) -> u64 {
    way << 30 | (size as u64) << 16 | (b'E' as u64) << 8 | number
}

/// None if it is no keyboard. An error if it may not be read.
fn open(path: &std::path::Path) -> std::io::Result<Option<Keyboard>> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC | libc::O_NOFOLLOW).open(path)?;
    let mut keys = [0u8; 96];
    // SAFETY: the kernel writes at most the size that is in the number.
    let got = unsafe { libc::ioctl(file.as_raw_fd(), ioctl(2, 0x20 + u64::from(KEY), keys.len()) as _, keys.as_mut_ptr()) };
    let has = |code: usize| keys[code / 8] >> (code % 8) & 1 == 1;
    // Ctrl, and letters.
    if got < 0 || !has(29) || !has(30) || !has(44) {
        return Ok(None);
    }
    let clock: libc::c_int = libc::CLOCK_MONOTONIC;
    // SAFETY: it reads one number.
    if unsafe { libc::ioctl(file.as_raw_fd(), ioctl(1, 0xa0, size_of::<libc::c_int>()) as _, &raw const clock) } < 0 {
        return Ok(None);
    }
    Ok(Some(Keyboard { file, held: Held::default() }))
}

/// Looks at these events, and says what may be told.
fn follow(held: &mut Held, events: &[u8], alone: bool, tell: &mut dyn FnMut(String)) {
    for e in events.as_chunks::<EVENT>().0 {
        let at = |i: usize| i64::from_ne_bytes(std::array::from_fn(|k| e[i + k]));
        let (kind, code) = (u16::from_ne_bytes([e[16], e[17]]), u16::from_ne_bytes([e[18], e[19]]));
        let value = i32::from_ne_bytes([e[20], e[21], e[22], e[23]]);
        match (kind, value) {
            (SYN, _) if code == SYN_DROPPED => held.forget(),
            (KEY, 0) => held.release(code.into()),
            (KEY, 1) => {
                let code = u32::from(code);
                if let Some(with) = held.press(code, kind_of_code(code), alone) {
                    let mut line = format!("keys {}", at(0) * 1_000_000_000 + at(8) * 1000);
                    with.iter().map(|w| w.0).chain([code]).for_each(|c| line += &format!(" {c}"));
                    tell(line);
                }
            }
            _ => {}
        }
    }
}

fn main() -> ExitCode {
    let mut alone = false;
    for a in std::env::args_os().skip(1) {
        if a != "--alone" {
            eprintln!("This helps Swoomo to show shortcuts. Swoomo starts it by itself.");
            return ExitCode::FAILURE;
        }
        alone = true;
    }
    // Nobody may look into its memory, not even the same user.
    // SAFETY: it only changes a mark of this program.
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    let mut stdin = std::io::stdin();
    let mut out = std::io::stdout();
    // What is known about each device, also about those that are no keyboard.
    let mut known: HashMap<(u64, u64), Option<Keyboard>> = HashMap::new();
    let (mut next, mut ready) = (Instant::now(), false);
    loop {
        if Instant::now() >= next {
            next = Instant::now() + SCAN;
            let (mut there, mut refused) = (vec![], false);
            for e in std::fs::read_dir("/dev/input").into_iter().flatten().flatten() {
                if !e.file_name().to_string_lossy().starts_with("event") {
                    continue;
                }
                let Ok(m) = e.metadata() else { continue };
                let id = (m.ino(), m.rdev());
                there.push(id);
                if known.contains_key(&id) {
                    continue;
                }
                match open(&e.path()) {
                    Ok(k) => drop(known.insert(id, k)),
                    Err(_) => refused = true,
                }
            }
            known.retain(|id, _| there.contains(id));
            // Mice may be readable for everybody. What was refused may be a keyboard.
            if !ready && refused && known.values().all(Option::is_none) {
                eprintln!("no permission to read keyboards");
                return ExitCode::FAILURE;
            }
        }
        let mut told = vec![];
        let mut buffer = [0u8; EVENT * 64];
        for k in known.values_mut() {
            let Some(b) = k else { continue };
            loop {
                match b.file.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => follow(&mut b.held, &buffer[..n], alone, &mut |line| told.push(line)),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    // It was unplugged.
                    Err(_) => {
                        *k = None;
                        break;
                    }
                }
            }
        }
        buffer.fill(0);
        if !ready {
            // What was pressed before does not count.
            (ready, told) = (true, vec!["ready 1".into()]);
        }
        for line in told {
            if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                return ExitCode::SUCCESS;
            }
        }
        let wait = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds = vec![wait(stdin.as_raw_fd())];
        fds.extend(known.values().flatten().map(|k| wait(k.file.as_raw_fd())));
        let left = next.saturating_duration_since(Instant::now()).as_millis() as i32 + 1;
        // SAFETY: the list has this many entries.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, left) };
        // Swoomo keeps this open. When it goes away, even by a crash, stop.
        if fds[0].revents != 0 && !matches!(stdin.read(&mut [0; 64]), Ok(n) if n > 0) {
            return ExitCode::SUCCESS;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(all: &[(u16, u16, i32)]) -> Vec<u8> {
        all.iter().enumerate().flat_map(|(i, (kind, code, value))| {
            let mut e = vec![];
            e.extend(5i64.to_ne_bytes());
            e.extend((i as i64).to_ne_bytes());
            e.extend(kind.to_ne_bytes());
            e.extend(code.to_ne_bytes());
            e.extend(value.to_ne_bytes());
            assert_eq!(e.len(), EVENT);
            e
        }).collect()
    }

    fn told(held: &mut Held, all: &[(u16, u16, i32)], alone: bool) -> Vec<String> {
        let mut out = vec![];
        follow(held, &events(all), alone, &mut |l| out.push(l));
        out
    }

    /// Every key of a keyboard, with nothing, with Shift and with AltGr.
    #[test]
    fn c10_nothing_that_is_typed_leaves_it() {
        for with in [None, Some(42), Some(54), Some(100)] {
            let mut all = vec![];
            all.extend(with.map(|c| (KEY, c, 1)));
            for code in (0..=255).filter(|c| ![29, 97, 56, 125, 126].contains(c) && Some(*c) != with) {
                all.extend([(KEY, code, 1), (KEY, code, 2), (KEY, code, 0)]);
            }
            assert_eq!(told(&mut Held::default(), &all, false), Vec::<String>::new());
            let alone = told(&mut Held::default(), &all, true);
            let numbers: Vec<u32> = alone.iter().map(|l| l.rsplit(' ').next().unwrap().parse().unwrap()).collect();
            // 54 and 42 are in this list as well, and stop nothing. 100 does.
            assert!(numbers.iter().all(|c| kind_of_code(*c) == swoomo_keys::Kind::Alone), "{alone:?}");
        }
    }

    #[test]
    fn c10_shortcuts_are_told_with_their_time() {
        let mut h = Held::default();
        let all = [(KEY, 29, 1), (KEY, 42, 1), (KEY, 25, 1), (KEY, 25, 2), (KEY, 25, 0), (KEY, 42, 0), (KEY, 29, 0), (KEY, 25, 1), (KEY, 25, 0)];
        assert_eq!(told(&mut h, &all, false), ["keys 5000002000 29 42 25"]);
        // The kernel lost some events, perhaps that Ctrl went up.
        assert_eq!(told(&mut h, &[(KEY, 29, 1), (SYN, SYN_DROPPED, 0), (KEY, 31, 1)], false), Vec::<String>::new());
    }
}

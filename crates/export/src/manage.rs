//! U8. What someone does with whole projects: renaming them, throwing them away and
//! getting them back, and the small picture that stands for each of them. Whatever
//! moves a project also takes care of its small copy (E21).
//!
//! The trash is the one of the desktop, as freedesktop.org describes it: a file goes
//! to `files`, and `info` says where it was. It has to lie on the same disk, so other
//! disks than the one with the home folder have a trash of their own.

use crate::small::{number, place_of};
use crate::{Look, Movie};
use anyhow::{Context, ensure};
use rustix::fs::{Access, CWD, FlockOperation, RenameFlags, access, flock, renameat_with};
use rustix::io::Errno;
use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File};
use std::io::{ErrorKind, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::Instant;
use swoomo_project::{EXTENSION, Project};
use swoomo_render::{Cpu, Format};

/// So that " (2).mp4" still fits behind it. Most disks allow 255.
const LONGEST: usize = 200;

/// Why a project cannot be moved.
#[derive(Debug)]
pub enum No {
    /// Another window works with it.
    InUse,
    /// There is something with this name.
    Taken,
    /// No disk can have such a name, or it would be hidden.
    BadName,
    Failed(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for No {
    fn from(e: E) -> Self {
        Self::Failed(e.into())
    }
}

/// As long as this is there, nobody else renames the project or throws it away.
pub struct Hold(#[expect(dead_code, reason = "only its end matters")] File);

/// Several windows can hold the same project.
pub fn hold(project: &Path) -> Option<Hold> {
    let f = File::open(project).ok()?;
    flock(&f, FlockOperation::NonBlockingLockShared).ok()?;
    Some(Hold(f))
}

/// Fails if anybody holds it. Where locks do not work, nobody can know.
fn alone(project: &Path) -> Result<File, No> {
    let f = File::open(project).with_context(|| format!("cannot open {}", project.display()))?;
    match flock(&f, FlockOperation::NonBlockingLockExclusive) {
        Err(Errno::WOULDBLOCK) => Err(No::InUse),
        _ => Ok(f),
    }
}

/// Whether another window works with it.
pub fn in_use(project: &Path) -> bool {
    matches!(alone(project), Err(No::InUse))
}

/// Never replaces anything. False if there is something already.
fn move_to(from: &Path, to: &Path) -> std::io::Result<bool> {
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(true),
        Err(Errno::EXIST) => Ok(false),
        // Old systems and some disks cannot promise that.
        Err(Errno::INVAL | Errno::NOSYS) if to.symlink_metadata().is_ok() => Ok(false),
        Err(Errno::INVAL | Errno::NOSYS) => fs::rename(from, to).map(|()| true),
        Err(e) => Err(e.into()),
    }
}

/// The folder of the project gets this name. Its small copy stays.
pub fn rename(project: &Project, name: &str, cache: Option<&Path>) -> Result<Project, No> {
    let (dir, name) = (project.dir(), name.trim());
    if name.is_empty() || name.starts_with('.') || name.contains('/') || name.contains(char::is_control) || name.len() > LONGEST {
        return Err(No::BadName);
    }
    let to = dir.with_file_name(format!("{name}.{EXTENSION}"));
    if to == dir {
        return Ok(project.clone());
    }
    let _alone = alone(dir)?;
    if !move_to(dir, &to).with_context(|| format!("cannot rename {}", dir.display()))? {
        return Err(No::Taken);
    }
    let moved = Project::open(&to)?;
    follow(&moved, cache);
    Ok(moved)
}

/// Otherwise its small copy would look like one of a recording that is gone.
fn follow(project: &Project, cache: Option<&Path>) {
    if let Some(d) = cache.and_then(|c| Some(c.join(number(project).ok()?))).filter(|d| d.is_dir()) {
        let _ = place_of(project, &d);
    }
}

/// Something that lies in the trash.
#[derive(Debug, Clone)]
pub struct Trashed {
    /// Where it was.
    pub from: PathBuf,
    file: PathBuf,
    info: PathBuf,
}

impl Trashed {
    /// Brings it back to where it was.
    pub fn restore(&self) -> Result<Project, No> {
        if !move_to(&self.file, &self.from).with_context(|| format!("cannot restore {}", self.from.display()))? {
            return Err(No::Taken);
        }
        let _ = fs::remove_file(&self.info);
        Ok(Project::open(&self.from)?)
    }
}

/// Moves a project to the trash. None if its disk has no trash. Nothing of it stays
/// among the small copies.
pub fn throw_away(project: &Project, cache: Option<&Path>) -> Result<Option<Trashed>, No> {
    let dir = project.dir();
    let _alone = alone(dir)?;
    // Before it moves: the number comes from its files.
    let copy = cache.and_then(|c| Some(c.join(number(project).ok()?)));
    let done = to_trash(dir)?;
    if let Some(c) = copy.filter(|_| done.is_some()) {
        let _ = fs::remove_dir_all(c);
    }
    Ok(done)
}

/// Whether something in this folder could go to a trash.
pub fn has_trash(project: &Path) -> bool {
    trashes(project).into_iter().any(|t| {
        let there = t.path.ancestors().find(|a| a.exists());
        there.is_some_and(|a| access(a, Access::WRITE_OK | Access::EXEC_OK).is_ok())
    })
}

struct Trash {
    path: PathBuf,
    /// Its places count from here.
    top: Option<PathBuf>,
}

fn device(p: &Path) -> Option<u64> {
    p.ancestors().find_map(|a| a.metadata().ok()).map(|m| m.dev())
}

/// All that could take it, the best one first.
fn trashes(path: &Path) -> Vec<Trash> {
    let mut all = vec![];
    let absolute = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let data = absolute("XDG_DATA_HOME").or_else(|| Some(absolute("HOME")?.join(".local/share")));
    let own = device(path);
    if let Some(d) = data.filter(|d| device(d) == own) {
        all.push(Trash { path: d.join("Trash"), top: None });
    }
    // The highest folder of its disk.
    let Some(top) = path.ancestors().skip(1).take_while(|a| a.metadata().is_ok_and(|m| Some(m.dev()) == own)).last() else { return all };
    let user = rustix::process::getuid().as_raw();
    // One for everybody must not let them delete each other's files.
    let shared = top.join(".Trash");
    if shared.symlink_metadata().is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0) {
        all.push(Trash { path: shared.join(user.to_string()), top: Some(top.into()) });
    }
    all.push(Trash { path: top.join(format!(".Trash-{user}")), top: Some(top.into()) });
    all
}

fn to_trash(path: &Path) -> anyhow::Result<Option<Trashed>> {
    let mut last = None;
    for t in trashes(path) {
        match put(path, &t) {
            Ok(t) => return Ok(Some(t)),
            Err(e) => last = Some((t, e)),
        }
    }
    // One is there, but it does not work: that is worth knowing.
    match last {
        Some((t, e)) if t.path.is_dir() => Err(e).with_context(|| format!("cannot use {}", t.path.display())),
        _ => Ok(None),
    }
}

fn put(path: &Path, t: &Trash) -> anyhow::Result<Trashed> {
    let (files, infos) = (t.path.join("files"), t.path.join("info"));
    for d in [&t.path, &files, &infos] {
        DirBuilder::new().recursive(true).mode(0o700).create(d)?;
    }
    let whole = path.file_name().context("path has no name")?;
    let (stem, end) = (path.file_stem().unwrap_or(whole).to_string_lossy(), path.extension().unwrap_or_default().to_string_lossy());
    let there = t.top.as_ref().and_then(|top| path.strip_prefix(top).ok()).unwrap_or(path);
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", escape(there), now());
    for n in 1..10_000 {
        let name = if n == 1 { whole.to_string_lossy().into_owned() } else { format!("{stem} {n}.{end}") };
        let (file, info) = (files.join(&name), infos.join(format!("{name}.trashinfo")));
        // Whoever makes this file owns the name.
        let mut f = match File::create_new(&info) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            f => f?,
        };
        let done = f.write_all(text.as_bytes()).and_then(|()| move_to(path, &file));
        if matches!(done, Ok(true)) {
            return Ok(Trashed { from: path.into(), file, info });
        }
        let _ = fs::remove_file(&info);
        done?;
    }
    anyhow::bail!("the trash is full")
}

/// As in a link, but with `/` as it is.
fn escape(path: &Path) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b);
    path.as_os_str().as_bytes().iter().map(|b| if plain(*b) { char::from(*b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// In local time, as the trash wants it.
fn now() -> String {
    // SAFETY: plain C calls that fill a local value.
    let t = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut t);
        t
    };
    format!("{}-{:02}-{:02}T{:02}:{:02}:{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec)
}

/// How much room a project takes.
pub fn size_of(dir: &Path) -> u64 {
    let size = |e: fs::DirEntry| match e.metadata() {
        Ok(m) if m.is_dir() => size_of(&e.path()),
        Ok(m) => m.len(),
        Err(_) => 0,
    };
    fs::read_dir(dir).into_iter().flatten().flatten().map(size).sum()
}

/// A small picture of the video as it is now.
pub struct Cover {
    pub width: u32,
    pub height: u32,
    /// Red, green and blue.
    pub pixels: Vec<u8>,
}

/// Raise it when covers would look different.
const COVERS: u32 = 1;

/// `lines` is the shorter side. It is kept beside the small copy until the video looks
/// different, because drawing it takes a while.
pub fn cover(project: &Project, lines: u32, cache: Option<&Path>) -> anyhow::Result<Cover> {
    let dir = cache.and_then(|c| {
        let d = c.join(number(project).ok()?);
        // Used by nobody but this, it must not count as used last.
        if !d.join("of").exists() {
            fs::create_dir_all(&d).ok()?;
            place_of(project, &d).ok()?;
        }
        Some(d)
    });
    let edit = fs::read(project.dir().join("project.json")).unwrap_or_default();
    let hash = edit.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    let name = format!("cover-{COVERS}-{lines}-{hash:016x}.png");
    if let Some(c) = dir.as_ref().and_then(|d| read_png(&d.join(&name)).ok()) {
        return Ok(c);
    }
    let c = draw(project, lines)?;
    if let Some(d) = dir {
        let is_cover = |e: &fs::DirEntry| e.file_name().as_bytes().starts_with(b"cover-");
        fs::read_dir(&d).into_iter().flatten().flatten().filter(is_cover).for_each(|e| drop(fs::remove_file(e.path())));
        // Nobody reads half of it.
        let part = d.join(format!("{name}.part"));
        let _ = write_png(&part, &c).and_then(|()| Ok(fs::rename(&part, d.join(&name))?));
    }
    Ok(c)
}

/// A third into the video, where something has usually happened.
fn draw(project: &Project, lines: u32) -> anyhow::Result<Cover> {
    // Broken settings are no reason to show nothing.
    let edit = project.load_edit().unwrap_or_default();
    let movie = Movie::open(project)?;
    let look = Look::new(&movie, &edit)?;
    let t = look.cuts().length() / 3;
    let size = movie.size(&edit, Some(lines));
    let mut cpu = Cpu::new(size.0, size.1, Format::Bgrx, look.cursors(size))?;
    let mut player = movie.player();
    // One key frame is near enough, and quick.
    let scene = look.scene(t, size);
    let shot = player.approach(&look, t, &scene, Some(Instant::now()))?;
    cpu.draw(&scene, shot.screen, true, shot.film)?;
    let mut out = vec![];
    cpu.take(&mut out)?;
    let pixels = out.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    Ok(Cover { width: size.0, height: size.1, pixels })
}

fn read_png(file: &Path) -> anyhow::Result<Cover> {
    let mut r = png::Decoder::new(std::io::BufReader::new(File::open(file)?)).read_info()?;
    let mut pixels = vec![0; r.output_buffer_size().context("too large")?];
    let i = r.next_frame(&mut pixels)?;
    ensure!(i.color_type == png::ColorType::Rgb && i.bit_depth == png::BitDepth::Eight, "not a cover");
    Ok(Cover { width: i.width, height: i.height, pixels })
}

fn write_png(file: &Path, c: &Cover) -> anyhow::Result<()> {
    let mut e = png::Encoder::new(std::io::BufWriter::new(File::create(file)?), c.width, c.height);
    e.set_color(png::ColorType::Rgb);
    e.set_compression(png::Compression::Fast);
    let mut w = e.write_header()?;
    w.write_image_data(&c.pixels)?;
    Ok(w.finish()?)
}

/// The name that people see.
pub fn name_of(project: &Path) -> String {
    project.file_stem().unwrap_or_else(|| OsStr::new("")).to_string_lossy().into_owned()
}

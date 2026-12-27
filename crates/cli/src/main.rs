mod allow;
mod install;
mod record;
mod update;

use anyhow::{Context, bail, ensure};
use lexopt::prelude::*;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use swoomo_capture::x11;
use swoomo_control::{Who, program, recordings_folder, recordings_folders, running, send};
use swoomo_cursors::Style;
use swoomo_export::{GifQuality, GifSettings, Look, Movie, Quality, Settings};
use swoomo_project::{Edit, Project, Rect};

const HELP: &str = "\
Swoomo, a screen recorder with smooth zooms

  swoomo sources                 list screens, windows, microphones and cameras
  swoomo record [options]        record until Ctrl+C or `swoomo stop`
      --monitor NAME             a screen (X11; default: the main one)
      --window ID                a window (X11)
      --pick-window              a window, chosen in the desktop's own dialog (Wayland)
      --ask                      choose again, instead of the last source (Wayland)
      --area X,Y,WIDTH,HEIGHT    part of the screen
      --mic, --mic-name NAME     also record a microphone
      --system                   also record desktop sound
      --camera, --camera-name NAME
                                 also record a camera
      --keys                     also save shortcuts such as Ctrl+S, never typed text
      --keys-alone               and Esc, Enter, Tab, Delete, arrows and F1 to F12
      --without-keys Ctrl+Alt+R  but not these. Can be given several times
      --seconds N                stop after N seconds
      --delay N                  wait N seconds first
      --folder PATH, --name TEXT where to save
  swoomo record toggle           start with the app's last settings, or stop
  swoomo pause | resume | toggle | stop | discard | status
  swoomo export PROJECT [FILE.mp4 | FILE.gif]
                                 save the finished video, or a GIF of it
      --size 720|1080|4k|original
                                 for a GIF 480|720|1080
      --fps 24|30|60             for a GIF up to 50, usually 15
      --quality high|medium|small
                                 for a GIF high|balanced
      --plays N                  how often a GIF plays, usually for ever
      --cursor pop|comic|classic|dark|light|recorded
      --plain                    the recording as it is, without zooms and frame
      --force                    replace the file
  swoomo import VIDEO            make a project from a video of another program
      --folder PATH              where to save
  swoomo zooms PROJECT           list the automatic zooms
  swoomo recover [PATH]          repair recordings after a crash
  swoomo info PROJECT            show what a project contains
  sudo swoomo allow-keys [--undo]
                                 let Swoomo see shortcuts on Wayland
  swoomo update                  get the newest version (only the AppImage)
      --look                     only say whether there is one
      --back                     return to the version before
  swoomo install [--undo]        put the AppImage into your home folder and the menu
  swoomo report                  print what helps to find a mistake, without names

Swoomo is free software under the GNU AGPL, version 3 or later. It comes with
no warranty.
";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("swoomo: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let mut args = lexopt::Parser::from_env();
    let command = match args.next()? {
        Some(Value(v)) => v.string()?,
        None | Some(Short('h') | Long("help")) => {
            print!("{HELP}");
            return Ok(());
        }
        Some(Long("version")) => {
            println!("swoomo {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some(a) => return Err(a.unexpected().into()),
    };
    match command.as_str() {
        "record" => {
            // One word instead of options: for shortcuts.
            if args.raw_args()?.peek().is_some_and(|a| a == "toggle") {
                return toggle();
            }
            return record::record(record_args(args)?);
        }
        "allow-keys" => return allow::allow_keys(args),
        "update" => return update::update(args),
        "install" => return install::install(args),
        "export" => return export(args),
        "import" => return import(args),
        "zooms" => return zooms(&path(args)?.context("which project?")?),
        "recover" => return recover(path(args)?),
        "info" => return info(&path(args)?.context("which project?")?),
        _ => {}
    }
    if let Some(a) = args.next()? {
        return Err(a.unexpected().into());
    }
    match command.as_str() {
        "sources" => sources(),
        "report" => report(),
        "status" | "pause" | "resume" | "stop" | "discard" | "begin" => print(&send(Who::Recorder, &command)?),
        "toggle" => {
            let state = send(Who::Recorder, "status")?;
            print(&send(Who::Recorder, if state["state"] == "recording" { "pause" } else { "resume" })?)
        }
        other => bail!("unknown command {other:?}. See `swoomo --help`"),
    }
}

/// U10. The window knows what works on this desktop, so it writes the report.
fn report() -> anyhow::Result<()> {
    let app = program("swoomo-app");
    let done = std::process::Command::new(&app).arg("--report").status().with_context(|| format!("cannot start {}", app.display()))?;
    ensure!(done.success(), "it does not start");
    Ok(())
}

/// Starts a recording with the last settings, or stops the running one.
fn toggle() -> anyhow::Result<()> {
    if running(Who::App) {
        return print(&send(Who::App, "toggle")?);
    }
    if running(Who::Recorder) {
        return print(&send(Who::Recorder, "stop")?);
    }
    let app = program("swoomo-app");
    std::process::Command::new(&app).arg("--record").spawn().with_context(|| format!("cannot start {}", app.display()))?;
    Ok(())
}

fn print(v: &serde_json::Value) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

fn path(mut args: lexopt::Parser) -> anyhow::Result<Option<PathBuf>> {
    let mut path = None;
    while let Some(a) = args.next()? {
        match a {
            Value(v) if path.is_none() => path = Some(v.into()),
            _ => return Err(a.unexpected().into()),
        }
    }
    Ok(path)
}

enum Kind {
    Video(Settings),
    Gif(GifSettings),
}

/// What was asked for. What it means depends on the kind of file.
#[derive(Default)]
struct Wishes {
    size: Option<String>,
    fps: Option<u32>,
    quality: Option<String>,
    plays: Option<u16>,
}

impl Wishes {
    fn video(&self, plain: bool) -> anyhow::Result<Settings> {
        ensure!(self.plays.is_none(), "only a GIF can play several times");
        let usual = if plain { Settings::plain() } else { Settings::default() };
        let fps = self.fps.unwrap_or(usual.fps);
        ensure!([24, 30, 60].contains(&fps), "use 24, 30 or 60 frames a second");
        Ok(Settings {
            fps,
            lines: match self.size.as_deref() {
                None => usual.lines,
                Some("720") => Some(720),
                Some("1080") => Some(1080),
                Some("4k" | "4K" | "2160") => Some(2160),
                Some("original") => None,
                Some(other) => bail!("unknown size {other:?}. Use 720, 1080, 4k or original"),
            },
            quality: match self.quality.as_deref() {
                None => usual.quality,
                Some("high") => Quality::High,
                Some("medium") => Quality::Medium,
                Some("small") => Quality::Small,
                Some(other) => bail!("unknown quality {other:?}. Use high, medium or small"),
            },
        })
    }

    fn gif(&self) -> anyhow::Result<GifSettings> {
        let usual = GifSettings::default();
        let fps = self.fps.unwrap_or(usual.fps);
        ensure!((1..=GifSettings::MOST_FPS).contains(&fps), "a GIF shows 1 to {} pictures a second", GifSettings::MOST_FPS);
        ensure!(self.plays != Some(0), "a GIF plays at least once");
        Ok(GifSettings {
            fps,
            lines: match self.size.as_deref() {
                None => usual.lines,
                Some("480") => 480,
                Some("720") => 720,
                Some("1080") => 1080,
                Some(other) => bail!("unknown size {other:?}. A GIF can have 480, 720 or 1080"),
            },
            quality: match self.quality.as_deref() {
                None => usual.quality,
                Some("high") => GifQuality::High,
                Some("balanced") => GifQuality::Balanced,
                Some(other) => bail!("unknown quality {other:?}. A GIF can have high or balanced"),
            },
            plays: self.plays,
        })
    }
}

fn export(mut args: lexopt::Parser) -> anyhow::Result<()> {
    let (mut paths, mut force, mut plain) = (vec![], false, false);
    let (mut wishes, mut cursor) = (Wishes::default(), None);
    while let Some(a) = args.next()? {
        match a {
            Value(v) if paths.len() < 2 => paths.push(PathBuf::from(v)),
            Long("force") => force = true,
            Long("plain") => plain = true,
            Long("size") => wishes.size = Some(args.value()?.string()?),
            Long("fps") => wishes.fps = Some(args.value()?.parse()?),
            Long("quality") => wishes.quality = Some(args.value()?.string()?),
            Long("plays") => wishes.plays = Some(args.value()?.parse()?),
            Long("cursor") => {
                cursor = Some(match args.value()?.string()?.as_str() {
                    "pop" => Style::Pop,
                    "comic" => Style::Comic,
                    "classic" => Style::Classic,
                    "dark" => Style::Dark,
                    "light" => Style::Light,
                    "recorded" => Style::Recorded,
                    other => bail!("unknown cursor {other:?}. Use pop, comic, classic, dark, light or recorded"),
                });
            }
            _ => return Err(a.unexpected().into()),
        }
    }
    let mut paths = paths.into_iter();
    let project = Project::open(&paths.next().context("which project?")?)?;
    // Beside the project, with the same name.
    let out = paths.next().unwrap_or_else(|| project.dir().with_extension("mp4"));
    let gif = out.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    // A mistake in the options comes out before any work begins.
    let kind = if gif { Kind::Gif(wishes.gif()?) } else { Kind::Video(wishes.video(plain)?) };
    let mut edit = if plain { Edit::plain() } else { project.load_edit()? };
    edit.cursor_style = cursor.unwrap_or(edit.cursor_style);
    if out.exists() && !force {
        bail!("{} exists. Add --force to replace it", out.display());
    }
    let show = std::io::stderr().is_terminal();
    let progress = |v: f64| {
        if show {
            eprint!("\r{:3.0}%", v * 100.0);
        }
        true
    };
    match kind {
        Kind::Video(s) => swoomo_export::export(&project, &edit, &s, &out, progress),
        Kind::Gif(s) => swoomo_export::export_gif(&project, &edit, &s, &out, progress),
    }
    .inspect_err(|_| if show { eprintln!() })?;
    if show {
        eprintln!();
    }
    println!("{}", out.display());
    Ok(())
}

/// R17.
fn import(mut args: lexopt::Parser) -> anyhow::Result<()> {
    let (mut file, mut folder) = (None, None);
    while let Some(a) = args.next()? {
        match a {
            Value(v) if file.is_none() => file = Some(PathBuf::from(v)),
            Long("folder") => folder = Some(PathBuf::from(args.value()?)),
            _ => return Err(a.unexpected().into()),
        }
    }
    let file = file.context("which video?")?;
    let folder = folder.map_or_else(recordings_folder, Ok)?;
    let show = std::io::stderr().is_terminal();
    let done = swoomo_export::import(&file, &folder, &mut |v| {
        if show {
            eprint!("\r{:3.0}%", v * 100.0);
        }
        true
    });
    if show {
        eprintln!();
    }
    let done = done?;
    if let Some(note) = done.note {
        eprintln!("{note}");
    }
    println!("{}", done.project.dir().display());
    Ok(())
}

fn zooms(path: &Path) -> anyhow::Result<()> {
    let project = Project::open(path)?;
    let movie = Movie::open(&project)?;
    let look = Look::new(&movie, &Edit { auto_zoom: true, zooms: None, ..project.load_edit()? })?;
    for z in look.zooms() {
        let guess = if !movie.has_clicks() { "  (guessed: no clicks were recorded)" } else { "" };
        println!("{:7.2} s to {:7.2} s  {:.2}x at {:.0}, {:.0}{guess}", z.start as f64 / 1e9, z.end as f64 / 1e9, z.level, z.x, z.y);
    }
    println!("{} zooms", look.zooms().len());
    Ok(())
}

fn record_args(mut args: lexopt::Parser) -> anyhow::Result<record::Args> {
    let (mut a, mut without) = (record::Args::default(), vec![]);
    while let Some(arg) = args.next()? {
        match arg {
            Long("monitor") => a.monitor = Some(args.value()?.string()?),
            Long("window") => a.window = Some(args.value()?.parse_with(number)?),
            Long("area") => a.area = Some(args.value()?.parse_with(area)?),
            Long("pick-window") => a.pick_window = true,
            Long("ask") => a.ask = true,
            Long("mic") => a.microphone = Some(None),
            Long("mic-name") => a.microphone = Some(Some(args.value()?.string()?)),
            Long("system") => a.system = true,
            Long("camera") => a.camera = Some(None),
            Long("camera-name") => a.camera = Some(Some(args.value()?.string()?)),
            Long("keys") => drop(a.keys.get_or_insert_default()),
            Long("keys-alone") => a.keys.get_or_insert_default().alone = true,
            Long("without-keys") => without.push(args.value()?.string()?),
            Long("seconds") => a.seconds = Some(args.value()?.parse()?),
            Long("delay") => a.delay = args.value()?.parse()?,
            Long("armed") => a.armed = true,
            Long("fake") => a.fake = true,
            Long("folder") => a.folder = Some(args.value()?.into()),
            Long("name") => a.name = Some(args.value()?.string()?),
            _ => return Err(arg.unexpected().into()),
        }
    }
    if a.name.as_ref().is_some_and(|n| n.is_empty() || n.starts_with('.') || n.contains('/')) {
        bail!("that name cannot be used for a folder");
    }
    if let Some(k) = &mut a.keys {
        k.without = without;
    }
    Ok(a)
}

/// Decimal, or hexadecimal as `xwininfo` prints it.
fn number(s: &str) -> Result<u32, String> {
    let n = match s.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => s.parse(),
    };
    n.map_err(|_| format!("{s} is not a window number"))
}

fn area(s: &str) -> Result<Rect, String> {
    let v: Result<Vec<u32>, _> = s.split(',').map(|n| n.trim().parse::<u32>()).collect();
    match v.as_deref() {
        // Far below overflow when added up.
        Ok(&[x, y, width, height]) if [x, y, width, height].iter().all(|v| *v < 1 << 20) => {
            Ok(Rect { x, y, width, height })
        }
        _ => Err("an area looks like 100,50,1280,720".into()),
    }
}

fn sources() -> anyhow::Result<()> {
    match x11::monitors() {
        Ok(all) => {
            for m in all {
                let main = if m.primary { ", main" } else { "" };
                println!("screen      {} ({}x{}{main})", m.name, m.area.width, m.area.height);
            }
            for w in x11::windows()? {
                println!("window      {:#x} {}", w.id, w.title);
            }
        }
        Err(_) => println!("screens     the desktop asks when recording starts (Wayland)"),
    }
    match swoomo_audio::Audio::connect().and_then(|a| a.microphones()) {
        Ok(all) => {
            for m in all {
                println!("microphone  {} ({}{})", m.id, m.name, if m.is_default { ", default" } else { "" });
            }
        }
        Err(e) => println!("microphone  none: {e:#}"),
    }
    for c in swoomo_camera::list() {
        println!("camera      {}", c.name);
    }
    Ok(())
}

fn recover(path: Option<PathBuf>) -> anyhow::Result<()> {
    // For one recording, the app has to know whether that worked.
    let only_one = path.as_ref().is_some_and(|p| Project::open(p).is_ok());
    let places = path.map_or_else(recordings_folders, |p| vec![p]);
    ensure!(!places.is_empty(), "HOME is not set");
    let mut found = vec![];
    for path in &places {
        let here = Project::open(path).map_or_else(|_| swoomo_project::unfinished(path), |p| vec![p]);
        if here.is_empty() {
            println!("nothing to recover in {}", path.display());
        }
        found.extend(here);
    }
    // A recording that is still running also looks unfinished.
    let running = send(Who::Recorder, "status").ok().and_then(|v| Some(PathBuf::from(v["project"].as_str()?)));
    for p in found {
        if running.as_deref() == Some(p.dir()) {
            println!("still recording: {}", p.dir().display());
            continue;
        }
        match swoomo_recorder::recover(&p) {
            Ok(ns) => println!("recovered {:.1} s: {}", ns as f64 / 1e9, p.dir().display()),
            Err(e) if only_one => return Err(e),
            Err(e) => println!("not recovered, {e:#}: {}", p.dir().display()),
        }
    }
    Ok(())
}

fn info(path: &Path) -> anyhow::Result<()> {
    let p = Project::open(path)?;
    let r = p.load()?;
    println!("{:?} of {:?} {:?} through {:?}", r.state, r.source.kind, r.source.name, r.backend);
    for (i, s) in r.sections.iter().enumerate() {
        let length = s.end_ns.map_or("not finished".into(), |e| format!("{:.2} s", (e - s.start_ns) as f64 / 1e9));
        let others: Vec<&str> = [&s.microphone, &s.system, &s.camera].into_iter().flatten().map(String::as_str).collect();
        println!("section {}: {length}, {}x{}, {} {}", i + 1, s.width, s.height, s.screen, others.join(" "));
    }
    let events: Vec<_> = p.events()?.collect();
    let clicks = events.iter().filter(|e| matches!(e, swoomo_project::Event::Click { .. })).count();
    println!("{} events, {clicks} clicks ({:?})", events.len(), r.clicks);
    let keys = events.iter().filter(|e| matches!(e, swoomo_project::Event::Keys { .. })).count();
    if r.keys {
        println!("{keys} shortcuts");
    }
    Ok(())
}

use anyhow::{Context, bail};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use swoomo_audio::{Audio, Input, Silent};
use swoomo_capture::portal::{Choice, Kind, NotChosen, Portal};
use swoomo_capture::x11::{self, Target, X11};
use swoomo_capture::{CaptureBackend, Fake};
use swoomo_control::{Report, Request, Server, Who, config_folder, missing_folder, recordings_folder, write_report};
use swoomo_project::{Backend, Rect, Source, SourceKind, Track};
use swoomo_recorder::{Camera, Keys, DEFAULT_MAX_FILE, DEFAULT_MIN_FREE, Ended, Options, Recorder, Sound, State, Status, Warning};

#[derive(Default)]
pub struct Args {
    pub monitor: Option<String>,
    pub window: Option<u32>,
    pub area: Option<Rect>,
    /// Wayland: the desktop asks which window.
    pub pick_window: bool,
    /// Wayland: choose again instead of using the remembered source.
    pub ask: bool,
    pub fake: bool,
    /// `Some(None)` is the default microphone.
    pub microphone: Option<Option<String>>,
    pub system: bool,
    /// R5. `Some(None)` is the first camera.
    pub camera: Option<Option<String>>,
    /// C10.
    pub keys: Option<Keys>,
    pub seconds: Option<f64>,
    pub delay: f64,
    /// Wait for the `begin` command instead of starting after `delay`.
    pub armed: bool,
    pub folder: Option<PathBuf>,
    pub name: Option<String>,
}

/// Wayland apps cannot list or choose sources, so the desktop asks the user.
fn wayland_source(a: &Args) -> anyhow::Result<(Box<dyn CaptureBackend>, Backend, Source)> {
    if a.window.is_some() || a.monitor.is_some() {
        bail!("on Wayland the desktop asks what to record: use --ask or --pick-window");
    }
    if a.pick_window && a.area.is_some() {
        bail!("an area can only be recorded on a screen");
    }
    let kind = if a.pick_window { Kind::Window } else { Kind::Screen };
    let portal = Portal::connect(&Choice { kind, ask: a.ask, memory: config_folder()? })?;
    let (kind, name) = match (kind, a.area) {
        (Kind::Window, _) => (SourceKind::Window, "Window"),
        (_, Some(_)) => (SourceKind::Area, "Screen"),
        _ => (SourceKind::Screen, "Screen"),
    };
    Ok((Box::new(portal), Backend::Portal, Source { kind, name: name.into(), crop: a.area }))
}

fn source(a: &Args) -> anyhow::Result<(Box<dyn CaptureBackend>, Backend, Source)> {
    if a.fake {
        let s = Source { kind: SourceKind::Screen, name: "Fake".into(), crop: None };
        let pointer = std::env::var("SWOOMO_FAKE_POINTER").as_deref() != Ok("none");
        return Ok((Box::new(Fake { pointer, ..Default::default() }), Backend::Fake, s));
    }
    // X11 records without questions and at full speed, so it goes first.
    if let Err(e) = x11::monitors() {
        return wayland_source(a).with_context(|| format!("cannot use X11 ({e:#}) or the desktop's screen sharing"));
    }
    if a.pick_window || a.ask {
        bail!("on X11, choose with --monitor or --window. See `swoomo sources`");
    }
    if let Some(id) = a.window {
        if a.area.is_some() {
            bail!("an area can only be recorded on a screen");
        }
        let name = x11::windows()?.into_iter().find(|w| w.id == id).map(|w| w.title);
        let s = Source { kind: SourceKind::Window, name: name.unwrap_or_else(|| "Window".into()), crop: None };
        return Ok((Box::new(X11::connect(Target::Window(id))?), Backend::X11, s));
    }
    let all = x11::monitors()?;
    let m = match &a.monitor {
        Some(n) => all.iter().find(|m| m.name == *n).with_context(|| format!("there is no monitor called {n}"))?,
        None => all.iter().find(|m| m.primary).or(all.first()).context("no monitor found")?,
    };
    if let Some(r) = a.area
        && (r.width < 16 || r.height < 16 || r.x + r.width > m.area.width || r.y + r.height > m.area.height)
    {
        bail!("that area is not inside {} ({}x{})", m.name, m.area.width, m.area.height);
    }
    let kind = if a.area.is_some() { SourceKind::Area } else { SourceKind::Screen };
    let s = Source { kind, name: m.name.clone(), crop: a.area };
    Ok((Box::new(X11::connect(Target::Monitor(Some(m.name.clone())))?), Backend::X11, s))
}

pub fn record(a: Args) -> anyhow::Result<()> {
    let server = Server::listen(Who::Recorder)?;
    let _ = write_report(None);
    let done = run(&a, &server);
    let report = done.as_ref().map(Clone::clone).unwrap_or_else(|e| Report {
        ended: if e.is::<NotChosen>() { "cancelled" } else { "failed" }.into(),
        error: Some(format!("{e:#}")),
        ..Default::default()
    });
    // Written before the socket closes, so whoever watches it finds the report.
    let _ = write_report(Some(&report));
    drop(server);
    match report.error {
        Some(_) if done.is_ok() => bail!("the recording ended early: {}", report.error.unwrap_or_default()),
        _ => done.map(drop),
    }
}

fn run(a: &Args, server: &Server) -> anyhow::Result<Report> {
    let quit = Arc::new(AtomicBool::new(false));
    for signal in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM, signal_hook::consts::SIGHUP] {
        signal_hook::flag::register(signal, quit.clone())?;
    }
    let (capture, backend, source) = source(a)?;
    let parent = a.folder.clone().map_or_else(recordings_folder, Ok)?;
    if let Some(f) = missing_folder().filter(|_| a.folder.is_none()) {
        eprintln!("note: {} is not there, so this goes to {}", f.display(), parent.display());
    }
    // R7. The app shows this itself.
    let silent = (a.system && !a.fake).then(|| Audio::connect()?.silent()).and_then(Result::ok).flatten();
    if let Some(s) = silent {
        eprintln!("note: {}", match s {
            Silent::Muted => "the computer's sound is muted, so it will be missing in the video",
            Silent::NoSpeakers => "no speakers were found, so the computer's sound may be missing",
        });
    }
    let sound = |input| if a.fake { Sound::Fake { fast_ppm: 0 } } else { Sound::Input(input) };
    let r = Recorder::arm(Options {
        parent,
        name: a.name.clone().unwrap_or_else(|| "Recording".into()),
        capture,
        backend,
        source,
        microphone: a.microphone.clone().map(|m| sound(Input::Microphone(m))),
        system: a.system.then(|| sound(Input::System)),
        camera: a.camera.clone().map(|c| match c {
            _ if a.fake => Camera::Fake(swoomo_camera::Fake::from_env().unwrap_or_default()),
            Some(name) => Camera::Name(name),
            None => Camera::First,
        }),
        keys: a.keys.clone(),
        min_free: DEFAULT_MIN_FREE,
        max_file: DEFAULT_MAX_FILE,
    })?;
    println!("project: {}", r.project().dir().display());

    let armed = Instant::now();
    let (mut begun, mut warned, mut closing) = (false, 0, None::<Request>);
    let mut discard = false;
    loop {
        let s = r.status();
        for w in &s.warnings[warned..] {
            eprintln!("note: {}", explain(w));
        }
        warned = s.warnings.len();
        let long_enough = a.seconds.is_some_and(|n| s.recorded_ns as f64 / 1e9 >= n);
        if s.ended.is_some() || long_enough || quit.load(Relaxed) {
            break;
        }
        if !begun && !a.armed && armed.elapsed().as_secs_f64() >= a.delay {
            begun = true;
            r.begin();
            println!("recording. Stop with Ctrl+C or `swoomo stop`");
        }
        if let Some(q) = server.next() {
            match q.command.as_str() {
                "status" => q.answer(&describe(&s, r.project().dir())),
                "begin" | "resume" => {
                    begun = true;
                    r.begin();
                    q.answer(&json!({ "ok": true }));
                }
                "pause" => {
                    r.pause();
                    q.answer(&json!({ "ok": true }));
                }
                // The answer comes after everything is saved.
                "stop" => closing = Some(q),
                "discard" => (closing, discard) = (Some(q), true),
                other => {
                    let e = json!({ "error": format!("unknown command {other:?}") });
                    q.answer(&e);
                }
            }
            if closing.is_some() {
                break;
            }
            continue;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let dir = r.project().dir().to_owned();
    let s = r.stop()?;
    if discard {
        std::fs::remove_dir_all(&dir).with_context(|| format!("cannot delete {}", dir.display()))?;
    }
    if let Some(q) = closing {
        q.answer(&describe(&s, &dir));
    }
    let (ended, error) = match (discard, &s.ended) {
        (true, _) => ("discarded", None),
        (_, Some(Ended::Failed(why))) => ("failed", Some(why.clone())),
        (_, Some(Ended::SourceGone)) => ("source_gone", None),
        (_, Some(Ended::DiskFull)) => ("disk_full", None),
        _ => ("stopped", None),
    };
    match ended {
        "discarded" => println!("deleted"),
        "source_gone" => println!("the window was closed"),
        "disk_full" => println!("the disk is nearly full, so the recording was saved and stopped"),
        _ => {}
    }
    if !discard && error.is_none() {
        println!("saved {:.1} s, {} pictures, {} lost", s.recorded_ns as f64 / 1e9, s.pictures, s.dropped);
    }
    Ok(Report {
        project: dir,
        seconds: s.recorded_ns as f64 / 1e9,
        lost: s.dropped,
        ended: ended.into(),
        error,
        // What went wrong this time. Missing clicks are normal on some
        // desktops, and a full disk has ended the recording already.
        warnings: s
            .warnings
            .iter()
            .filter(|w| !matches!((w, ended), (Warning::NoClicks | Warning::NoPointer, _) | (Warning::LowDisk { .. }, "disk_full")))
            .map(explain)
            .collect(),
    })
}

fn explain(w: &Warning) -> String {
    let track = |t: &Track| if *t == Track::Microphone { "microphone" } else { "desktop sound" };
    match w {
        Warning::NoSound(t, why) => format!("recording without {}: {why}", track(t)),
        Warning::SoundStopped(t) => format!("the {} stopped sending sound", track(t)),
        Warning::NoCamera(why) => format!("recording without camera: {why}"),
        Warning::CameraStopped(why) => format!("{why}. The rest is not affected"),
        Warning::NoClicks => "clicks cannot be recorded here, so zooms will be estimated".into(),
        Warning::NoPointer => "the pointer is part of the picture here, so there are no automatic zooms".into(),
        Warning::NoKeys => "shortcuts cannot be recorded here. Settings, Recording says how to allow it".into(),
        Warning::LowDisk { free } => format!("only {} MB of disk space left", free / 1_000_000),
    }
}

fn describe(s: &Status, dir: &std::path::Path) -> Value {
    let state = match s.state {
        State::Armed => "ready",
        State::Recording => "recording",
        State::Paused => "paused",
        State::Finished => "finished",
    };
    // The newest first, and last what was known from the start.
    let (known, new): (Vec<_>, Vec<_>) = s.warnings.iter().rev().partition(|w| matches!(w, Warning::NoClicks | Warning::NoPointer | Warning::NoKeys));
    json!({
        "state": state,
        "seconds": s.recorded_ns as f64 / 1e9,
        "pictures": s.pictures,
        "lost": s.dropped,
        "microphone": s.microphone,
        "system": s.system,
        "camera": s.camera,
        "warnings": new.into_iter().chain(known).map(explain).collect::<Vec<_>>(),
        "project": dir.to_string_lossy(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_warning_comes_first_and_missing_clicks_last() {
        let warnings = vec![Warning::NoClicks, Warning::NoCamera("why".into()), Warning::SoundStopped(Track::Microphone)];
        let s = Status { state: State::Recording, recorded_ns: 0, pictures: 0, dropped: 0, microphone: None, system: None, camera: None, warnings, ended: None };
        let v = describe(&s, std::path::Path::new("/p"));
        let all: Vec<&str> = v["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(all[..2], ["the microphone stopped sending sound", "recording without camera: why"]);
        assert!(all.len() == 3 && all[2].starts_with("clicks"));
    }
}

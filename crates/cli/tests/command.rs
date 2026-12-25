use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use swoomo_capture::now_ns;
use swoomo_project::{Project, State};

/// `home` holds the control socket and the recordings, so runs stay apart.
fn swoomo(home: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_swoomo"));
    c.args(args).env("XDG_RUNTIME_DIR", home).env("HOME", home).env_remove("XDG_CONFIG_HOME");
    c
}

fn output(home: &Path, args: &[&str]) -> (bool, String) {
    let o = swoomo(home, args).output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn start(home: &Path, extra: &[&str]) -> Child {
    let args = [&["record", "--fake", "--mic", "--system"], extra].concat();
    let mut child = swoomo(home, &args).stdout(Stdio::null()).stderr(Stdio::inherit()).spawn().unwrap();
    // Wait until it answers.
    for _ in 0..100 {
        if output(home, &["status"]).0 {
            return child;
        }
        sleep(50);
    }
    let _ = child.kill();
    let _ = child.wait();
    panic!("the recorder did not start");
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[test]
fn a_second_process_controls_the_recording() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let (ok, text) = output(home, &["pause"]);
    assert!(!ok && text.contains("not recording"), "{text}");

    let mut child = start(home, &["--armed"]);
    let state = || {
        let v: serde_json::Value = serde_json::from_str(&output(home, &["status"]).1).unwrap();
        (v["state"].as_str().unwrap().to_owned(), v["seconds"].as_f64().unwrap())
    };
    assert_eq!(state().0, "ready");
    assert!(output(home, &["record", "--fake"]).1.contains("already recording"));
    for (command, after) in [("begin", "recording"), ("toggle", "paused"), ("toggle", "recording"), ("pause", "paused"), ("resume", "recording")] {
        assert!(output(home, &[command]).0);
        sleep(400);
        assert_eq!(state().0, after, "after {command}");
    }
    let seconds = state().1;
    assert!((1.1..1.8).contains(&seconds), "{seconds}");
    // Recovery must leave a running recording alone.
    assert!(output(home, &["recover"]).1.contains("still recording"));

    let (ok, text) = output(home, &["stop"]);
    assert!(ok, "{text}");
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    // Stop only answers when everything is saved.
    let p = Project::open(Path::new(v["project"].as_str().unwrap())).unwrap();
    assert_eq!(p.load().unwrap().state, State::Finished);
    assert!(p.dir().starts_with(home.join("Videos/Swoomo")));
    assert!(child.wait().unwrap().success());
    assert!(output(home, &["info", p.dir().to_str().unwrap()]).1.contains("section 3"));

    // Discard removes this recording and no other.
    let mut child = start(home, &[]);
    assert!(output(home, &["discard"]).0);
    assert!(child.wait().unwrap().success());
    assert_eq!(std::fs::read_dir(home.join("Videos/Swoomo")).unwrap().count(), 1);
}

#[test]
fn ctrl_c_and_a_time_limit_save_the_recording() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let mut child = start(home, &["--name", "Signal"]);
    sleep(600);
    Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap();
    assert!(child.wait().unwrap().success());
    assert!(output(home, &["record", "--fake", "--seconds", "1", "--name", "Limit"]).1.contains("saved 1.0 s"));
    for name in ["Signal", "Limit"] {
        let p = Project::open(&home.join(format!("Videos/Swoomo/{name}.swoomo"))).unwrap();
        assert_eq!(p.load().unwrap().state, State::Finished);
    }
}

#[test]
fn bad_options_are_explained() {
    let home = tempfile::tempdir().unwrap();
    for (args, want) in [
        (&["record", "--area", "1,2,3"][..], "an area looks like"),
        (&["record", "--window", "abc"], "not a window number"),
        (&["record", "--name", "../x"], "cannot be used"),
        (&["fly"], "unknown command"),
        (&["info", "/tmp"], "not a Swoomo project"),
    ] {
        let (ok, text) = output(home.path(), args);
        assert!(!ok && text.contains(want), "{args:?}: {text}");
    }
}

/// R11: 20 recordings, each killed at a random moment.
#[test]
fn r11_a_killed_recorder_loses_under_two_seconds() {
    let mut worst = 0;
    let seed = now_ns() as u64;
    for round in 0..4u64 {
        let runs: Vec<_> = (0..5u64)
            .map(|i| {
                std::thread::spawn(move || {
                    let home = tempfile::tempdir().unwrap();
                    let mut child = start(home.path(), &[]);
                    // Between 0.4 and 5.4 seconds, different every time.
                    let wait = 400 + (seed ^ (round * 5 + i + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)) % 5000;
                    sleep(wait);
                    let at = now_ns();
                    child.kill().unwrap();
                    child.wait().unwrap();
                    let (ok, text) = output(home.path(), &["recover"]);
                    assert!(ok && text.contains("recovered"), "killed after {wait} ms: {text}");
                    let dir = home.path().join("Videos/Swoomo/Recording.swoomo");
                    let r = Project::open(&dir).unwrap().load().unwrap();
                    assert_eq!(r.state, State::Recovered);
                    let lost = (at - r.sections.last().unwrap().end_ns.unwrap()) / 1_000_000;
                    println!("killed after {wait} ms, lost {lost} ms");
                    lost
                })
            })
            .collect();
        for r in runs {
            worst = worst.max(r.join().unwrap());
        }
    }
    println!("20 kills, at most {worst} ms lost");
    assert!(worst < 2000);
}

#[test]
fn x2_a_gif_is_saved_from_the_terminal() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let mut child = start(home, &["--seconds", "1", "--name", "short", "--folder", home.to_str().unwrap()]);
    assert!(child.wait().unwrap().success());
    let project = home.join("short.swoomo");
    let export = |args: &[&str]| output(home, &[&["export", project.to_str().unwrap()], args].concat());
    let out = home.join("short.gif");
    let file = out.to_str().unwrap();
    let (ok, text) = export(&[file, "--size", "480", "--fps", "5", "--quality", "high", "--plays", "2"]);
    assert!(ok && text.contains(file), "{text}");
    let data = std::fs::read(&out).unwrap();
    // Its size, and that it starts once more.
    assert_eq!((&data[..6], u16::from_le_bytes([data[8], data[9]])), (&b"GIF89a"[..], 480));
    let again = data.windows(11).position(|w| w == b"NETSCAPE2.0").unwrap();
    assert_eq!(data[again + 11..again + 15], [3, 1, 1, 0]);

    for (args, why) in [
        (&[file][..], "exists"),
        (&[file, "--force", "--size", "4k"], "480, 720 or 1080"),
        (&[file, "--force", "--fps", "60"], "1 to 50"),
        (&[file, "--force", "--plays", "0"], "at least once"),
        (&["--plays", "2"], "only a GIF"),
        (&["--quality", "balanced"], "high, medium or small"),
    ] {
        let (ok, text) = export(args);
        assert!(!ok && text.contains(why), "{args:?}: {text}");
    }
    assert_eq!(std::fs::read(&out).unwrap(), data);
}

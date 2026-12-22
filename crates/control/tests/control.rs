//! One test, because the private folder comes from the environment of the
//! whole process.

use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;
use swoomo_control::{Report, Server, Who, private_folder, read_report, running, send, write_report};

#[test]
fn commands_reach_only_the_right_program() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: no other thread runs yet.
    unsafe { std::env::set_var("XDG_RUNTIME_DIR", dir.path()) };

    // Nothing runs yet, and the answer says so.
    assert!(!running(Who::Recorder) && !running(Who::App));
    assert_eq!(send(Who::Recorder, "stop").unwrap_err().to_string(), "Swoomo is not recording");

    let server = Server::listen(Who::Recorder).unwrap();
    assert!(running(Who::Recorder) && !running(Who::App));
    assert_eq!(Server::listen(Who::Recorder).err().unwrap().to_string(), "Swoomo is already recording");
    let answering = std::thread::spawn(move || {
        let mut seen = vec![];
        while seen.last().is_none_or(|c| c != "stop") {
            let Some(q) = server.next() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            // `running` and `listen` connect without a command.
            if q.command.is_empty() {
                continue;
            }
            seen.push(q.command.clone());
            q.answer(&if seen.len() == 1 { json!({ "error": "not now" }) } else { json!({ "ok": true }) });
        }
        seen
    });
    assert_eq!(send(Who::Recorder, "pause").unwrap_err().to_string(), "not now");
    assert_eq!(send(Who::Recorder, "stop").unwrap()["ok"], true);
    assert_eq!(answering.join().unwrap(), ["pause", "stop"]);
    assert!(!running(Who::Recorder));

    // A socket left by a crash does not block the next start.
    std::fs::write(private_folder().unwrap().join("recorder.sock"), "").unwrap();
    drop(Server::listen(Who::Recorder).unwrap());

    // The last word of a recorder that is gone.
    assert_eq!(read_report(), None);
    let r = Report { project: "/tmp/a b.swoomo".into(), seconds: 1.5, ended: "stopped".into(), ..Report::default() };
    write_report(Some(&r)).unwrap();
    assert_eq!(read_report(), Some(r));
    write_report(None).unwrap();
    assert_eq!(read_report(), None);

    // Refuses a folder that others can read, as someone else could have made it.
    let private = private_folder().unwrap();
    std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(private_folder().unwrap_err().to_string().contains("not private"));
}

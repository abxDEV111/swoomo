//! U9. New versions. This is the only place in Swoomo that speaks with the network,
//! and it sends nothing but the question for one file.
//!
//! `latest.json` lies beside every release. It says what the newest version is and
//! where its file lies, and it is signed with a key that only the owner has. So the
//! file itself can lie anywhere: its sum stands in there.
//!
//! The new file is loaded beside the old one, checked, and tried. Only then it takes
//! the old one's place, in one move, so there is never half a Swoomo. What runs goes
//! on with the old one, which stays for `swoomo update --back`.

use crate::install;
use anyhow::{Context, bail, ensure};
use ring::digest;
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use swoomo_control::config_folder;
use swoomo_control::versions::{self, Newest, Placed, Versions, is_newer, own_file, seconds_now};
use ureq::tls::{Certificate, RootCerts, TlsConfig};

/// Tests name another place, and the key that belongs to it. Who can change these
/// can change every program of this user anyway.
const FROM: &str = "SWOOMO_UPDATE_FROM";
const KEY: &str = "SWOOMO_UPDATE_KEY";
const LATEST: &str = "https://github.com/abxDEV111/swoomo/releases/latest/download/latest.json";
/// The public half of the owner's key. Never change it: every Swoomo out there would
/// refuse all updates that come after.
const OWNERS_KEY: &str = "e45818d920c45676abd89b15fdde49cd2c2926cb41aa811b32881f533fe648ae";
/// It has only a few lines, and no Swoomo has so many bytes.
const LONGEST: u64 = 256 << 10;
const LARGEST: u64 = 1 << 30;
/// Without a single byte for so long, nothing will come any more.
const PATIENCE: Duration = Duration::from_secs(30);

/// `latest.json`. The signature is for `latest` exactly as it stands there. A field
/// that this version does not know changes nothing.
#[derive(Deserialize)]
struct Signed<'a> {
    signature: &'a str,
    #[serde(borrow)]
    latest: &'a RawValue,
}

#[derive(Debug, Clone, Deserialize)]
struct Latest {
    version: String,
    #[serde(default)]
    news: BTreeMap<String, Vec<String>>,
    /// Where the AppImage lies.
    file: String,
    size: u64,
    sha256: String,
    page: String,
}

pub fn update(mut args: lexopt::Parser) -> anyhow::Result<()> {
    use lexopt::prelude::*;
    let (mut look, mut back, mut json) = (false, false, false);
    while let Some(a) = args.next()? {
        match a {
            Long("look") => look = true,
            Long("back") => back = true,
            // For the window: how far it is, in lines of JSON.
            Long("json") => json = true,
            _ => return Err(a.unexpected().into()),
        }
    }
    let mine = install::mine();
    if back {
        let v = go_back()?;
        println!("Swoomo {v} is back. It starts with the next window.");
        return Ok(());
    }
    let latest = find()?;
    if look {
        match is_newer(&latest.version, mine) {
            true => print_news(&latest, mine),
            false => println!("Swoomo {mine} is the newest version."),
        }
        return Ok(());
    }
    let Some(file) = own_file() else {
        bail!("this Swoomo is not an AppImage, so it cannot update itself. The newest one is here: {}", latest.page);
    };
    // A window may still be an older one than the file.
    let now = install::version_of(&file).unwrap_or_else(|_| mine.into());
    if !is_newer(&latest.version, &now) {
        println!("{}", if json { serde_json::json!({ "done": now }).to_string() } else { format!("Swoomo {now} is the newest version.") });
        return Ok(());
    }
    if !json {
        print_news(&latest, &now);
    }
    let _only_one = only_one()?;
    let stop = Arc::new(AtomicBool::new(false));
    for s in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        signal_hook::flag::register(s, stop.clone())?;
    }
    let mut said = None::<Instant>;
    let terminal = std::io::IsTerminal::is_terminal(&std::io::stderr());
    load_and_replace(&latest, &file, &now, |loaded| {
        if loaded == latest.size || said.is_none_or(|t| t.elapsed() > Duration::from_millis(100)) {
            said = Some(Instant::now());
            match json {
                true => println!("{}", serde_json::json!({ "loaded": loaded, "size": latest.size })),
                false if terminal => eprint!("\r{} %", loaded * 100 / latest.size.max(1)),
                false => {}
            }
        }
        !stop.load(Relaxed)
    })?;
    match json {
        true => println!("{}", serde_json::json!({ "done": latest.version })),
        false => {
            if terminal {
                eprintln!();
            }
            println!("Swoomo {} is checked and in its place. To go back: swoomo update --back", latest.version);
        }
    }
    Ok(())
}

fn print_news(latest: &Latest, now: &str) {
    println!("Swoomo {} is here. You have {now}.", latest.version);
    for line in latest.news.get("en").into_iter().flatten() {
        println!("- {line}");
    }
}

/// Asks for the newest version, and writes down what it is.
fn find() -> anyhow::Result<Latest> {
    let set = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    // An empty address is for tests that must not speak with anybody.
    let from = std::env::var(FROM).unwrap_or_else(|_| LATEST.into());
    ensure!(!from.is_empty(), "the server cannot be reached. Is this computer online?");
    let mut text = String::new();
    open(&from)?.take(LONGEST).read_to_string(&mut text).context("the answer about new versions cannot be read")?;
    let latest = read(&text, set(KEY).as_deref().unwrap_or(OWNERS_KEY))?;
    let newest = Newest { version: latest.version.clone(), news: latest.news.clone(), size: latest.size, page: latest.page.clone() };
    Versions::change(|v| (v.looked, v.newest) = (seconds_now(), Some(newest))).context("the news about versions cannot be saved")?;
    Ok(latest)
}

/// Believes only what the owner has signed.
fn read(text: &str, key: &str) -> anyhow::Result<Latest> {
    let s: Signed = serde_json::from_str(text).context("the answer about new versions cannot be read")?;
    let (key, signature) = (bytes(key).unwrap_or_default(), bytes(s.signature).unwrap_or_default());
    let genuine = UnparsedPublicKey::new(&ED25519, key).verify(s.latest.get().as_bytes(), &signature).is_ok();
    ensure!(genuine, "the answer about new versions is not from the makers of Swoomo");
    let l: Latest = serde_json::from_str(s.latest.get()).context("the answer about new versions cannot be read")?;
    ensure!(versions::number(&l.version).is_some() && (1..LARGEST).contains(&l.size), "the answer about new versions cannot be read");
    Ok(l)
}

/// "00ff" as bytes.
fn bytes(hex: &str) -> Option<Vec<u8>> {
    let digits = hex.as_bytes();
    let good = digits.len().is_multiple_of(2) && digits.iter().all(u8::is_ascii_hexdigit);
    good.then(|| hex.as_bytes().chunks(2).filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect())
}

/// Follows an address. Only tests use one without encryption, on this computer.
fn open(address: &str) -> anyhow::Result<impl Read + use<>> {
    let ours = address.starts_with("http://127.0.0.1:");
    #[expect(deprecated, reason = "it cannot keep a secret from the computers of the future, but nothing here is one")]
    let provider = rustls::crypto::ring::default_provider();
    let mut tls = TlsConfig::builder().unversioned_rustls_crypto_provider(Arc::new(provider));
    if !ours {
        // The ones that this computer trusts, also those of a company.
        let found = rustls_native_certs::load_native_certs().certs;
        ensure!(!found.is_empty(), "this computer has no list of trusted certificates");
        tls = tls.root_certs(RootCerts::Specific(Arc::new(found.iter().map(|c| Certificate::from_der(c.as_ref()).to_owned()).collect())));
    }
    let agent = ureq::Agent::config_builder().tls_config(tls.build()).https_only(!ours).user_agent("swoomo").timeout_connect(Some(PATIENCE)).timeout_recv_response(Some(PATIENCE)).timeout_per_read(Some(PATIENCE)).build().new_agent();
    match agent.get(address).call() {
        Ok(answer) => Ok(answer.into_body().into_reader()),
        Err(ureq::Error::StatusCode(404)) => bail!("no version of Swoomo has been published there yet"),
        Err(ureq::Error::StatusCode(n)) => bail!("the server cannot answer now (code {n})"),
        Err(ureq::Error::Tls(_) | ureq::Error::Rustls(_)) => bail!("there is no safe connection to the server"),
        Err(e) => {
            eprintln!("{e}");
            bail!("the server cannot be reached. Is this computer online?")
        }
    }
}

/// Two windows may ask at the same time. The second one hears why it cannot.
fn only_one() -> anyhow::Result<File> {
    let folder = config_folder()?;
    std::fs::create_dir_all(&folder)?;
    let f = File::create(folder.join("versions.lock"))?;
    ensure!(f.try_lock().is_ok(), "an update is running already");
    Ok(f)
}

/// The name of this file with something behind it.
pub fn beside(file: &Path, what: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(what);
    name.into()
}

/// `go_on` hears how much is there, and says whether to go on.
fn load_and_replace(latest: &Latest, file: &Path, now: &str, mut go_on: impl FnMut(u64) -> bool) -> anyhow::Result<()> {
    let new = beside(file, ".new");
    let done = load(latest, &new, &mut go_on).and_then(|()| {
        let unpacked = install::try_out(&new, &latest.version)?;
        install::put(&new, unpacked, file)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
        return done;
    }
    let before = beside(file, ".previous");
    Versions::change(|v| {
        v.previous = before.is_file().then(|| Placed { version: now.into(), file: before });
        v.ready = Some(Placed { version: latest.version.clone(), file: file.to_owned() });
        v.later = 0;
    })?;
    install::renew_entry(file)
}

fn load(latest: &Latest, new: &Path, go_on: &mut impl FnMut(u64) -> bool) -> anyhow::Result<()> {
    let folder = new.parent().context("path has no folder")?;
    // Something may be left of one that was interrupted.
    let _ = std::fs::remove_file(new);
    let mut out = OpenOptions::new().write(true).create_new(true).open(new).with_context(|| format!("Swoomo cannot write into the folder {}", folder.display()))?;
    let mut from = open(&latest.file)?;
    let (mut sum, mut loaded, mut room) = (digest::Context::new(&digest::SHA256), 0, vec![0; 64 << 10]);
    loop {
        ensure!(go_on(loaded), "cancelled");
        let n = match from.read(&mut room) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => {
                eprintln!("{e}");
                bail!("the download has stopped before the end")
            }
        };
        loaded += n as u64;
        ensure!(loaded <= latest.size, "the download is not the file that was announced");
        sum.update(&room[..n]);
        out.write_all(&room[..n]).context("the download cannot be saved")?;
    }
    ensure!(loaded == latest.size, "the download has stopped before the end");
    ensure!(bytes(&latest.sha256).is_some_and(|s| s == sum.finish().as_ref()), "the download is not the file that was announced");
    out.sync_all().context("the download cannot be saved")
}

/// To the version before. The one that it replaces does not come back by itself.
fn go_back() -> anyhow::Result<String> {
    let file = own_file().context("this Swoomo is not an AppImage, so it cannot go back")?;
    let before = beside(&file, ".previous");
    ensure!(before.is_file(), "there is no version to go back to");
    let _only_one = only_one()?;
    let now = install::version_of(&file).unwrap_or_else(|_| install::mine().into());
    install::put_back(&file)?;
    let version = install::version_of(&file)?;
    let ready = Placed { version: version.clone(), file: file.clone() };
    Versions::change(|v| (v.skipped, v.previous, v.ready, v.later) = (now, None, Some(ready), 0))?;
    install::renew_entry(&file)?;
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn owner() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
    }

    fn signed(latest: &str, by: &Ed25519KeyPair) -> String {
        format!("{{\n \"signature\": \"{}\",\n \"latest\": {latest}\n}}\n", hex(by.sign(latest.as_bytes()).as_ref()))
    }

    fn latest(version: &str, address: &str, content: &[u8]) -> String {
        let sum = hex(digest::digest(&digest::SHA256, content).as_ref());
        format!("{{\n  \"version\": \"{version}\",\n  \"news\": {{\"en\": [\"One\"], \"de\": [\"Eins\"]}},\n  \"file\": \"{address}\",\n  \"size\": {},\n  \"sha256\": \"{sum}\",\n  \"page\": \"https://example.org\",\n  \"from_the_future\": 1\n }}", content.len())
    }

    #[test]
    fn u9_only_what_the_owner_signed_is_believed() {
        let (owner, key) = (owner(), hex(owner().public_key().as_ref()));
        let text = signed(&latest("0.24.0", "https://example.org/a", b"abc"), &owner);
        let l = read(&text, &key).unwrap();
        assert_eq!((l.version.as_str(), l.size, l.news["de"][0].as_str()), ("0.24.0", 3, "Eins"));
        let no = |text: &str, key: &str| read(text, key).unwrap_err().to_string();
        let foreign = "the answer about new versions is not from the makers of Swoomo";
        assert_eq!(no(&text.replace("0.24.0", "0.25.0"), &key), foreign, "somebody changed it");
        assert_eq!(no(&text.replace("Eins", "Eins "), &key), foreign);
        let other = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
        assert_eq!(no(&signed(&latest("0.24.0", "https://example.org/a", b"abc"), &other), &key), foreign, "the key of somebody else");
        assert_eq!(no(&text, ""), foreign, "no key yet");
        assert_eq!(no(&text, "zz"), foreign);
        let unread = "the answer about new versions cannot be read";
        for bad in ["", "<html>", "{}", &text[..text.len() / 2]] {
            assert_eq!(no(bad, &key), unread, "{bad}");
        }
        assert_eq!(no(&signed(&latest("newest", "https://example.org/a", b"abc"), &owner), &key), unread);
        assert_eq!(no(&signed(&latest("0.24.0", "https://example.org/a", b""), &owner), &key), unread, "an empty file");
    }

    /// Answers each question with what stands there, one after the other.
    fn server(answers: Vec<Vec<u8>>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/file", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for answer in answers {
                let Ok((mut s, _)) = l.accept() else { return };
                let mut asked = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                while asked.read_line(&mut line).is_ok_and(|n| n > 2) {
                    let low = line.to_lowercase();
                    assert!(["get ", "host:", "user-agent: swoomo\r", "accept: */*"].iter().any(|k| low.starts_with(k)), "it says too much: {line}");
                    line.clear();
                }
                let _ = s.write_all(&answer);
            }
        });
        address
    }

    fn answer(length: usize, content: &[u8]) -> Vec<u8> {
        [format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n").as_bytes(), content].concat()
    }

    /// Stands for an AppImage, which cannot be made here.
    fn program(version: &str) -> Vec<u8> {
        format!("#!/bin/sh\n[ \"$1\" = --version ] || exit 1\necho swoomo {version}\n").into_bytes()
    }

    #[test]
    fn u9_a_new_file_takes_the_place_only_when_all_is_right() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Swoomo-x86_64.AppImage");
        std::fs::write(&file, program("0.23.0")).unwrap();
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let good = program("0.24.0");
        let attempt = |answer: Vec<u8>, promised: &[u8], stop: bool| {
            let text = latest("0.24.0", &server(vec![answer]), promised);
            let l: Latest = serde_json::from_str(&text).unwrap();
            let new = beside(&file, ".new");
            let r = load(&l, &new, &mut |_| !stop).and_then(|()| install::try_out(&new, &l.version)).and_then(|u| install::put(&new, u, &file));
            if r.is_err() {
                assert_eq!(std::fs::read(&file).unwrap(), program("0.23.0"), "the old one is untouched");
                std::fs::remove_file(new).unwrap();
                assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing is left");
            }
            r.map_err(|e| e.to_string())
        };
        let mut changed = good.clone();
        changed[20] ^= 1;
        let announced = Err("the download is not the file that was announced".to_owned());
        let stopped = Err("the download has stopped before the end".to_owned());
        assert_eq!(attempt(answer(good.len(), &changed), &good, false), announced);
        assert_eq!(attempt(answer(good.len() + 5, &[&good[..], b"12345"].concat()), &good, false), announced);
        assert_eq!(attempt(answer(good.len(), &good[..30]), &good, false), stopped, "the line is cut");
        assert_eq!(attempt(answer(30, &good[..30]), &good, false), stopped, "the server has only half of it");
        assert_eq!(attempt(answer(good.len(), &good), &good, true), Err("cancelled".into()));
        assert_eq!(attempt(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n".into(), &good, false), Err("no version of Swoomo has been published there yet".into()));
        assert_eq!(attempt(b"HTTP/1.1 503 Busy\r\ncontent-length: 0\r\n\r\n".into(), &good, false), Err("the server cannot answer now (code 503)".into()));
        let does_not_start = Err("the new version does not start on this computer".to_owned());
        for other in [program("0.25.0"), b"#!/bin/sh\nexit 1\n".to_vec(), b"not a program".to_vec()] {
            assert_eq!(attempt(answer(other.len(), &other), &other, false), does_not_start);
        }
        assert_eq!(attempt(answer(good.len(), &good), &good, false), Ok(()));
        assert_eq!(install::version_of(&file).unwrap(), "0.24.0");
        assert_eq!(install::version_of(&beside(&file, ".previous")).unwrap(), "0.23.0");
        install::put_back(&file).unwrap();
        assert_eq!((install::version_of(&file).unwrap().as_str(), std::fs::read_dir(dir.path()).unwrap().count()), ("0.23.0", 1));
    }

    #[test]
    fn u9_a_place_where_nobody_may_write_is_named() {
        let l: Latest = serde_json::from_str(&latest("0.24.0", "http://127.0.0.1:9/", b"abc")).unwrap();
        let e = load(&l, Path::new("/proc/Swoomo.new"), &mut |_| true).unwrap_err().to_string();
        assert_eq!(e, "Swoomo cannot write into the folder /proc");
        let dir = tempfile::tempdir().unwrap();
        let e = load(&l, &dir.path().join("new"), &mut |_| true).unwrap_err().to_string();
        assert_eq!(e, "the server cannot be reached. Is this computer online?");
    }
}

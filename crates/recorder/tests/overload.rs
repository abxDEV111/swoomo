//! Alone in its file, because it needs the whole processor.

use std::time::Duration;
use swoomo_capture::{Fake, read_marker};
use swoomo_media::{Codec, Decoder, Image, MkvReader};
use swoomo_project::{Backend, Source, SourceKind};
use swoomo_recorder::{DEFAULT_MAX_FILE, DEFAULT_MIN_FREE, Options, Recorder};

#[test]
fn switches_to_jpeg_when_h264_is_too_slow() {
    let dir = tempfile::tempdir().unwrap();
    let r = Recorder::arm(Options {
        parent: dir.path().to_owned(),
        name: "Test".into(),
        capture: Box::new(Fake { width: 1920, height: 1080, noise: true, ..Fake::default() }),
        backend: Backend::Fake,
        source: Source { kind: SourceKind::Screen, name: "Fake".into(), crop: None },
        microphone: None,
        system: None,
        camera: None,
        keys: None,
        min_free: DEFAULT_MIN_FREE,
        max_file: DEFAULT_MAX_FILE,
    })
    .unwrap();
    r.begin();
    std::thread::sleep(Duration::from_secs(4));
    let p = r.project().clone();
    let s = r.stop().unwrap();
    let rec = p.load().unwrap();
    let mut codecs = vec![];
    let mut numbers = vec![];
    for s in &rec.sections {
        let mut m = MkvReader::open(&p.media(&s.screen).unwrap()).unwrap();
        codecs.push(m.codec);
        let mut d = Decoder::new(m.codec, &m.private).unwrap();
        let mut img = Image::default();
        while let Some(k) = m.next_packet().unwrap() {
            d.decode(&k.data, &mut img).unwrap();
            numbers.push(read_marker(&img.data, img.width as usize * 4));
        }
    }
    println!("{codecs:?}: {} pictures, {} dropped", numbers.len(), s.dropped);
    // After 2 s it tries H.264 again, which is still too slow.
    assert_eq!(codecs, [Codec::H264, Codec::Jpeg, Codec::H264, Codec::Jpeg]);
    // Pure noise is far worse than any real screen. An idle laptop drops 8 to 11
    // of 240 here, a busy one 16.
    assert!(s.dropped <= 24, "{} dropped", s.dropped);
    assert!(numbers.windows(2).all(|w| w[1] > w[0]), "pictures out of order");
}

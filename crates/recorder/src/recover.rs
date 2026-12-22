use anyhow::ensure;
use swoomo_audio::{WavReader, repair_wav};
use swoomo_media::MkvReader;
use swoomo_project::{Project, State};

const FRAME_NS: i64 = 1_000_000_000 / 60;

/// Makes a project usable after the recorder died. Returns the length that
/// was saved, in nanoseconds.
pub fn recover(project: &Project) -> anyhow::Result<i64> {
    let mut r = project.load()?;
    ensure!(r.state == State::Recording, "this recording was already saved");
    let mut kept = vec![];
    for mut s in std::mem::take(&mut r.sections) {
        // A section without one readable picture has nothing to show.
        let Ok(mut video) = MkvReader::open(&project.media(&s.screen)?) else { continue };
        let mut last = None;
        while let Ok(Some(p)) = video.next_packet() {
            last = Some(p.t);
        }
        let Some(last) = last else { continue };
        let mut length = last + FRAME_NS;
        for slot in [&mut s.microphone, &mut s.system] {
            let Some(name) = slot else { continue };
            let path = project.media(name)?;
            if repair_wav(&path).is_err() {
                *slot = None;
                continue;
            }
            let w = WavReader::open(&path)?;
            // The picture may have stood still while the sound went on.
            length = length.max((w.samples as i128 * 1_000_000_000 / i128::from(w.rate)) as i64);
        }
        s.end_ns.get_or_insert(s.start_ns + length);
        kept.push(s);
    }
    ensure!(!kept.is_empty(), "nothing was saved before the recorder stopped");
    r.sections = kept;
    r.state = State::Recovered;
    project.save(&r)?;
    Ok(r.sections.iter().filter_map(|s| Some(s.end_ns? - s.start_ns)).sum())
}

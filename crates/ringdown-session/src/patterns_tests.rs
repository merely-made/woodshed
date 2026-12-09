//! Patterns over USB with a temporary directory standing in for the volume,
//! and the guitar export read back with `midly`.
use super::*;
use midi_runtime::testing::Bench;
use midly::{MetaMessage, Smf, Timing, TrackEventKind};
use ringdown_model::{Intro, Settings, WrittenFile};
use std::path::PathBuf;

struct Fixture {
    session: Session,
    drums: PathBuf,
    settings: PathBuf,
    _dir: tempfile::TempDir,
    _bench: Bench,
}

/// A fake `HYVIBE/Drums` with a factory file, a file Ringdown wrote (its
/// hash in the manifest), and one Ringdown wrote that has since changed.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let volume = dir.path().join("HYVIBE");
    let drums = volume.join("Drums");
    std::fs::create_dir_all(&drums).unwrap();
    std::fs::write(drums.join("01-Factory.mid"), b"factory").unwrap();
    std::fs::write(drums.join("02-Mine.mid"), b"mine").unwrap();
    std::fs::write(drums.join("03-Changed.mid"), b"changed later").unwrap();
    std::fs::write(drums.join("readme.txt"), b"not a pattern").unwrap();
    let settings = dir.path().join("settings.json");
    let stored = Settings {
        usb_volume_override: Some(volume),
        written_files: vec![
            WrittenFile {
                name: "02-Mine.mid".into(),
                sha256: usb::sha256(b"mine"),
            },
            WrittenFile {
                name: "03-Changed.mid".into(),
                sha256: usb::sha256(b"as written"),
            },
        ],
        ..Settings::default()
    };
    std::fs::write(&settings, serde_json::to_vec(&stored).unwrap()).unwrap();
    let bench = Bench::new();
    let session = Session::open(bench.handle.clone(), settings.clone());
    session.watch_usb(true);
    session.load_bundled_kit();
    Fixture {
        session,
        drums,
        settings,
        _dir: dir,
        _bench: bench,
    }
}

fn files(session: &Session) -> Vec<(String, bool)> {
    session
        .snapshot()
        .drum_files
        .into_iter()
        .map(|file| (file.name, file.locked))
        .collect()
}
fn notice(session: &Session) -> String {
    session.snapshot().patterns.notice.unwrap_or_default()
}
fn manifest(path: &Path) -> Vec<String> {
    let stored: Settings = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    stored
        .written_files
        .into_iter()
        .map(|file| file.name)
        .collect()
}
fn send(session: &Session, name: &str) {
    session.send(Command::SendPattern { name: name.into() });
}

#[test]
fn listing_locks_every_file_the_manifest_does_not_match() {
    let f = fixture();
    let snapshot = f.session.snapshot();
    assert_eq!(snapshot.route(Route::Usb).phase, Phase::Ready);
    assert_eq!(
        files(&f.session),
        [
            ("01-Factory.mid".to_string(), true),
            ("02-Mine.mid".to_string(), false),
            ("03-Changed.mid".to_string(), true),
        ]
    );
}

#[test]
fn a_locked_target_is_refused_and_untouched() {
    let f = fixture();
    send(&f.session, "Factory");
    assert!(
        notice(&f.session).contains("locked"),
        "{}",
        notice(&f.session)
    );
    assert_eq!(
        std::fs::read(f.drums.join("01-Factory.mid")).unwrap(),
        b"factory"
    );
    assert_eq!(manifest(&f.settings).len(), 2);
}

#[test]
fn new_files_take_the_next_number_and_enter_the_manifest() {
    let f = fixture();
    send(&f.session, "Groove Two");
    let written = f.drums.join("04-Groove_Two.mid");
    let bytes = std::fs::read(&written).unwrap();
    assert_eq!(bytes, f.session.guitar_file().unwrap().bytes);
    assert!(manifest(&f.settings).contains(&"04-Groove_Two.mid".to_string()));
    assert!(files(&f.session).contains(&("04-Groove_Two.mid".to_string(), false)));
    // No temporary file is left behind; nothing else changed.
    let names: Vec<_> = std::fs::read_dir(&f.drums)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 5, "{names:?}");
    // An empty name falls back to the pattern's id.
    send(&f.session, "");
    assert!(f.drums.join("05-backbeat.mid").exists());
}

#[test]
fn no_free_file_number_is_refused_in_words() {
    let f = fixture();
    std::fs::write(f.drums.join("4294967295-x.mid"), b"last").unwrap();
    send(&f.session, "Groove");
    assert!(
        notice(&f.session).contains("No file number is free after 4294967295"),
        "{}",
        notice(&f.session)
    );
    let count = std::fs::read_dir(&f.drums).unwrap().count();
    assert_eq!(count, 5, "nothing written");
}

#[test]
fn replacing_an_unlocked_file_asks_first() {
    let f = fixture();
    send(&f.session, "Mine");
    assert_eq!(
        f.session.snapshot().patterns.replace.as_deref(),
        Some("02-Mine.mid")
    );
    assert_eq!(std::fs::read(f.drums.join("02-Mine.mid")).unwrap(), b"mine");
    f.session.send(Command::CancelReplace);
    assert!(f.session.snapshot().patterns.replace.is_none());
    assert_eq!(std::fs::read(f.drums.join("02-Mine.mid")).unwrap(), b"mine");
    send(&f.session, "mine");
    f.session.send(Command::ConfirmReplace);
    let bytes = std::fs::read(f.drums.join("02-Mine.mid")).unwrap();
    assert_eq!(bytes, f.session.guitar_file().unwrap().bytes);
    assert!(files(&f.session).contains(&("02-Mine.mid".to_string(), false)));
    assert_eq!(
        manifest(&f.settings).len(),
        2,
        "the entry was updated, not added"
    );
}

/// A disk whose read-back returns other bytes than were written.
struct Corrupt;
impl usb::Disk for Corrupt {
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        let mut bytes = std::fs::read(path)?;
        bytes.push(0);
        Ok(bytes)
    }
    fn create(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        usb::StdDisk.create(path, bytes)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        usb::StdDisk.rename(from, to)
    }
}

#[test]
fn a_read_back_mismatch_is_reported_and_not_recorded() {
    let f = fixture();
    f.session.0.borrow_mut().patterns.disk = Box::new(Corrupt);
    send(&f.session, "Groove");
    assert!(
        notice(&f.session).contains("read back differently"),
        "{}",
        notice(&f.session)
    );
    assert_eq!(manifest(&f.settings), ["02-Mine.mid", "03-Changed.mid"]);
    // The file stays where it is, locked: Ringdown cannot vouch for it.
    assert!(files(&f.session).contains(&("04-Groove.mid".to_string(), true)));
}

#[test]
fn without_a_volume_send_refuses_and_export_writes_the_same_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let bench = Bench::new();
    let session = Session::open(bench.handle.clone(), dir.path().join("settings.json"));
    session.send(Command::SetUsbVolume(Some(dir.path().join("absent"))));
    session.load_bundled_kit();
    send(&session, "Groove");
    assert!(
        notice(&session).contains("Export to file"),
        "{}",
        notice(&session)
    );
    assert_eq!(session.snapshot().route(Route::Usb).phase, Phase::Off);
    let path = dir.path().join("groove.mid");
    session.send(Command::ExportPattern { path: path.clone() });
    assert_eq!(
        std::fs::read(path).unwrap(),
        session.guitar_file().unwrap().bytes
    );
}

/// Absolute-tick events of the one track, without EndOfTrack, and its length.
fn events(bytes: &[u8]) -> (u16, Vec<(u32, String)>, u32) {
    let smf = Smf::parse(bytes).unwrap();
    assert_eq!(smf.tracks.len(), 1, "format 0: one track");
    let Timing::Metrical(ppq) = smf.header.timing else {
        panic!("metrical timing");
    };
    let mut tick = 0;
    let mut out = Vec::new();
    let mut end = None;
    for event in &smf.tracks[0] {
        tick += u32::from(event.delta);
        match event.kind {
            TrackEventKind::Meta(MetaMessage::EndOfTrack) => end = Some(tick),
            kind => out.push((tick, format!("{kind:?}"))),
        }
    }
    (ppq.as_int(), out, end.expect("end of track"))
}

#[test]
fn export_is_five_bars_of_four_four_at_any_tempo() {
    let f = fixture();
    for bpm in [100.0, 140.0] {
        f.session.send(Command::SetPatternTempo(bpm));
        let file = f.session.guitar_file().unwrap();
        assert_eq!((file.bars, file.untested_on_guitar), (5, false));
        let (ppq, events, end) = events(&file.bytes);
        assert_eq!(ppq, 480);
        assert_eq!(file.bar_ticks, 4 * 480, "a 4/4 bar is four quarters");
        assert_eq!(end, 5 * file.bar_ticks);
        let tempo = (60_000_000.0 / bpm).round() as u32;
        assert!(
            events[0].1.contains(&format!("Tempo(u24({tempo}))")),
            "{:?}",
            events[0]
        );
        let tempos = events.iter().filter(|(_, e)| e.contains("Tempo")).count();
        assert_eq!(tempos, 1, "tempo is stated once");
    }
    f.session.send(Command::SetGuitarExport(GuitarExport {
        intro: Intro::FirstBar,
        body_bars: 2,
    }));
    let file = f.session.guitar_file().unwrap();
    assert_eq!((file.bars, file.untested_on_guitar), (3, true));
}

#[test]
fn lead_in_variants_differ_only_in_the_first_bar() {
    let f = fixture();
    let mut bodies = Vec::new();
    let mut leads = Vec::new();
    for intro in [Intro::FirstBar, Intro::CountIn, Intro::Silent] {
        f.session.send(Command::SetGuitarExport(GuitarExport {
            intro,
            body_bars: 4,
        }));
        let file = f.session.guitar_file().unwrap();
        let bar = file.bar_ticks;
        let (_, events, end) = events(&file.bytes);
        assert_eq!(end, 5 * bar);
        // A first-bar note-off on the barline still belongs to the first bar.
        let (lead, body): (Vec<_>, Vec<_>) = events
            .into_iter()
            .partition(|(tick, e)| *tick < bar || (*tick == bar && e.contains("NoteOff")));
        leads.push(lead.iter().filter(|(_, e)| e.contains("NoteOn")).count());
        bodies.push(body);
    }
    assert_eq!(bodies[0], bodies[1]);
    assert_eq!(bodies[0], bodies[2]);
    let per_bar = bodies[0]
        .iter()
        .filter(|(_, e)| e.contains("NoteOn"))
        .count()
        / 4;
    assert_eq!(
        leads,
        [per_bar, 4, 0],
        "first bar, one hit per beat, silence"
    );
}

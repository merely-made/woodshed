//! R7: the guitar's newest loop copied out over USB and over the app link.
use super::*;
use crate::loopfile::{LoopMeta, fixture};
use crate::testing::{ScriptedAppLink, ScriptedLoop};
use midi_runtime::testing::Bench;
use ringdown_model::Route;
use std::time::{Duration, SystemTime};

fn meta(bpm: u32, meter: (u32, u32), bars: u32, partial: u32) -> LoopMeta {
    LoopMeta {
        version: 1,
        tempo_bpm: bpm,
        beats_per_bar: meter.0,
        beat_unit: meter.1,
        bars,
        partial,
    }
}
fn open() -> (Session, Bench, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let bench = Bench::new();
    let session = Session::open(bench.handle.clone(), dir.path().join("settings.json"));
    (session, bench, dir)
}
fn write_aged(path: &std::path::Path, bytes: &[u8], age_s: u64) {
    std::fs::write(path, bytes).unwrap();
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(age_s))
        .unwrap();
}
fn listing(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn usb_copies_the_newest_loop_with_its_header_and_leaves_the_volume_alone() {
    let (session, _bench, dir) = open();
    let volume = dir.path().join("HYVIBE");
    let loops = volume.join(LOOPS);
    std::fs::create_dir_all(&loops).unwrap();
    let newest = fixture(meta(200, (7, 8), 4, 0), 44_100, &[1, -1, 2, -2]);
    // The higher name is older: modification time decides.
    write_aged(
        &loops.join("loop0009.wav"),
        &fixture(meta(120, (4, 4), 8, 0), 44_100, &[0; 4]),
        600,
    );
    write_aged(&loops.join("loop0002.wav"), &newest, 5);
    std::fs::write(loops.join("notes.txt"), b"not a loop").unwrap();
    session.send(Command::SetUsbVolume(Some(volume.clone())));
    let out = dir.path().join("guitar-loops");

    session.fetch_guitar_loop(&out);
    let fetched = session.take_fetched_loops();
    assert_eq!(
        fetched,
        [FetchedLoop {
            path: out.join("loop0002.wav"),
            bpm: 200,
            meter: (7, 8),
            bars: 4,
            partial: Some(false),
            route: Route::Usb,
        }]
    );
    assert_eq!(std::fs::read(&fetched[0].path).unwrap(), newest);
    assert!(
        session
            .snapshot()
            .notice
            .unwrap()
            .contains("200 BPM, 7/8, 4 bars")
    );
    assert!(session.take_fetched_loops().is_empty());

    // A second fetch never overwrites the first copy.
    session.fetch_guitar_loop(&out);
    assert_eq!(
        session.take_fetched_loops()[0].path,
        out.join("loop0002-2.wav")
    );
    assert_eq!(
        listing(&loops),
        ["loop0002.wav", "loop0009.wav", "notes.txt"]
    );
}

#[test]
fn usb_refuses_a_wav_without_the_header_and_copies_nothing() {
    let (session, _bench, dir) = open();
    let volume = dir.path().join("HYVIBE");
    std::fs::create_dir_all(volume.join(LOOPS)).unwrap();
    let mut plain = fixture(meta(90, (4, 8), 4, 0), 48_000, &[0; 8]);
    plain[20] = b'X';
    std::fs::write(volume.join(LOOPS).join("loop0001.wav"), plain).unwrap();
    session.send(Command::SetUsbVolume(Some(volume)));
    let out = dir.path().join("guitar-loops");
    session.fetch_guitar_loop(&out);
    assert!(session.take_fetched_loops().is_empty());
    let notice = session.snapshot().notice.unwrap();
    assert!(
        notice.starts_with("Guitar loop not copied: loop0001.wav: no loop header"),
        "{notice}"
    );
    assert!(!out.exists() || listing(&out).is_empty());
}

#[test]
fn with_no_route_the_notice_says_what_to_connect() {
    let (session, _bench, dir) = open();
    session.send(Command::SetUsbVolume(Some(dir.path().join("absent"))));
    session.fetch_guitar_loop(&dir.path().join("out"));
    assert!(session.take_fetched_loops().is_empty());
    assert!(
        session
            .snapshot()
            .notice
            .unwrap()
            .contains("Connect the app link")
    );
}

#[test]
fn the_app_link_fetch_lands_a_new_file_with_its_header_values() {
    let (session, _bench, dir) = open();
    let bytes = fixture(meta(160, (4, 8), 8, 0), 44_100, &[3; 16]);
    let link = ScriptedAppLink::with_loop(ScriptedLoop {
        bytes: bytes.clone(),
        bpm: 160,
        meter: (4, 8),
        bars: 8,
    });
    session.set_app_link(Box::new(link.clone()));
    session.send(Command::Connect(Route::App));
    session.poll();
    session.poll();
    let out = dir.path().join("guitar-loops");
    session.fetch_guitar_loop(&out);
    assert!(session.take_fetched_loops().is_empty(), "answered on poll");
    session.poll();
    let fetched = session.take_fetched_loops();
    assert_eq!(fetched.len(), 1);
    let fetched = &fetched[0];
    assert_eq!((fetched.bpm, fetched.meter, fetched.bars), (160, (4, 8), 8));
    assert_eq!((fetched.route, fetched.partial), (Route::App, None));
    assert!(fetched.path.starts_with(&out));
    assert_eq!(std::fs::read(&fetched.path).unwrap(), bytes);
    let fetches = link
        .requests()
        .into_iter()
        .filter(|r| matches!(r, AppRequest::FetchLatestLoop { .. }))
        .count();
    assert_eq!(fetches, 1);
}

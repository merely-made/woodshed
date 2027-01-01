//! The shipped MIDI mod, built for real and loaded as a component.
use audio_packs::{PackEdit, PackSelection};
use pattern_export::ExportMod;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

fn component() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../midi-export-guest");
        let mut cargo = Command::new("cargo");
        cargo
            .current_dir(&root)
            .args(["build", "--release", "--target", "wasm32-wasip2"])
            .args(["--target-dir", "target"]);
        // The guest has its own toolchain and workspace; none of ours may leak in.
        for (key, _) in std::env::vars() {
            let ours = ["CARGO", "RUSTC", "RUSTUP_TOOLCHAIN", "RUSTFLAGS"];
            if ours.iter().any(|prefix| key.starts_with(prefix)) && key != "CARGO_HOME" {
                cargo.env_remove(key);
            }
        }
        assert!(
            cargo.status().expect("run cargo").success(),
            "the mod builds"
        );
        std::fs::read(root.join("target/wasm32-wasip2/release/midi_export_guest.wasm")).unwrap()
    })
}

fn kit(edits: impl IntoIterator<Item = PackEdit>) -> PackSelection {
    let kit = audio_packs::files::load(Path::new("bundled"), None).unwrap();
    edits
        .into_iter()
        .fold(kit, |kit, edit| kit.edit(&kit.revision(), edit).unwrap())
}

#[test]
fn the_mod_writes_a_twelve_bar_midi_file_with_its_fill() {
    let exporter = ExportMod::load(component()).unwrap();
    assert_eq!(exporter.format().extension, "mid");
    let fill = PackEdit::CycleStep {
        track: 1,
        step: 12 * 16 - 1,
    };
    let kit = kit([PackEdit::ExtendTo(12), fill]);
    let voices = kit.midi_mappings().unwrap();
    let bytes = exporter.write(kit.pattern(), &voices).unwrap().unwrap();
    assert_eq!(
        bytes,
        kit.midi().unwrap().bytes,
        "the same file the apps write"
    );

    let smf = midly::Smf::parse(&bytes).unwrap();
    assert_eq!(smf.header.timing, midly::Timing::Metrical(480.into()));
    let mut tick = 0;
    let mut snares = Vec::new();
    for event in &smf.tracks[0] {
        tick += u32::from(event.delta);
        if let midly::TrackEventKind::Midi {
            message: midly::MidiMessage::NoteOn { key, .. },
            ..
        } = event.kind
        {
            if key == 38 {
                snares.push(tick);
            }
        }
    }
    let bar = 4 * 480;
    assert_eq!(tick, 12 * bar);
    assert_eq!(snares.len(), 12 * 2 + 1);
    assert_eq!(snares.last(), Some(&(12 * bar - 120)));
}

#[test]
fn a_refusal_comes_back_in_words_and_the_mod_stays_usable() {
    let exporter = ExportMod::load(component()).unwrap();
    let kit = kit([]);
    let voices = kit.midi_mappings().unwrap();
    let unmapped = vec![None; voices.len()];
    let refused = exporter.write(kit.pattern(), &unmapped).unwrap();
    assert!(refused.unwrap_err().contains("no MIDI mapping"));
    assert!(exporter.write(kit.pattern(), &voices).unwrap().is_ok());
}

#[test]
fn other_bytes_are_not_an_exporter() {
    assert!(ExportMod::load(b"not a component").is_err());
    let empty_component = b"\0asm\x0d\0\x01\0";
    assert!(ExportMod::load(empty_component).is_err());
}

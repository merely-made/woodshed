pub mod backing_phrase;
pub mod calibration;
pub mod capture_feed;
pub mod chord_audio;
pub mod engine;
pub mod input;
pub use woodshed_instrument::midi;
pub mod offline;
pub mod onset;
pub mod output_runtime;
pub use audio_packs::samples;
pub use audio_pattern::{sequencer, sound};
pub mod song;

pub use backing_phrase::{BackingEvent, BackingPhrase};
pub use calibration::{CalibrationOutcome, CalibrationSession, estimate_latency_from_pairs};
pub use chord_audio::{ChordRender, render_chord};
pub use engine::AudioError;
pub use input::{
    Analyzer, DetectedNote, DetectedNoteName, DetectorKind, InputEngine, InputEngineBuilder,
    InputHealth, LooperCaptureAnalyzer, LooperCaptureHandle, PitchAnalyzer, TunerEngine,
    TunerHandle, TunerSnapshot,
};
pub use midi::{
    MidiClockSync, MidiError, MidiEvent, MidiIn, MidiInState, MidiOut,
    list_input_ports as list_midi_input_ports, list_output_ports as list_midi_output_ports,
};
pub use offline::{
    SongExportError, SongExportReport, export_song_wav_to, export_wav, render_pattern,
};
pub use onset::{
    DetectedOnset, OnsetAnalyzer, OnsetDetector, OnsetHandle, OnsetSnapshot, estimate_bpm,
};
pub use output_runtime::{OutputError, OutputRuntime, OutputSnapshot};
pub use samples::{SampleBank, SampleError};
pub use sequencer::{SequencerPattern, Step, Subdivision, TimeSignature, Track};
pub use song::{Bar, ChordRef, PendingChange, Song, SongCursor, SongError};
pub use sound::{SampleBuffer, Sound};

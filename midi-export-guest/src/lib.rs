wit_bindgen::generate!({
    path: "../crates/pattern-export/wit",
    world: "pattern-exporter",
});

use audio_pattern::midi::{MidiVoice, export_midi};
use audio_pattern::{SequencerPattern, Sound, Step, Subdivision, TimeSignature, Track};
use exports::mere::music::pattern_export::{Format, Guest};
use mere::music::patterns;

struct Midi;

fn track(source: patterns::Track) -> Track {
    let step = |step| match step {
        patterns::Step::Rest => Step::Empty,
        patterns::Step::Hit => Step::Active { accent: false },
        patterns::Step::Accent => Step::Active { accent: true },
    };
    Track {
        name: source.name,
        steps: source.steps.into_iter().map(step).collect(),
        // MIDI carries notes, not sounds; the exporter never reads this.
        sound: Sound::click(),
        muted: source.muted,
    }
}

fn voice(source: patterns::Voice) -> MidiVoice {
    MidiVoice {
        channel: source.channel,
        note: source.note,
        velocity: source.velocity,
        accent_velocity: source.accent_velocity,
        gate_percent: source.gate_percent,
    }
}

impl Guest for Midi {
    fn describe() -> Format {
        Format {
            label: "MIDI file".into(),
            extension: "mid".into(),
            media_type: "audio/midi".into(),
        }
    }

    fn write(source: patterns::Pattern) -> Result<Vec<u8>, String> {
        let voices: Vec<_> = source.tracks.iter().map(|t| t.voice.map(voice)).collect();
        let pattern = SequencerPattern {
            bpm: source.tempo,
            time_signature: TimeSignature::new(source.meter.beats, source.meter.unit),
            subdivision: Subdivision {
                divisions_per_beat: source.steps_per_beat,
            },
            tracks: source.tracks.into_iter().map(track).collect(),
        };
        export_midi(&pattern, &voices)
            .map(|file| file.bytes)
            .map_err(|refusal| refusal.0)
    }
}

export!(Midi);

//! Any app that holds a step pattern can write it through a mod: load the
//! component once, name its format in a menu, and save the bytes it returns.
//! The mod gets one pattern and no host function, file or device.
#![forbid(unsafe_code)]

use audio_pattern::midi::MidiVoice;
use audio_pattern::{SequencerPattern, Step};
use guest_sandbox::{Budget, Floor, Guest, GuestStore, Watchdog};
use wasmtime::component::{Component, Linker};
use wasmtime::{Engine, Result, bail};

mod bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "pattern-exporter",
        exports: { default: async },
    });
}
use bindings::PatternExporter;
use bindings::mere::music::patterns;

pub use bindings::exports::mere::music::pattern_export::Format;

pub struct ExportMod {
    engine: Engine,
    component: Component,
    format: Format,
    _watchdog: Watchdog,
}

impl ExportMod {
    /// # Errors
    /// Refuses bytes that are not a pattern-exporter component, one that asks
    /// for more than the sandbox gives, and one whose format has no usable
    /// name or extension.
    pub fn load(bytes: &[u8]) -> Result<Self> {
        let engine = guest_sandbox::guarded_engine()?;
        let watchdog = guest_sandbox::watchdog(&engine);
        let component = guest_sandbox::compile(&engine, bytes)?;
        let (mut store, exporter) = instance(&engine, &component)?;
        let exports = exporter.mere_music_pattern_export();
        let format = store.run(|s| exports.call_describe(s))?;
        let plain = |c: char| c.is_ascii_alphanumeric();
        if format.label.trim().is_empty()
            || format.label.chars().any(char::is_control)
            || !(1..=8).contains(&format.extension.len())
            || !format.extension.chars().all(plain)
        {
            bail!("the mod describes its format with an unusable name or extension");
        }
        Ok(Self {
            engine,
            component,
            format,
            _watchdog: watchdog,
        })
    }

    pub fn format(&self) -> &Format {
        &self.format
    }

    /// Each call runs in a fresh instance, so one pattern can't reach another.
    ///
    /// # Errors
    /// The outer error is the mod failing; the inner one is the mod refusing
    /// this pattern, in words to show the player.
    pub fn write(
        &self,
        pattern: &SequencerPattern,
        voices: &[Option<MidiVoice>],
    ) -> Result<std::result::Result<Vec<u8>, String>> {
        pattern.validate()?;
        if voices.len() != pattern.tracks.len() {
            bail!("MIDI mappings must cover the pattern's tracks");
        }
        let source = portable(pattern, voices);
        let (mut store, exporter) = instance(&self.engine, &self.component)?;
        let exports = exporter.mere_music_pattern_export();
        store.run(|s| exports.call_write(s, &source))
    }
}

fn instance(engine: &Engine, component: &Component) -> Result<(GuestStore<()>, PatternExporter)> {
    let mut linker: Linker<Guest<()>> = Linker::new(engine);
    guest_sandbox::link_wasi(&mut linker, Floor::Pure)?;
    let mut store = GuestStore::new(engine, Floor::Pure, Budget::pure(), vec![], ())?;
    let exporter = store.run(|s| PatternExporter::instantiate_async(s, component, &linker))?;
    Ok((store, exporter))
}

fn portable(pattern: &SequencerPattern, voices: &[Option<MidiVoice>]) -> patterns::Pattern {
    let step = |step: &Step| match step {
        Step::Empty => patterns::Step::Rest,
        Step::Active { accent: false } => patterns::Step::Hit,
        Step::Active { accent: true } => patterns::Step::Accent,
    };
    let voice = |voice: MidiVoice| patterns::Voice {
        channel: voice.channel,
        note: voice.note,
        velocity: voice.velocity,
        accent_velocity: voice.accent_velocity,
        gate_percent: voice.gate_percent,
    };
    let tracks = pattern.tracks.iter().zip(voices);
    patterns::Pattern {
        tempo: pattern.bpm,
        meter: patterns::Meter {
            beats: pattern.time_signature.numerator,
            unit: pattern.time_signature.denominator,
        },
        steps_per_beat: pattern.subdivision.divisions_per_beat,
        tracks: tracks
            .map(|(track, mapped)| patterns::Track {
                name: track.name.clone(),
                steps: track.steps.iter().map(step).collect(),
                muted: track.muted,
                voice: mapped.map(voice),
            })
            .collect(),
    }
}

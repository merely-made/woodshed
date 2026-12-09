// SPDX-License-Identifier: MPL-2.0
//! The guitar's pattern file (GUI plan R5): one lead-in bar plus `body_bars`
//! of the selected pattern, as one format-0 file.
//!
//! The AP3 receipts record that the guitar plays a custom file's first bar
//! once and repeats the next four (4/4 only). Each bar is written by the
//! generic one-bar `audio_pattern::midi::export_midi`, unchanged; this module
//! only lays the bars end to end on one track.
use audio_packs::PackSelection;
use audio_pattern::{SequencerPattern, Step};
use midly::{Format, Header, MetaMessage, Smf, Timing, TrackEvent, TrackEventKind};
use ringdown_model::{GuitarExport, Intro};

/// One file ready for the guitar's `/Drums` folder or a chosen path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuitarFile {
    pub bytes: Vec<u8>,
    /// Lead-in plus body.
    pub bars: u32,
    pub ticks_per_quarter: u16,
    pub bar_ticks: u32,
    /// Only the five-bar 4/4 shape has been observed on the guitar.
    pub untested_on_guitar: bool,
}

/// The lead-in bar's pattern: the first bar itself, a count-in, or silence.
fn lead_in(body: &SequencerPattern, intro: Intro) -> SequencerPattern {
    let mut lead = body.clone();
    match intro {
        Intro::FirstBar => {},
        Intro::Silent => {
            for track in &mut lead.tracks {
                track.steps.fill(Step::Empty);
            }
        },
        Intro::CountIn => {
            // One hit per beat, the downbeat accented, on the first sounding
            // track; every other track rests. A kit with no sounding track
            // counts in silently.
            let per_beat = usize::from(lead.subdivision.divisions_per_beat.max(1));
            let voice = lead.tracks.iter().position(|track| !track.muted);
            for (index, track) in lead.tracks.iter_mut().enumerate() {
                for (step, value) in track.steps.iter_mut().enumerate() {
                    *value = if Some(index) == voice && step % per_beat == 0 {
                        Step::Active { accent: step == 0 }
                    } else {
                        Step::Empty
                    };
                }
            }
        },
    }
    lead
}

/// Events of a one-bar export, with absolute ticks, without its EndOfTrack.
fn bar_events(bytes: &[u8]) -> Result<Vec<(u32, TrackEventKind<'_>)>, String> {
    let smf = Smf::parse(bytes).map_err(|error| format!("Bar export did not parse: {error}"))?;
    let track = smf
        .tracks
        .into_iter()
        .next()
        .ok_or("Bar export has no track")?;
    let mut tick = 0u32;
    Ok(track
        .into_iter()
        .filter_map(|event| {
            tick += u32::from(event.delta);
            (event.kind != TrackEventKind::Meta(MetaMessage::EndOfTrack))
                .then_some((tick, event.kind))
        })
        .collect())
}

/// Build the file. `untested_on_guitar` is set for any shape other than the
/// observed one: 4/4 with a four-bar body.
///
/// # Errors
/// The pattern cannot be exported (no mapping for a sounding track, a tempo
/// MIDI cannot carry) or `body_bars` is zero.
pub fn build(selection: &PackSelection, export: GuitarExport) -> Result<GuitarFile, String> {
    if export.body_bars == 0 {
        return Err("Guitar export needs at least one body bar".into());
    }
    let body = selection.pattern();
    let mappings = selection
        .midi_mappings()
        .map_err(|error| error.to_string())?;
    let export_bar = |pattern: &SequencerPattern| {
        audio_pattern::midi::export_midi(pattern, &mappings).map_err(|error| error.0)
    };
    let lead = export_bar(&lead_in(body, export.intro))?;
    let bar = export_bar(body)?;
    let bar_ticks = bar.length_ticks;
    let mut events = bar_events(&lead.bytes)?;
    let body_events = bar_events(&bar.bytes)?;
    for index in 1..=u32::from(export.body_bars) {
        let offset = bar_ticks * index;
        // Tempo and meter are stated once, at the start of the file.
        events.extend(
            body_events
                .iter()
                .filter(|(_, kind)| !matches!(kind, TrackEventKind::Meta(_)))
                .map(|(tick, kind)| (tick + offset, *kind)),
        );
    }
    let bars = 1 + u32::from(export.body_bars);
    events.push((
        bar_ticks * bars,
        TrackEventKind::Meta(MetaMessage::EndOfTrack),
    ));
    let mut previous = 0;
    let track = events
        .into_iter()
        .map(|(tick, kind)| {
            let delta = tick - previous;
            previous = tick;
            TrackEvent {
                delta: delta.into(),
                kind,
            }
        })
        .collect();
    let smf = Smf {
        header: Header::new(
            Format::SingleTrack,
            Timing::Metrical(bar.ticks_per_quarter.into()),
        ),
        tracks: vec![track],
    };
    let mut bytes = Vec::new();
    smf.write_std(&mut bytes)
        .map_err(|error| format!("MIDI encoding: {error}"))?;
    let meter = body.time_signature;
    Ok(GuitarFile {
        bytes,
        bars,
        ticks_per_quarter: bar.ticks_per_quarter,
        bar_ticks,
        untested_on_guitar: (meter.numerator, meter.denominator) != (4, 4) || export.body_bars != 4,
    })
}

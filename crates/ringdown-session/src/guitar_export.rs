use audio_packs::PackSelection;
use audio_pattern::midi::MidiVoice;
use audio_pattern::{SequencerPattern, Step};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
use ringdown_model::{GUITAR_BODY_BARS, GuitarExport, Intro};

/// The notes the H2's soundfont plays, from HyVibe's drum loop spec (2026-12-14).
pub const KIT: [u8; 10] = [36, 37, 38, 42, 44, 46, 49, 51, 52, 78];
const DRUM_CHANNEL: u8 = 10;
const CLOSED_HAT: u8 = 42;
const PEDAL_HAT: u8 = 44;
const ALL_NOTES_OFF: u8 = 123;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuitarFile {
    pub bytes: Vec<u8>,
    pub bars: u32,
    pub ticks_per_quarter: u16,
    pub bar_ticks: u32,
    pub untested_on_guitar: bool,
    /// Why the guitar would play this file wrongly; Send refuses it.
    pub refusal: Option<String>,
    /// Tracks the guitar has no sound for.
    pub silent: Vec<String>,
}

fn lead_in(
    body: &SequencerPattern,
    mappings: &[Option<MidiVoice>],
    intro: Intro,
) -> SequencerPattern {
    let mut lead = body.bar(0);
    match intro {
        Intro::FirstBar => {},
        Intro::Silent => {
            for track in &mut lead.tracks {
                track.steps.fill(Step::Empty);
            }
        },
        Intro::CountIn => {
            let per_beat = usize::from(lead.subdivision.divisions_per_beat.max(1));
            let hat = |track: usize| {
                mappings[track].is_some_and(|voice| {
                    voice.channel == DRUM_CHANNEL && [CLOSED_HAT, PEDAL_HAT].contains(&voice.note)
                })
            };
            let heard = |track: &usize| !lead.tracks[*track].muted;
            let voice = (0..lead.tracks.len())
                .filter(heard)
                .find(|track| hat(*track))
                .or_else(|| (0..lead.tracks.len()).find(heard));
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

fn midi_events(bytes: &[u8]) -> Result<Vec<(u32, TrackEventKind<'_>)>, String> {
    let smf =
        Smf::parse(bytes).map_err(|error| format!("Pattern export did not parse: {error}"))?;
    let track = smf
        .tracks
        .into_iter()
        .next()
        .ok_or("Pattern export has no track")?;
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

const LONGEST_BODY: u8 = GUITAR_BODY_BARS[GUITAR_BODY_BARS.len() - 1];

fn refusal(numerator: u8, denominator: u8, body_bars: u8) -> Option<String> {
    if denominator != 4 || !(2..=7).contains(&numerator) {
        return Some(format!(
            "The guitar plays 2/4 to 7/4 only, not {numerator}/{denominator}; write 6/8 or 12/8 \
             as 2/4 or 4/4 with triplets"
        ));
    }
    if body_bars > LONGEST_BODY {
        return Some(format!(
            "The guitar repeats at most {LONGEST_BODY} bars, and this pattern needs {body_bars}"
        ));
    }
    (body_bars % 2 == 1).then(|| {
        format!("The guitar needs an even number of bars after the lead-in, not {body_bars}")
    })
}

/// The closed hat is the one sound a note-off cuts, so let it ring for a triplet
/// eighth, or until the next hit.
fn ring_closed_hat(events: &mut [(u32, TrackEventKind<'_>)], ring: u32, end: u32) {
    let hat = |kind: &TrackEventKind<'_>, on: bool| match kind {
        TrackEventKind::Midi { channel, message } if channel.as_int() + 1 == DRUM_CHANNEL => {
            match message {
                MidiMessage::NoteOn { key, .. } => on && key.as_int() == CLOSED_HAT,
                MidiMessage::NoteOff { key, .. } => !on && key.as_int() == CLOSED_HAT,
                _ => false,
            }
        },
        _ => false,
    };
    let hits: Vec<u32> = events
        .iter()
        .filter(|(_, kind)| hat(kind, true))
        .map(|(tick, _)| *tick)
        .collect();
    let offs = events.iter_mut().filter(|(_, kind)| hat(kind, false));
    for (index, (tick, _)) in offs.enumerate() {
        let next = hits.get(index + 1).copied().unwrap_or(end);
        *tick = (*tick).max(hits[index] + ring).min(next);
    }
}

fn order(kind: &TrackEventKind<'_>) -> u8 {
    match kind {
        TrackEventKind::Meta(MetaMessage::TimeSignature(..)) => 0,
        TrackEventKind::Meta(MetaMessage::EndOfTrack) => 5,
        TrackEventKind::Meta(_) => 1,
        TrackEventKind::Midi {
            message: MidiMessage::NoteOff { .. },
            ..
        } => 2,
        TrackEventKind::Midi {
            message: MidiMessage::NoteOn { .. },
            ..
        } => 3,
        _ => 4,
    }
}

pub fn build(selection: &PackSelection, export: GuitarExport) -> Result<GuitarFile, String> {
    if export.body_bars == 0 {
        return Err("Guitar export needs at least one body bar".into());
    }
    let body = selection.pattern();
    let mappings = selection
        .midi_mappings()
        .map_err(|error| error.to_string())?;
    let body_bars = export.body_for(body.bars());
    let export_bars = |pattern: &SequencerPattern| {
        audio_pattern::midi::export_midi(pattern, &mappings).map_err(|error| error.0)
    };
    let lead = export_bars(&lead_in(body, &mappings, export.intro))?;
    let whole = export_bars(body)?;
    let bar_ticks = lead.length_ticks;
    let mut events = midi_events(&lead.bytes)?;
    let body_events = midi_events(&whole.bytes)?;
    for index in 0..u32::from(body_bars) / body.bars() as u32 {
        let offset = bar_ticks + whole.length_ticks * index;
        events.extend(
            body_events
                .iter()
                .filter(|(_, kind)| !matches!(kind, TrackEventKind::Meta(_)))
                .map(|(tick, kind)| (tick + offset, *kind)),
        );
    }
    let bars = 1 + u32::from(body_bars);
    let end = bar_ticks * bars;
    ring_closed_hat(&mut events, u32::from(whole.ticks_per_quarter) / 3, end);
    // The guitar loops between the first event of bar 2 and the last event of the
    // file, so both need one. Channel 1 carries no drums.
    let marker = TrackEventKind::Midi {
        channel: 0.into(),
        message: MidiMessage::Controller {
            controller: ALL_NOTES_OFF.into(),
            value: 0.into(),
        },
    };
    if !events
        .iter()
        .any(|(tick, kind)| *tick == bar_ticks && order(kind) == 3)
    {
        events.push((bar_ticks, marker));
    }
    events.push((end, marker));
    events.push((end, TrackEventKind::Meta(MetaMessage::EndOfTrack)));
    events.sort_by_key(|(tick, kind)| (*tick, order(kind)));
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
            Timing::Metrical(whole.ticks_per_quarter.into()),
        ),
        tracks: vec![track],
    };
    let mut bytes = Vec::new();
    smf.write_std(&mut bytes)
        .map_err(|error| format!("MIDI encoding: {error}"))?;
    let meter = body.time_signature;
    let silent = body
        .tracks
        .iter()
        .zip(&mappings)
        .filter(|(track, voice)| {
            !track.muted
                && voice.is_none_or(|v| v.channel != DRUM_CHANNEL || !KIT.contains(&v.note))
        })
        .map(|(track, _)| track.name.clone())
        .collect();
    Ok(GuitarFile {
        bytes,
        bars,
        ticks_per_quarter: whole.ticks_per_quarter,
        bar_ticks,
        untested_on_guitar: (meter.numerator, meter.denominator) != (4, 4) || body_bars != 4,
        refusal: refusal(meter.numerator, meter.denominator, body_bars),
        silent,
    })
}

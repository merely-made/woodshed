//! Rhythms longer than one bar, over Cards and backing bars.
use super::*;

/// A hit on the first of two one-beat bars.
fn every_other_bar() -> SequencerPattern {
    let mut pattern =
        SequencerPattern::metronome(60.0, TimeSignature::new(1, 4), crate::Subdivision::QUARTER);
    pattern.tracks[0].sound =
        Sound::sample_with_buffer("hit", SampleBuffer::new(vec![0.125; 8], 1000));
    pattern.tracks[0].steps.push(crate::Step::Empty);
    pattern
}

/// Which of the next beats sound, at 60 BPM and 1000 frames a second.
fn sounding_beats(r: &mut OutputRuntime, beats: usize) -> Vec<bool> {
    (0..beats)
        .map(|_| render(r, 1000).iter().any(|sample| sample.abs() > 0.1))
        .collect()
}

#[test]
fn a_longer_rhythm_runs_on_across_cards_and_restarts_on_a_jump() {
    let mut r = runtime();
    r.set_pack_pattern_playing(every_other_bar(), true).unwrap();
    let mut plan = program_with_card_count(3, ProgramEnd::BeatTicks(PROGRAM_TICKS_PER_BEAT), 60.0);
    plan.cards[0].events.clear();
    plan.loop_mode = ProgramLoop::Set;
    let epoch = r.start_program(r.prepare_program(plan).unwrap()).unwrap();
    r.service().unwrap();
    assert_eq!(
        sounding_beats(&mut r, 5),
        [true, false, true, false, true],
        "three one-bar Cards, looped, under a two-bar rhythm"
    );
    r.seek_program(epoch, 1).unwrap();
    r.service().unwrap();
    assert_eq!(sounding_beats(&mut r, 2), [true, false]);
}

#[test]
fn a_longer_rhythm_runs_on_across_backing_bars_and_rewind_restarts_it() {
    let mut r = runtime();
    r.set_pack_pattern_playing(every_other_bar(), false)
        .unwrap();
    let mut backing = song(3);
    for bar in &mut backing.bars {
        bar.bpm = 60.0;
        bar.time_signature = TimeSignature::new(1, 4);
    }
    backing.click_enabled = true;
    backing.playing = true;
    r.set_song(backing).unwrap();
    r.service().unwrap();
    assert_eq!(
        sounding_beats(&mut r, 6),
        [true, true, false, true, false, true],
        "one count-in beat, then three one-bar Cards, looped"
    );
    r.rewind().unwrap();
    r.service().unwrap();
    assert_eq!(sounding_beats(&mut r, 2), [true, false]);
}

#[test]
fn repeated_bars_share_prepared_sound() {
    let mut pattern = every_other_bar();
    pattern.tracks[0].steps = [crate::Step::Active { accent: false }; 64].to_vec();
    pattern.tracks[0].sound =
        Sound::sample_with_buffer("long", SampleBuffer::new(vec![0.1; 400_000], 1000));
    PreparedClick::prepare(&pattern, 1000).expect("64 copies would exceed the limit");
}

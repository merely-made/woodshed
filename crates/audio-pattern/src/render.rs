use crate::{SequencerPattern, Sound, Step};

pub fn frames_for_bar(pattern: &SequencerPattern, rate: u32) -> Result<usize, crate::PatternError> {
    pattern.validate()?;
    let frames = audio_primitives::frames_per_bar(
        rate,
        pattern.bpm,
        pattern.time_signature.numerator,
        pattern.time_signature.denominator,
    );
    if frames > 4_194_304 || frames == 0 {
        return Err(crate::PatternError(
            "Drum bar exceeds render resource bound".into(),
        ));
    }
    Ok(frames)
}

const CHUNK_FRAMES: usize = 4096;

pub fn render_pattern(
    pattern: SequencerPattern,
    sample_rate_hz: f32,
    duration_secs: f32,
    channels: u16,
) -> Vec<f32> {
    let total_frames = (sample_rate_hz * duration_secs).round() as usize;
    render_frames(pattern, sample_rate_hz, total_frames, channels)
}

pub fn render_frames(
    pattern: SequencerPattern,
    sample_rate_hz: f32,
    total_frames: usize,
    channels: u16,
) -> Vec<f32> {
    let chs = channels.max(1) as usize;
    let mut state = PatternRenderState::new(pattern, sample_rate_hz);
    state.playing = true;

    let mut out = vec![0.0_f32; total_frames * chs];
    let mut frames_done = 0;
    while frames_done < total_frames {
        let remaining = total_frames - frames_done;
        let frames_this = remaining.min(CHUNK_FRAMES);
        let start = frames_done * chs;
        let end = start + frames_this * chs;
        process_buffer(&mut state, &mut out[start..end], channels);
        frames_done += frames_this;
    }
    out
}

#[derive(Clone, Debug)]
struct Voice {
    sound: Sound,
    accent: bool,
    start_sample: u64,
}

struct PatternRenderState {
    pub pattern: SequencerPattern,
    pub sample_rate: f32,
    pub sample_position: u64,
    pub step_position: f64,
    beat_frames: usize,
    pub last_step: i64,
    pub voices: Vec<Voice>,
    pub playing: bool,
}

impl PatternRenderState {
    pub(crate) fn new(pattern: SequencerPattern, sample_rate: f32) -> Self {
        let beat_frames = audio_primitives::frames_per_beat(
            sample_rate as u32,
            pattern.bpm,
            pattern.time_signature.denominator,
        )
        .max(1);
        Self {
            pattern,
            sample_rate,
            beat_frames,
            sample_position: 0,
            step_position: 0.0,
            last_step: -1,
            voices: Vec::new(),
            playing: false,
        }
    }
}

fn process_buffer(state: &mut PatternRenderState, output: &mut [f32], channels: u16) {
    let chs = channels as usize;
    let frames = output.len() / chs;

    if !state.playing {
        for sample in output.iter_mut() {
            *sample = 0.0;
        }
        return;
    }

    let bpm = state.pattern.bpm;
    let dpb = state.pattern.subdivision.divisions_per_beat as f32;
    let beat_frames = audio_primitives::frames_per_beat(
        state.sample_rate as u32,
        bpm,
        state.pattern.time_signature.denominator,
    )
    .max(1);
    if beat_frames != state.beat_frames {
        state.step_position = state.step_position / state.beat_frames as f64 * beat_frames as f64;
        state.beat_frames = beat_frames;
    }
    let step_count = state.pattern.step_count();
    let sample_rate = state.sample_rate;

    for frame in 0..frames {
        let global = state.sample_position + frame as u64;
        let step_pos = (state.step_position + dpb as f64 * frame as f64) / beat_frames as f64;
        let step_idx = step_pos as i64;

        if step_idx > state.last_step {
            let step = step_idx as usize % step_count;
            let triggers: Vec<(Sound, bool)> = state
                .pattern
                .tracks
                .iter()
                .filter(|t| !t.muted)
                .filter_map(|t| match t.steps.get(step)? {
                    Step::Empty => None,
                    Step::Active { accent } => Some((t.sound.clone(), *accent)),
                })
                .collect();
            for (sound, accent) in triggers {
                state.voices.push(Voice {
                    sound,
                    accent,
                    start_sample: global,
                });
            }
            state.last_step = step_idx;
        }

        let mut sample_value = 0.0_f32;
        state.voices.retain(|v| {
            let local = global.saturating_sub(v.start_sample) as u32;
            match v.sound.render_sample(local, sample_rate, v.accent) {
                Some(value) => {
                    sample_value += value;
                    true
                },
                None => false,
            }
        });

        let clamped = sample_value.clamp(-1.0, 1.0);
        for ch in 0..chs {
            output[frame * chs + ch] = clamped;
        }
    }

    state.sample_position += frames as u64;
    state.step_position += dpb as f64 * frames as f64;
}

#[cfg(test)]
mod mixer_tests {
    use super::*;
    use crate::sequencer::{Subdivision, TimeSignature};

    fn metronome_pattern(bpm: f32) -> SequencerPattern {
        SequencerPattern::metronome(bpm, TimeSignature::default(), Subdivision::QUARTER)
    }

    #[test]
    fn process_buffer_silent_when_stopped() {
        let mut state = PatternRenderState::new(metronome_pattern(120.0), 48000.0);
        let mut buf = vec![1.0_f32; 256];
        process_buffer(&mut state, &mut buf, 2);
        assert!(buf.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn process_buffer_produces_audio_when_playing() {
        let mut state = PatternRenderState::new(metronome_pattern(120.0), 48000.0);
        state.playing = true;
        let mut buf = vec![0.0_f32; 96000 * 2];
        process_buffer(&mut state, &mut buf, 2);
        let any_nonzero = buf.iter().any(|s| s.abs() > 1e-6);
        assert!(any_nonzero, "expected at least one nonzero sample");
    }

    #[test]
    fn process_buffer_advances_step_at_predicted_time() {
        let mut state = PatternRenderState::new(metronome_pattern(120.0), 48000.0);
        state.playing = true;
        let mut buf = vec![0.0_f32; 96000 * 2];
        process_buffer(&mut state, &mut buf, 2);
        assert!(
            state.last_step >= 1,
            "last_step = {} after 1s at 120 BPM",
            state.last_step
        );
    }

    #[test]
    fn process_buffer_step_count_scales_with_bpm() {
        let mut slow = PatternRenderState::new(metronome_pattern(60.0), 48000.0);
        let mut fast = PatternRenderState::new(metronome_pattern(240.0), 48000.0);
        slow.playing = true;
        fast.playing = true;

        let mut buf_slow = vec![0.0_f32; 48000 * 2];
        let mut buf_fast = vec![0.0_f32; 48000 * 2];
        process_buffer(&mut slow, &mut buf_slow, 2);
        process_buffer(&mut fast, &mut buf_fast, 2);

        assert!(
            fast.last_step > slow.last_step,
            "fast={} slow={}",
            fast.last_step,
            slow.last_step
        );
    }

    #[test]
    fn process_buffer_subdivision_scales_step_count() {
        let p_quarter =
            SequencerPattern::metronome(120.0, TimeSignature::default(), Subdivision::QUARTER);
        let p_sixteenth =
            SequencerPattern::metronome(120.0, TimeSignature::default(), Subdivision::SIXTEENTH);
        let mut quarter = PatternRenderState::new(p_quarter, 48000.0);
        let mut sixteenth = PatternRenderState::new(p_sixteenth, 48000.0);
        quarter.playing = true;
        sixteenth.playing = true;

        let mut buf_q = vec![0.0_f32; 48000 * 2];
        let mut buf_s = vec![0.0_f32; 48000 * 2];
        process_buffer(&mut quarter, &mut buf_q, 2);
        process_buffer(&mut sixteenth, &mut buf_s, 2);

        let count_q = (quarter.last_step + 1) as f64;
        let count_s = (sixteenth.last_step + 1) as f64;
        let ratio = count_s / count_q.max(1.0);
        assert!(
            (3.5..=4.5).contains(&ratio),
            "ratio {ratio}: q_count={count_q} s_count={count_s}"
        );
    }

    #[test]
    fn bpm_change_does_not_pause_playback() {
        let mut state = PatternRenderState::new(metronome_pattern(120.0), 48000.0);
        state.playing = true;

        let mut buf = vec![0.0_f32; 48000 * 2];
        process_buffer(&mut state, &mut buf, 2);
        let last_step_before = state.last_step;
        let step_pos_before = state.step_position;
        assert!(last_step_before >= 1);

        state.pattern.bpm = 60.0;

        process_buffer(&mut state, &mut buf, 2);

        assert!(
            state.last_step > last_step_before,
            "step did not advance after BPM drop: before={last_step_before} after={}",
            state.last_step
        );
        assert!(
            state.step_position > step_pos_before,
            "step_position did not advance after BPM drop"
        );
    }

    #[test]
    fn bpm_increase_speeds_up_without_glitch() {
        let mut state = PatternRenderState::new(metronome_pattern(60.0), 48000.0);
        state.playing = true;

        let mut buf = vec![0.0_f32; 48000 * 2];
        process_buffer(&mut state, &mut buf, 2);
        let last_step_before = state.last_step;

        state.pattern.bpm = 240.0;
        process_buffer(&mut state, &mut buf, 2);

        let advance = state.last_step - last_step_before;
        assert!(
            (3..=5).contains(&advance),
            "expected ~4 steps after BPM raise; got {advance}"
        );
    }

    #[test]
    fn process_buffer_voices_decay_to_silence() {
        let mut state = PatternRenderState::new(metronome_pattern(120.0), 48000.0);
        state.playing = true;
        let mut buf = vec![0.0_f32; 4800 * 2];
        process_buffer(&mut state, &mut buf, 2);
        assert!(
            state.voices.is_empty() || state.voices.len() <= 1,
            "voices = {}",
            state.voices.len()
        );
    }
}

use crate::sound::SampleBuffer;

pub(crate) fn chord_frequencies_render_finite(pitches_hz: &[f32], duration_seconds: f64) -> bool {
    let max_phase = f64::from(f32::MAX) / 2.0;
    pitches_hz.iter().all(|frequency| {
        frequency.is_finite()
            && *frequency > 0.0
            && f64::from(*frequency) * duration_seconds * 3.0 * f64::from(std::f32::consts::TAU)
                <= max_phase
    })
}

#[derive(Clone, Debug)]
pub struct ChordRender {
    pub pitches_hz: Vec<f32>,
    pub duration_seconds: f32,
    pub amplitude: f32,
    pub attack_seconds: f32,
    pub release_seconds: f32,
    pub strum_offset_ms: f32,
}

impl Default for ChordRender {
    fn default() -> Self {
        Self {
            pitches_hz: Vec::new(),
            duration_seconds: 1.0,
            amplitude: 0.45,
            attack_seconds: 0.015,
            release_seconds: 0.25,
            strum_offset_ms: 0.0,
        }
    }
}

impl ChordRender {
    pub fn strum(pitches_hz: Vec<f32>, duration_seconds: f32) -> Self {
        Self {
            pitches_hz,
            duration_seconds,
            strum_offset_ms: 18.0,
            ..Self::default()
        }
    }

    pub fn block(pitches_hz: Vec<f32>, duration_seconds: f32) -> Self {
        Self {
            pitches_hz,
            duration_seconds,
            strum_offset_ms: 0.0,
            ..Self::default()
        }
    }
}

pub fn render_chord(params: &ChordRender, sample_rate_hz: u32) -> SampleBuffer {
    render_chord_cancellable(params, sample_rate_hz, &|| false).unwrap()
}

pub(crate) fn render_chord_cancellable(
    params: &ChordRender,
    sample_rate_hz: u32,
    cancelled: &dyn Fn() -> bool,
) -> Option<SampleBuffer> {
    if cancelled() {
        return None;
    }
    let n = params.pitches_hz.len();
    if n == 0 || params.duration_seconds <= 0.0 {
        return Some(SampleBuffer::empty());
    }
    let sr = sample_rate_hz as f32;
    let total_samples = (params.duration_seconds * sr).round() as usize;
    let mut out = vec![0.0_f32; total_samples];

    let chord_scale = params.amplitude / (n as f32).sqrt().max(1.0);

    let strum_secs = params.strum_offset_ms / 1000.0;

    for (note_idx, &freq) in params.pitches_hz.iter().enumerate() {
        if freq <= 0.0 {
            continue;
        }
        let note_start_secs = note_idx as f32 * strum_secs;
        let note_start_sample = (note_start_secs * sr) as usize;
        if note_start_sample >= total_samples {
            break;
        }

        let attack = params.attack_seconds.max(0.0);
        let release = params.release_seconds.max(0.0);
        let note_secs = params.duration_seconds - note_start_secs;
        let release_start_secs = (note_secs - release).max(attack);

        for sample_offset in 0..(total_samples - note_start_sample) {
            if sample_offset % 1024 == 0 && cancelled() {
                return None;
            }
            let t = sample_offset as f32 / sr;
            let env = if t < attack {
                (t / attack).max(0.0)
            } else if t < release_start_secs {
                1.0
            } else {
                let rel_t = t - release_start_secs;
                let normalized = (rel_t / release.max(1e-4)).clamp(0.0, 1.0);
                (-3.0 * normalized).exp()
            };
            let phase_t = t;
            let fundamental = (phase_t * freq * core::f32::consts::TAU).sin();
            let p2 = (phase_t * freq * 2.0 * core::f32::consts::TAU).sin() * 0.25;
            let p3 = (phase_t * freq * 3.0 * core::f32::consts::TAU).sin() * 0.12;
            let voice = (fundamental + p2 + p3) * env;
            out[note_start_sample + sample_offset] += voice * chord_scale;
        }
    }

    for (idx, s) in out.iter_mut().enumerate() {
        if idx % 1024 == 0 && cancelled() {
            return None;
        }
        *s = s.clamp(-1.0, 1.0);
    }

    Some(SampleBuffer::new(out, sample_rate_hz))
}

pub(crate) fn render_phrase_cancellable(
    groups: &[ChordRender],
    gap_seconds: f32,
    sample_rate_hz: u32,
    cancelled: &dyn Fn() -> bool,
) -> Option<SampleBuffer> {
    if groups.is_empty() || cancelled() {
        return None;
    }
    let gap_frames = (gap_seconds * sample_rate_hz as f32).round() as usize;
    let total_frames = groups.iter().try_fold(
        gap_frames.saturating_mul(groups.len() - 1),
        |total, group| {
            let frames = (group.duration_seconds * sample_rate_hz as f32).round() as usize;
            total.checked_add(frames)
        },
    )?;
    if total_frames > crate::output_runtime::MAX_PCM_FRAMES {
        return None;
    }
    let mut output = Vec::with_capacity(total_frames);
    for (index, group) in groups.iter().enumerate() {
        if cancelled() {
            return None;
        }
        let rendered = render_chord_cancellable(group, sample_rate_hz, cancelled)?;
        output.extend_from_slice(&rendered.data);
        if index + 1 < groups.len() {
            output.resize(output.len().checked_add(gap_frames)?, 0.0);
        }
    }
    Some(SampleBuffer::new(output, sample_rate_hz))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellable_renderer_preserves_pcm_and_abandons_work_between_chunks() {
        use std::cell::Cell;
        let params = ChordRender::strum(vec![220.0, 330.0, 440.0], 0.1);
        let plain = render_chord(&params, 48_000);
        let cancellable = render_chord_cancellable(&params, 48_000, &|| false).unwrap();
        assert_eq!(plain.data, cancellable.data);
        let checks = Cell::new(0);
        assert!(
            render_chord_cancellable(&params, 48_000, &|| {
                checks.set(checks.get() + 1);
                checks.get() == 3
            })
            .is_none()
        );
        assert_eq!(checks.get(), 3);
        assert!(render_chord_cancellable(&params, 48_000, &|| true).is_none());
    }

    #[test]
    fn empty_pitches_yields_empty_buffer() {
        let params = ChordRender::block(vec![], 1.0);
        let buf = render_chord(&params, 48_000);
        assert!(buf.is_empty());
    }

    #[test]
    fn render_produces_correct_buffer_length() {
        let params = ChordRender::block(vec![440.0], 0.5);
        let buf = render_chord(&params, 48_000);
        assert_eq!(buf.len(), 24_000);
        assert_eq!(buf.sample_rate_hz, 48_000);
    }

    #[test]
    fn output_stays_within_unit_range() {
        let params = ChordRender::block(vec![261.63, 329.63, 392.00], 0.5);
        let buf = render_chord(&params, 48_000);
        for (i, &s) in buf.data.iter().enumerate() {
            assert!(s.is_finite(), "sample {i} not finite");
            assert!(s.abs() <= 1.0, "sample {i} out of range: {s}");
        }
    }

    #[test]
    fn strum_starts_first_note_at_zero() {
        let params = ChordRender::strum(vec![440.0, 554.37, 659.25], 0.5);
        let buf = render_chord(&params, 48_000);
        let early_max = buf
            .data
            .iter()
            .take(100)
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max);
        assert!(
            early_max > 0.0,
            "no signal in first 2ms of strummed chord; max = {early_max}"
        );
    }

    #[test]
    fn block_chord_has_simultaneous_onset() {
        let params = ChordRender::block(vec![261.63, 329.63, 392.00], 0.5);
        let buf = render_chord(&params, 48_000);
        let mid_value = buf.data[1000].abs();
        assert!(mid_value > 0.0, "block chord silent at 21ms: {mid_value}");
    }

    #[test]
    fn release_tail_decays_toward_zero() {
        let params = ChordRender::block(vec![440.0], 1.0);
        let buf = render_chord(&params, 48_000);
        let middle_peak = buf
            .data
            .iter()
            .skip(20_000)
            .take(2_000)
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max);
        let tail_peak = buf
            .data
            .iter()
            .rev()
            .take(100)
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max);
        assert!(
            tail_peak < middle_peak,
            "tail {tail_peak} should be quieter than middle {middle_peak}"
        );
    }

    #[test]
    fn more_pitches_does_not_clip_louder_than_one_pitch() {
        let single = render_chord(&ChordRender::block(vec![440.0], 0.5), 48_000);
        let triple = render_chord(
            &ChordRender::block(vec![261.63, 329.63, 392.00], 0.5),
            48_000,
        );
        let single_peak = single.data.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        let triple_peak = triple.data.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(
            triple_peak <= single_peak * 2.5,
            "triple peak {triple_peak} > 2.5× single peak {single_peak}"
        );
    }

    #[test]
    fn phrase_keeps_before_and_after_groups_ordered_with_a_silent_gap() {
        let before = ChordRender::block(vec![220.0], 0.1);
        let after = ChordRender::block(vec![440.0], 0.1);
        let first = render_chord(&before, 1_000);
        let second = render_chord(&after, 1_000);
        let phrase = render_phrase_cancellable(&[before, after], 0.05, 1_000, &|| false).unwrap();

        assert_eq!(phrase.len(), first.len() + 50 + second.len());
        assert_eq!(&phrase.data[..first.len()], &first.data[..]);
        assert!(
            phrase.data[first.len()..first.len() + 50]
                .iter()
                .all(|sample| *sample == 0.0)
        );
        assert_eq!(&phrase.data[first.len() + 50..], &second.data[..]);
    }
}

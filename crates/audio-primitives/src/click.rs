use core::f32::consts::TAU;

const DECAY_FACTOR: f32 = 5.0;

#[inline]
pub fn click_sample(t: f32, freq_hz: f32, duration_s: f32, amplitude: f32) -> Option<f32> {
    if t >= duration_s {
        return None;
    }
    let decay_rate = DECAY_FACTOR / duration_s;
    let envelope = (-t * decay_rate).exp();
    let phase = t * freq_hz * TAU;
    Some(phase.sin() * envelope * amplitude)
}

pub fn frames_per_beat(sample_rate: u32, bpm: f32, beat_unit: u8) -> usize {
    let bpm = if bpm.is_finite() { bpm.max(1.0) } else { 1.0 };
    let beat_unit = beat_unit.max(1);
    (sample_rate as f64 * 60.0 * 4.0 / (f64::from(bpm) * f64::from(beat_unit))).round() as usize
}

pub fn frames_per_bar(sample_rate: u32, bpm: f32, beats_per_bar: u8, beat_unit: u8) -> usize {
    frames_per_beat(sample_rate, bpm, beat_unit).saturating_mul(beats_per_bar as usize)
}

pub fn render_click_bar(
    sample_rate: u32,
    bpm: f32,
    beats_per_bar: u8,
    base_freq_hz: f32,
    accent_freq_hz: f32,
    duration_s: f32,
    amplitude: f32,
) -> Vec<f32> {
    render_click_bar_in_meter(
        sample_rate,
        bpm,
        beats_per_bar,
        4,
        base_freq_hz,
        accent_freq_hz,
        duration_s,
        amplitude,
    )
}

pub fn render_click_bar_in_meter(
    sample_rate: u32,
    bpm: f32,
    beats_per_bar: u8,
    beat_unit: u8,
    base_freq_hz: f32,
    accent_freq_hz: f32,
    duration_s: f32,
    amplitude: f32,
) -> Vec<f32> {
    let sr = sample_rate as f32;
    let samples_per_beat = frames_per_beat(sample_rate, bpm, beat_unit);
    let total_samples = frames_per_bar(sample_rate, bpm, beats_per_bar, beat_unit);
    let mut buf = vec![0.0_f32; total_samples];

    for beat in 0..beats_per_bar as usize {
        let freq = if beat == 0 {
            accent_freq_hz
        } else {
            base_freq_hz
        };
        let beat_start = beat * samples_per_beat;
        for s in 0..samples_per_beat {
            let t = s as f32 / sr;
            match click_sample(t, freq, duration_s, amplitude) {
                Some(v) => buf[beat_start + s] = v,
                None => break,
            }
        }
    }

    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_sample_starts_nonzero_and_decays() {
        let early = click_sample(0.001, 800.0, 0.05, 0.4).unwrap().abs();
        let late = click_sample(0.04, 800.0, 0.05, 0.4).unwrap().abs();
        assert!(early > 0.0);
        assert!(early > late, "envelope should decay: {early} !> {late}");
    }

    #[test]
    fn click_sample_returns_none_past_duration() {
        assert!(click_sample(0.05, 800.0, 0.05, 0.4).is_none());
        assert!(click_sample(0.10, 800.0, 0.05, 0.4).is_none());
    }

    #[test]
    fn click_sample_amplitude_bounded() {
        let mut t = 0.0;
        while let Some(v) = click_sample(t, 800.0, 0.05, 0.4) {
            assert!(v.abs() <= 0.4 + 1e-6, "sample {v} exceeds amplitude");
            t += 1.0 / 48_000.0;
        }
    }

    #[test]
    fn render_click_bar_has_expected_length() {
        let buf = render_click_bar(48_000, 120.0, 4, 800.0, 1200.0, 0.05, 0.4);
        assert_eq!(buf.len(), 96_000);
    }

    #[test]
    fn meter_aware_bar_length_honors_the_beat_unit() {
        assert_eq!(frames_per_bar(48_000, 120.0, 3, 8), 36_000);
        let buf = render_click_bar_in_meter(48_000, 120.0, 3, 8, 800.0, 1200.0, 0.05, 0.4);
        assert_eq!(buf.len(), 36_000);
    }

    #[test]
    fn render_click_bar_clicks_on_downbeat_then_silence() {
        let buf = render_click_bar(48_000, 120.0, 4, 800.0, 1200.0, 0.05, 0.4);
        let downbeat: f32 = buf[..2400].iter().map(|s| s.abs()).sum();
        assert!(downbeat > 0.0, "downbeat should have a click");
        let gap: f32 = buf[12_000..18_000].iter().map(|s| s.abs()).sum();
        assert_eq!(gap, 0.0, "gap between clicks should be silent");
    }

    #[test]
    fn render_click_bar_accents_downbeat() {
        let buf = render_click_bar(48_000, 120.0, 4, 800.0, 1200.0, 0.05, 0.4);
        let samples_per_beat = 24_000;
        let off = 50;
        assert_ne!(buf[off], buf[samples_per_beat + off]);
    }
}

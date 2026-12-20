const BASE_FREQ_HZ: f32 = 800.0;
const ACCENT_FREQ_HZ: f32 = 1200.0;
const CLICK_DURATION_S: f32 = 0.05;
const CLICK_AMPLITUDE: f32 = 0.4;

pub fn frames_per_bar(sample_rate: u32, bpm: f32, beats_per_bar: u8, beat_unit: u8) -> usize {
    audio_primitives::click::frames_per_bar(sample_rate, bpm, beats_per_bar, beat_unit)
}

pub fn render_click_loop(sample_rate: u32, bpm: f32, beats_per_bar: u8, beat_unit: u8) -> Vec<f32> {
    audio_primitives::click::render_click_bar_in_meter(
        sample_rate,
        bpm,
        beats_per_bar,
        beat_unit,
        BASE_FREQ_HZ,
        ACCENT_FREQ_HZ,
        CLICK_DURATION_S,
        CLICK_AMPLITUDE,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_click_loop_has_expected_length() {
        let buf = render_click_loop(48_000, 120.0, 4, 4);
        assert_eq!(buf.len(), 96_000);
    }

    #[test]
    fn render_click_loop_starts_with_accent() {
        let buf = render_click_loop(48_000, 120.0, 4, 4);
        let downbeat_peak = buf[0..2400].iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        let samples_per_beat = 24_000;
        let beat1_peak = buf[samples_per_beat..samples_per_beat + 2400]
            .iter()
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max);
        assert!(downbeat_peak > 0.1);
        assert!(beat1_peak > 0.1);
    }

    #[test]
    fn render_click_loop_is_silent_between_clicks() {
        let buf = render_click_loop(48_000, 120.0, 4, 4);
        let silent_offset = 48_000 / 10;
        assert!(buf[silent_offset].abs() < 1e-6);
    }

    #[test]
    fn render_click_loop_honors_the_beat_unit() {
        let buf = render_click_loop(48_000, 120.0, 3, 8);
        assert_eq!(buf.len(), 36_000);
        assert_eq!(frames_per_bar(48_000, 120.0, 3, 8), buf.len());
    }
}

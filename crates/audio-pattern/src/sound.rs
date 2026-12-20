use std::sync::Arc;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
pub struct SampleBuffer {
    pub data: Arc<Vec<f32>>,
    pub sample_rate_hz: u32,
}

impl SampleBuffer {
    pub fn new(data: Vec<f32>, sample_rate_hz: u32) -> Self {
        Self {
            data: Arc::new(data),
            sample_rate_hz,
        }
    }

    pub fn empty() -> Self {
        Self {
            data: Arc::new(Vec::new()),
            sample_rate_hz: 48_000,
        }
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn has_finite_samples(&self) -> bool {
        self.data.iter().all(|sample| sample.is_finite())
    }

    pub fn apply_gain(&mut self, gain: f32) {
        audio_primitives::buffer::apply_gain(Arc::make_mut(&mut self.data).as_mut_slice(), gain);
    }

    pub fn normalize(&mut self, peak: f32) {
        audio_primitives::buffer::normalize(Arc::make_mut(&mut self.data).as_mut_slice(), peak);
    }

    pub fn reverse(&mut self) {
        audio_primitives::buffer::reverse(Arc::make_mut(&mut self.data).as_mut_slice());
    }
}

impl Default for SampleBuffer {
    fn default() -> Self {
        Self::empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Sound {
    Click {
        frequency_hz: f32,
        accent_frequency_hz: f32,
        duration_seconds: f32,
        amplitude: f32,
    },
    Sample {
        id: String,
        gain: f32,
        accent_gain: f32,
        pitch_semitones: f32,
        #[serde(skip)]
        buffer: SampleBuffer,
    },
}

impl PartialEq for Sound {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Click {
                    frequency_hz: a1,
                    accent_frequency_hz: a2,
                    duration_seconds: a3,
                    amplitude: a4,
                },
                Self::Click {
                    frequency_hz: b1,
                    accent_frequency_hz: b2,
                    duration_seconds: b3,
                    amplitude: b4,
                },
            ) => a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4,
            (
                Self::Sample {
                    id: a1,
                    gain: a2,
                    accent_gain: a3,
                    pitch_semitones: a4,
                    ..
                },
                Self::Sample {
                    id: b1,
                    gain: b2,
                    accent_gain: b3,
                    pitch_semitones: b4,
                    ..
                },
            ) => a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4,
            _ => false,
        }
    }
}

impl Sound {
    pub const fn click() -> Self {
        Self::Click {
            frequency_hz: 800.0,
            accent_frequency_hz: 1200.0,
            duration_seconds: 0.05,
            amplitude: 0.4,
        }
    }

    pub fn sample(id: impl Into<String>) -> Self {
        Self::Sample {
            id: id.into(),
            gain: 1.0,
            accent_gain: 1.3,
            pitch_semitones: 0.0,
            buffer: SampleBuffer::empty(),
        }
    }

    pub fn sample_with_buffer(id: impl Into<String>, buffer: SampleBuffer) -> Self {
        Self::Sample {
            id: id.into(),
            gain: 1.0,
            accent_gain: 1.3,
            pitch_semitones: 0.0,
            buffer,
        }
    }

    pub fn sample_id(&self) -> Option<&str> {
        match self {
            Self::Sample { id, .. } => Some(id.as_str()),
            _ => None,
        }
    }

    pub fn attach_buffer(&mut self, new_buffer: SampleBuffer) {
        if let Self::Sample { buffer, .. } = self {
            *buffer = new_buffer;
        }
    }

    pub fn rehydrate_from<F>(&mut self, mut resolver: F) -> bool
    where
        F: FnMut(&str) -> Option<SampleBuffer>,
    {
        if let Self::Sample { id, buffer, .. } = self {
            if let Some(b) = resolver(id) {
                *buffer = b;
                return true;
            }
        }
        false
    }

    pub fn render_sample(&self, local_sample: u32, sample_rate: f32, accent: bool) -> Option<f32> {
        match self {
            Sound::Click {
                frequency_hz,
                accent_frequency_hz,
                duration_seconds,
                amplitude,
            } => {
                let t = local_sample as f32 / sample_rate;
                let freq = if accent {
                    *accent_frequency_hz
                } else {
                    *frequency_hz
                };
                audio_primitives::click::click_sample(t, freq, *duration_seconds, *amplitude)
            }
            Sound::Sample {
                gain,
                accent_gain,
                pitch_semitones,
                buffer,
                ..
            } => {
                if buffer.is_empty() {
                    return None;
                }
                let speed = 2.0_f32.powf(*pitch_semitones / 12.0);
                let source_rate = buffer.sample_rate_hz as f32;
                let step = speed * source_rate / sample_rate;
                let pos = local_sample as f32 * step;
                let idx = pos as usize;
                if idx + 1 >= buffer.len() {
                    return None;
                }
                let frac = pos - idx as f32;
                let s0 = buffer.data[idx];
                let s1 = buffer.data[idx + 1];
                let interpolated = s0 + (s1 - s0) * frac;
                let g = *gain * if accent { *accent_gain } else { 1.0 };
                Some(interpolated * g)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_scales_and_clamps() {
        let mut b = SampleBuffer::new(vec![0.25, -0.5, 0.8], 48_000);
        b.apply_gain(2.0);
        assert!((b.data[0] - 0.5).abs() < 1e-6);
        assert!((b.data[1] - -1.0).abs() < 1e-6);
        assert!((b.data[2] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn normalize_brings_peak_to_target() {
        let mut b = SampleBuffer::new(vec![0.1, -0.4, 0.2], 48_000);
        b.normalize(1.0);
        let max = b.data.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!((max - 1.0).abs() < 1e-6);
    }

    #[test]
    fn normalize_silent_is_noop() {
        let mut b = SampleBuffer::new(vec![0.0, 0.0], 48_000);
        b.normalize(1.0);
        assert!(b.data.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn reverse_flips_order() {
        let mut b = SampleBuffer::new(vec![1.0, 2.0, 3.0], 48_000);
        b.reverse();
        assert_eq!(*b.data, vec![3.0, 2.0, 1.0]);
    }

    #[test]
    fn click_render_starts_nonzero() {
        let click = Sound::click();
        let s = click.render_sample(1, 48000.0, false);
        assert!(s.is_some());
        assert!(s.unwrap().abs() > 0.0);
    }

    #[test]
    fn click_render_returns_none_past_duration() {
        let click = Sound::click();
        let s = click.render_sample(3000, 48000.0, false);
        assert!(s.is_none());
    }

    #[test]
    fn click_envelope_decays() {
        let click = Sound::click();
        let early = click.render_sample(48, 48000.0, false).unwrap().abs();
        let late = click.render_sample(2000, 48000.0, false).unwrap().abs();
        assert!(early > late, "envelope should decay over time");
    }

    #[test]
    fn click_amplitude_is_bounded() {
        let click = Sound::click();
        for sample in 0..2400 {
            if let Some(v) = click.render_sample(sample, 48000.0, false) {
                assert!(v.abs() <= 0.4 + 1e-6);
            }
        }
    }

    #[test]
    fn accent_uses_different_frequency() {
        let click = Sound::click();
        let normal = click.render_sample(50, 48000.0, false).unwrap();
        let accented = click.render_sample(50, 48000.0, true).unwrap();
        assert_ne!(normal, accented);
    }

    fn impulse_buffer() -> SampleBuffer {
        SampleBuffer::new(vec![1.0, 0.5, -0.5, -1.0], 48_000)
    }

    #[test]
    fn sample_without_buffer_renders_none() {
        let s = Sound::sample("kick");
        assert!(s.render_sample(0, 48000.0, false).is_none());
    }

    #[test]
    fn sample_with_buffer_renders_value_at_start() {
        let s = Sound::sample_with_buffer("kick", impulse_buffer());
        let v = s.render_sample(0, 48000.0, false).unwrap();
        assert!((v - 1.0).abs() < 1e-6, "expected ~1.0 at start, got {v}");
    }

    #[test]
    fn sample_returns_none_past_end() {
        let s = Sound::sample_with_buffer("kick", impulse_buffer());
        assert!(s.render_sample(10, 48000.0, false).is_none());
    }

    #[test]
    fn sample_accent_boosts_gain() {
        let s = Sound::sample_with_buffer("kick", impulse_buffer());
        let normal = s.render_sample(0, 48000.0, false).unwrap();
        let accented = s.render_sample(0, 48000.0, true).unwrap();
        assert!(
            accented.abs() > normal.abs(),
            "accent {accented} should exceed normal {normal}"
        );
    }

    #[test]
    fn sample_pitch_up_consumes_buffer_faster() {
        let mut s = Sound::sample_with_buffer("kick", impulse_buffer());
        if let Sound::Sample {
            pitch_semitones, ..
        } = &mut s
        {
            *pitch_semitones = 12.0;
        }
        assert!(s.render_sample(2, 48000.0, false).is_none());
    }

    #[test]
    fn sample_round_trip_via_serde_preserves_id_and_drops_buffer() {
        let s = Sound::sample_with_buffer("kick", impulse_buffer());
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"id\":\"kick\""));
        assert!(!json.contains("0.5"));
        let restored: Sound = serde_json::from_str(&json).unwrap();
        match restored {
            Sound::Sample { id, buffer, .. } => {
                assert_eq!(id, "kick");
                assert!(
                    buffer.is_empty(),
                    "buffer should be empty after deserialize"
                );
            }
            _ => panic!("expected Sound::Sample"),
        }
    }
}

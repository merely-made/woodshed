use std::collections::VecDeque;

pub const DEFAULT_FRAME_SIZE: usize = 256;

pub const DEFAULT_MEDIAN_WINDOW: usize = 40;

pub const DEFAULT_THRESHOLD_MULTIPLIER: f32 = 3.0;

pub const DEFAULT_MIN_SPACING_MS: f32 = 50.0;

#[derive(Clone, Debug)]
pub struct OnsetDetector {
    sample_rate_hz: f32,
    frame_size: usize,
    threshold_multiplier: f32,
    min_spacing_samples: u64,
    energy_history: VecDeque<f32>,
    median_window_frames: usize,
    pending: Vec<f32>,
    last_frame_energy: f32,
    samples_consumed: u64,
    last_onset_sample: Option<u64>,
}

impl OnsetDetector {
    pub fn new(sample_rate_hz: f32) -> Self {
        let min_spacing_samples = (sample_rate_hz * DEFAULT_MIN_SPACING_MS / 1000.0) as u64;
        Self {
            sample_rate_hz,
            frame_size: DEFAULT_FRAME_SIZE,
            threshold_multiplier: DEFAULT_THRESHOLD_MULTIPLIER,
            min_spacing_samples,
            energy_history: VecDeque::with_capacity(DEFAULT_MEDIAN_WINDOW),
            median_window_frames: DEFAULT_MEDIAN_WINDOW,
            pending: Vec::with_capacity(DEFAULT_FRAME_SIZE),
            last_frame_energy: 0.0,
            samples_consumed: 0,
            last_onset_sample: None,
        }
    }

    pub fn with_threshold(mut self, multiplier: f32) -> Self {
        self.threshold_multiplier = multiplier.max(1.0);
        self
    }

    pub fn with_min_spacing_ms(mut self, ms: f32) -> Self {
        let safe_ms = ms.max(1.0);
        self.min_spacing_samples = (self.sample_rate_hz * safe_ms / 1000.0) as u64;
        self
    }

    pub fn with_frame_size(mut self, frame_size: usize) -> Self {
        self.frame_size = frame_size.max(1);
        self.pending.reserve(self.frame_size);
        self
    }

    pub fn set_threshold_multiplier(&mut self, multiplier: f32) {
        self.threshold_multiplier = multiplier.max(1.0);
    }

    pub fn threshold_multiplier(&self) -> f32 {
        self.threshold_multiplier
    }

    pub fn reset(&mut self) {
        self.energy_history.clear();
        self.pending.clear();
        self.last_frame_energy = 0.0;
        self.samples_consumed = 0;
        self.last_onset_sample = None;
    }

    pub fn sample_rate_hz(&self) -> f32 {
        self.sample_rate_hz
    }

    pub fn samples_consumed(&self) -> u64 {
        self.samples_consumed
    }

    pub fn feed(&mut self, samples: &[f32]) -> Vec<u64> {
        let mut onsets = Vec::new();

        let mut cursor = 0;
        loop {
            let needed = self.frame_size.saturating_sub(self.pending.len());
            if cursor + needed > samples.len() {
                self.pending.extend_from_slice(&samples[cursor..]);
                self.samples_consumed += (samples.len() - cursor) as u64;
                return onsets;
            }
            let new_slice = &samples[cursor..cursor + needed];
            let energy = if self.pending.is_empty() {
                frame_energy(new_slice)
            } else {
                let combined_energy = frame_energy_two(&self.pending, new_slice);
                self.pending.clear();
                combined_energy
            };

            cursor += needed;

            self.samples_consumed += needed as u64;

            if let Some(onset_sample) = self.evaluate_frame(energy) {
                self.last_onset_sample = Some(onset_sample);
                onsets.push(onset_sample);
            }

            self.update_history(energy);
            self.last_frame_energy = energy;
        }
    }

    fn evaluate_frame(&self, energy: f32) -> Option<u64> {
        if self.energy_history.len() < self.median_window_frames / 4 {
            return None;
        }
        let noise_floor = median(&self.energy_history);
        let threshold = noise_floor * self.threshold_multiplier;
        if energy <= threshold {
            return None;
        }
        if energy <= self.last_frame_energy {
            return None;
        }
        let onset_sample = self.samples_consumed;
        if let Some(last) = self.last_onset_sample {
            if onset_sample - last < self.min_spacing_samples {
                return None;
            }
        }
        Some(onset_sample)
    }

    fn update_history(&mut self, energy: f32) {
        if self.energy_history.len() >= self.median_window_frames {
            self.energy_history.pop_front();
        }
        self.energy_history.push_back(energy);
    }

    #[doc(hidden)]
    pub fn record_onset(&mut self, sample: u64) {
        self.last_onset_sample = Some(sample);
    }
}

pub fn estimate_bpm(onsets: &[u64], sample_rate_hz: f32) -> Option<f32> {
    if onsets.len() < 2 {
        return None;
    }
    let mut intervals_secs: Vec<f32> = onsets
        .windows(2)
        .map(|w| (w[1].saturating_sub(w[0])) as f32 / sample_rate_hz)
        .collect();
    intervals_secs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median_secs = intervals_secs[intervals_secs.len() / 2];
    if median_secs < 0.001 {
        return None;
    }
    Some((60.0 / median_secs).clamp(40.0, 240.0))
}

fn frame_energy(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
    sum_sq / samples.len() as f32
}

fn frame_energy_two(a: &[f32], b: &[f32]) -> f32 {
    let total = a.len() + b.len();
    if total == 0 {
        return 0.0;
    }
    let sum_sq: f32 = a.iter().map(|&s| s * s).sum::<f32>() + b.iter().map(|&s| s * s).sum::<f32>();
    sum_sq / total as f32
}

fn median(values: &VecDeque<f32>) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted: Vec<f32> = values.iter().copied().collect();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) * 0.5
    }
}

#[cfg(test)]
mod tests;

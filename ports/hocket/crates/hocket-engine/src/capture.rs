use audio_primitives::capture::{TakeAccumulator, WriteMode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureState {
    Idle,
    Recording {
        samples_done: usize,
        samples_total: usize,
    },
    Complete,
}

#[derive(Clone, Debug)]
pub struct Capture {
    state: CaptureState,
    buffer: Vec<f32>,
    samples_per_phrase: usize,
    accumulator: TakeAccumulator,
}

impl Capture {
    pub fn new(samples_per_phrase: usize) -> Self {
        Self {
            state: CaptureState::Idle,
            buffer: vec![0.0; samples_per_phrase.max(1)],
            accumulator: TakeAccumulator::default(),
            samples_per_phrase,
        }
    }

    pub fn samples_per_phrase(&self) -> usize {
        self.samples_per_phrase
    }

    pub fn state(&self) -> &CaptureState {
        &self.state
    }

    pub fn arm(&mut self) {
        self.accumulator.reset();
        self.buffer.resize(self.samples_per_phrase.max(1), 0.0);
        self.state = CaptureState::Recording {
            samples_done: 0,
            samples_total: self.samples_per_phrase,
        };
    }

    pub fn cancel(&mut self) {
        self.accumulator.reset();
        self.state = CaptureState::Idle;
    }

    pub fn feed(&mut self, input: f32) {
        let (done, total) = match self.state {
            CaptureState::Recording {
                samples_done,
                samples_total,
            } => (samples_done, samples_total),
            _ => return,
        };
        assert!(
            self.accumulator
                .write(&mut self.buffer, WriteMode::Append, 0, input)
        );
        let new_done = done + 1;
        if new_done >= total {
            self.state = CaptureState::Complete;
        } else {
            self.state = CaptureState::Recording {
                samples_done: new_done,
                samples_total: total,
            };
        }
    }

    pub fn feed_slice(&mut self, samples: &[f32]) {
        if !matches!(self.state, CaptureState::Recording { .. }) {
            return;
        }
        self.accumulator
            .append_from(&mut self.buffer, &mut samples.iter());
        let done = self.accumulator.appended();
        self.state = if done >= self.samples_per_phrase.max(1) {
            CaptureState::Complete
        } else {
            CaptureState::Recording {
                samples_done: done,
                samples_total: self.samples_per_phrase,
            }
        };
    }

    pub fn take_completed(&mut self) -> Option<Vec<f32>> {
        if !matches!(self.state, CaptureState::Complete) {
            return None;
        }
        self.buffer.truncate(self.accumulator.appended());
        let buf = std::mem::take(&mut self.buffer);
        self.state = CaptureState::Idle;
        Some(buf)
    }

    pub fn progress(&self) -> f32 {
        match self.state {
            CaptureState::Recording {
                samples_done,
                samples_total,
            } => {
                if samples_total == 0 {
                    1.0
                } else {
                    samples_done as f32 / samples_total as f32
                }
            },
            CaptureState::Complete => 1.0,
            CaptureState::Idle => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_capture_is_idle() {
        let c = Capture::new(100);
        assert_eq!(c.state(), &CaptureState::Idle);
        assert_eq!(c.progress(), 0.0);
    }

    #[test]
    fn feed_in_idle_is_noop() {
        let mut c = Capture::new(10);
        c.feed(0.5);
        assert_eq!(c.state(), &CaptureState::Idle);
        assert!(c.take_completed().is_none());
    }

    #[test]
    fn arm_then_feed_to_completion() {
        let mut c = Capture::new(4);
        c.arm();
        assert!(matches!(
            c.state(),
            CaptureState::Recording {
                samples_done: 0,
                ..
            }
        ));
        for v in [0.1, 0.2, 0.3, 0.4] {
            c.feed(v);
        }
        assert_eq!(c.state(), &CaptureState::Complete);
        let buf = c.take_completed().unwrap();
        assert_eq!(buf, vec![0.1, 0.2, 0.3, 0.4]);
        assert_eq!(c.state(), &CaptureState::Idle);
    }

    #[test]
    fn feed_slice_batches_correctly() {
        let mut c = Capture::new(5);
        c.arm();
        c.feed_slice(&[0.1, 0.2, 0.3]);
        assert!(matches!(
            c.state(),
            CaptureState::Recording {
                samples_done: 3,
                samples_total: 5
            }
        ));
        c.feed_slice(&[0.4, 0.5, 0.6, 0.7]);
        assert_eq!(c.state(), &CaptureState::Complete);
        let buf = c.take_completed().unwrap();
        assert_eq!(buf, vec![0.1, 0.2, 0.3, 0.4, 0.5]);
    }

    #[test]
    fn cancel_returns_to_idle() {
        let mut c = Capture::new(10);
        c.arm();
        c.feed_slice(&[0.1, 0.2, 0.3]);
        c.cancel();
        assert_eq!(c.state(), &CaptureState::Idle);
        assert!(c.take_completed().is_none());
    }

    #[test]
    fn rearm_clears_previous_buffer() {
        let mut c = Capture::new(3);
        c.arm();
        c.feed_slice(&[0.1, 0.2]);
        c.arm();
        c.feed_slice(&[0.5, 0.6, 0.7]);
        assert_eq!(c.state(), &CaptureState::Complete);
        let buf = c.take_completed().unwrap();
        assert_eq!(buf, vec![0.5, 0.6, 0.7]);
    }

    #[test]
    fn rearm_after_drain_reserves_storage_before_feed() {
        let mut capture = Capture::new(2);
        for _ in 0..3 {
            capture.arm();
            let capacity = capture.buffer.capacity();
            capture.feed_slice(&[-0.0, 2.0, 9.0]);
            assert_eq!(capture.buffer.capacity(), capacity);
            let pcm = capture.take_completed().unwrap();
            assert_eq!(
                pcm.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                vec![(-0.0f32).to_bits(), 2.0f32.to_bits()]
            );
        }
    }

    #[test]
    fn zero_length_capture_keeps_first_sample_completion_behavior() {
        let mut capture = Capture::new(0);
        capture.arm();
        capture.feed_slice(&[0.25, 0.5]);
        assert_eq!(capture.take_completed().unwrap(), vec![0.25]);
    }

    #[test]
    fn progress_tracks_proportion() {
        let mut c = Capture::new(4);
        c.arm();
        assert_eq!(c.progress(), 0.0);
        c.feed(0.1);
        assert!((c.progress() - 0.25).abs() < 1e-6);
        c.feed(0.2);
        assert!((c.progress() - 0.5).abs() < 1e-6);
        c.feed_slice(&[0.3, 0.4]);
        assert_eq!(c.progress(), 1.0);
    }
}

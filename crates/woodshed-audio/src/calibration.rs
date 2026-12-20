use std::time::Duration;
use web_time::Instant;

use crate::onset::OnsetHandle;
use crate::sequencer::{SequencerPattern, Subdivision, TimeSignature};

pub use audio_primitives::calibration::{
    MATCH_WINDOW, count_matches, estimate_latency_and_count, estimate_latency_from_pairs,
};

pub const CALIBRATION_BPM: f32 = 60.0;

pub const CALIBRATION_CLICKS: usize = 6;

pub trait ClickControl {
    type Error;
    fn set_click_pattern(&mut self, pattern: SequencerPattern) -> Result<(), Self::Error>;
    fn play_click(&mut self) -> Result<(), Self::Error>;
    fn stop_click(&mut self) -> Result<(), Self::Error>;

    fn start_click_pattern(&mut self, pattern: SequencerPattern) -> Result<(), Self::Error>;
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CalibrationPhase {
    Idle,
    Running,
    Finished,
}

#[derive(Clone, Debug)]
pub enum CalibrationOutcome {
    InProgress {
        clicks_fired: usize,
        total_clicks: usize,
    },
    Success {
        latency: Duration,
        matched_pairs: usize,
        total_clicks: usize,
    },
    InsufficientPairs {
        matched_pairs: usize,
        total_clicks: usize,
    },
    EngineUnavailable,
}

pub struct CalibrationSession {
    phase: CalibrationPhase,
    start_at: Option<Instant>,
    expected_clicks: Vec<Instant>,
    total_clicks: usize,
    bpm: f32,
}

impl Default for CalibrationSession {
    fn default() -> Self {
        Self::new()
    }
}

impl CalibrationSession {
    pub fn new() -> Self {
        Self {
            phase: CalibrationPhase::Idle,
            start_at: None,
            expected_clicks: Vec::new(),
            total_clicks: CALIBRATION_CLICKS,
            bpm: CALIBRATION_BPM,
        }
    }

    pub fn with_total_clicks(mut self, n: usize) -> Self {
        self.total_clicks = n.max(2);
        self
    }

    pub fn with_bpm(mut self, bpm: f32) -> Self {
        self.bpm = bpm.clamp(40.0, 240.0);
        self
    }

    pub fn phase(&self) -> CalibrationPhase {
        self.phase
    }

    pub fn start<C: ClickControl>(
        &mut self,
        engine: &mut C,
        onset: &OnsetHandle,
    ) -> Result<(), C::Error> {
        self.phase = CalibrationPhase::Idle;
        self.start_at = None;
        self.expected_clicks.clear();

        let pattern =
            SequencerPattern::metronome(self.bpm, TimeSignature::new(4, 4), Subdivision::QUARTER);
        engine.start_click_pattern(pattern)?;
        onset.reset();
        onset.set_enabled(true);

        let now = Instant::now();
        let secs_per_click = 60.0 / self.bpm;
        self.expected_clicks = (0..self.total_clicks)
            .map(|i| now + Duration::from_secs_f32(secs_per_click * i as f32))
            .collect();
        self.start_at = Some(now);
        self.phase = CalibrationPhase::Running;
        Ok(())
    }

    pub fn cancel<C: ClickControl>(&mut self, engine: &mut C) -> Result<(), C::Error> {
        let stopped = engine.stop_click();
        self.phase = CalibrationPhase::Idle;
        self.start_at = None;
        self.expected_clicks.clear();
        stopped
    }

    pub fn poll<C: ClickControl>(
        &mut self,
        engine: &mut C,
        onset: &OnsetHandle,
    ) -> Result<CalibrationOutcome, C::Error> {
        self.poll_at(engine, onset, Instant::now())
    }

    fn poll_at<C: ClickControl>(
        &mut self,
        engine: &mut C,
        onset: &OnsetHandle,
        now: Instant,
    ) -> Result<CalibrationOutcome, C::Error> {
        if self.start_at.is_none() {
            return Ok(CalibrationOutcome::EngineUnavailable);
        }

        let clicks_fired = self.expected_clicks.iter().filter(|&&t| t <= now).count();

        let final_click = *self
            .expected_clicks
            .last()
            .expect("non-empty after start()");
        let done = now >= final_click + MATCH_WINDOW;

        if !done {
            return Ok(CalibrationOutcome::InProgress {
                clicks_fired,
                total_clicks: self.total_clicks,
            });
        }

        self.phase = CalibrationPhase::Finished;
        if let Err(error) = engine.stop_click() {
            self.start_at = None;
            return Err(error);
        }

        let snapshot = onset.snapshot();
        let onset_instants: Vec<Instant> = snapshot.recent.iter().map(|o| o.at).collect();
        let minimum = self.total_clicks / 2;
        let estimate = estimate_latency_and_count(&self.expected_clicks, &onset_instants, minimum);
        Ok(match estimate.latency {
            Some(latency) => CalibrationOutcome::Success {
                latency,
                matched_pairs: estimate.matched_pairs,
                total_clicks: self.total_clicks,
            },
            None => CalibrationOutcome::InsufficientPairs {
                matched_pairs: estimate.matched_pairs,
                total_clicks: self.total_clicks,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Analyzer;

    #[derive(Default)]
    struct FakeClick {
        pattern: Option<SequencerPattern>,
        plays: usize,
        stops: usize,
        fail_pattern: bool,
        fail_play: bool,
        fail_stop: bool,
    }

    impl ClickControl for FakeClick {
        type Error = &'static str;
        fn set_click_pattern(&mut self, pattern: SequencerPattern) -> Result<(), Self::Error> {
            if self.fail_pattern {
                return Err("pattern rejected");
            }
            self.pattern = Some(pattern);
            Ok(())
        }
        fn play_click(&mut self) -> Result<(), Self::Error> {
            if self.fail_play {
                return Err("play rejected");
            }
            self.plays += 1;
            Ok(())
        }
        fn stop_click(&mut self) -> Result<(), Self::Error> {
            if self.fail_stop {
                return Err("stop rejected");
            }
            self.stops += 1;
            Ok(())
        }
        fn start_click_pattern(&mut self, pattern: SequencerPattern) -> Result<(), Self::Error> {
            if self.fail_pattern {
                return Err("pattern rejected");
            }
            if self.fail_play {
                return Err("play rejected");
            }
            self.set_click_pattern(pattern)?;
            self.play_click()
        }
    }

    fn noise(sample: usize) -> f32 {
        ((sample as f32 * 12.9898).sin() * 43_758.547).fract() * 0.01
    }

    fn feed_warmup(analyzer: &mut crate::onset::OnsetAnalyzer, at: Instant) {
        let quiet: Vec<f32> = (0..14_400).map(noise).collect();
        analyzer.process(&quiet, 48_000.0, at);
    }

    fn feed_transient(
        analyzer: &mut crate::onset::OnsetAnalyzer,
        at: Instant,
        sample_offset: usize,
    ) {
        let mut samples: Vec<f32> = (sample_offset..sample_offset + 12_000).map(noise).collect();
        let hit = 2_048;
        for (index, sample) in samples.iter_mut().enumerate().skip(hit) {
            let decay_sample = index - hit;
            if decay_sample < 256 {
                *sample += 0.8 * (-0.02 * decay_sample as f32).exp();
            }
        }
        analyzer.process(&samples, 48_000.0, at);
    }

    #[test]
    fn fake_click_drives_start_completion_and_retry_without_engine() {
        let mut click = FakeClick::default();
        let onset = crate::onset::OnsetAnalyzer::new().handle();
        let mut session = CalibrationSession::new()
            .with_total_clicks(2)
            .with_bpm(120.0);
        assert!(matches!(
            session.poll(&mut click, &onset).unwrap(),
            CalibrationOutcome::EngineUnavailable
        ));
        session.start(&mut click, &onset).unwrap();
        assert_eq!(session.phase(), CalibrationPhase::Running);
        assert!(onset.is_enabled());
        assert_eq!(click.plays, 1);
        let pattern = click.pattern.as_ref().unwrap();
        assert_eq!(pattern.bpm, 120.0);
        assert_eq!(pattern.time_signature, TimeSignature::new(4, 4));
        assert_eq!(pattern.subdivision, Subdivision::QUARTER);
        let start = session.start_at.unwrap();
        assert_eq!(
            session.expected_clicks,
            [start, start + Duration::from_millis(500)]
        );
        assert!(matches!(
            session.poll_at(&mut click, &onset, start).unwrap(),
            CalibrationOutcome::InProgress {
                clicks_fired: 1,
                total_clicks: 2
            }
        ));
        let finish = *session.expected_clicks.last().unwrap() + MATCH_WINDOW;
        assert!(matches!(
            session.poll_at(&mut click, &onset, finish).unwrap(),
            CalibrationOutcome::InsufficientPairs {
                matched_pairs: 0,
                total_clicks: 2
            }
        ));
        assert_eq!(click.stops, 1);
        assert_eq!(session.phase(), CalibrationPhase::Finished);
        session.start(&mut click, &onset).unwrap();
        assert_eq!(click.plays, 2);
        assert_eq!(session.phase(), CalibrationPhase::Running);
        session.cancel(&mut click).unwrap();
        assert_eq!(click.stops, 2);
        assert_eq!(session.phase(), CalibrationPhase::Idle);
        assert!(session.expected_clicks.is_empty());
        assert!(session.start_at.is_none());
    }

    #[test]
    fn rejected_click_commands_cannot_start_or_complete_calibration() {
        let onset = crate::onset::OnsetAnalyzer::new().handle();
        let mut session = CalibrationSession::new().with_total_clicks(2);
        let mut click = FakeClick {
            fail_pattern: true,
            ..FakeClick::default()
        };
        assert_eq!(session.start(&mut click, &onset), Err("pattern rejected"));
        assert_eq!(session.phase(), CalibrationPhase::Idle);
        assert!(!onset.is_enabled());
        assert!(session.start_at.is_none());
        click.fail_pattern = false;
        click.fail_play = true;
        assert_eq!(session.start(&mut click, &onset), Err("play rejected"));
        assert_eq!(session.phase(), CalibrationPhase::Idle);
        assert!(!onset.is_enabled());
        assert!(session.expected_clicks.is_empty());
        assert!(click.pattern.is_none());
        assert_eq!(click.plays, 0);
        click.fail_play = false;
        session.start(&mut click, &onset).unwrap();
        click.fail_stop = true;
        let finish = *session.expected_clicks.last().unwrap() + MATCH_WINDOW;
        assert!(matches!(
            session.poll_at(&mut click, &onset, finish),
            Err("stop rejected")
        ));
        assert_eq!(session.phase(), CalibrationPhase::Finished);
        assert!(session.start_at.is_none());
        assert_eq!(session.cancel(&mut click), Err("stop rejected"));
        assert_eq!(session.phase(), CalibrationPhase::Idle);
    }

    #[test]
    fn session_starts_idle() {
        let s = CalibrationSession::new();
        assert_eq!(s.phase(), CalibrationPhase::Idle);
    }

    #[test]
    fn session_with_total_clicks_clamps_minimum() {
        let s = CalibrationSession::new().with_total_clicks(0);
        assert!(s.total_clicks >= 2);
    }

    #[test]
    fn session_poll_reports_success_with_estimator_support() {
        let mut click = FakeClick::default();
        let mut analyzer = crate::onset::OnsetAnalyzer::new();
        let onset = analyzer.handle();
        let mut session = CalibrationSession::new().with_total_clicks(2);
        session.start(&mut click, &onset).unwrap();
        let start = session.start_at.unwrap();

        feed_warmup(&mut analyzer, start);
        feed_transient(&mut analyzer, start + Duration::from_millis(30), 0);
        feed_transient(&mut analyzer, start + Duration::from_millis(1_030), 12_000);

        assert!(matches!(
            session
                .poll_at(&mut click, &onset, start + Duration::from_millis(1_300))
                .unwrap(),
            CalibrationOutcome::Success {
                matched_pairs: 2,
                total_clicks: 2,
                ..
            }
        ));
    }

    #[test]
    fn session_poll_excludes_nearest_negative_onset_from_displayed_support() {
        let mut click = FakeClick::default();
        let mut analyzer = crate::onset::OnsetAnalyzer::new();
        let onset = analyzer.handle();
        let mut session = CalibrationSession::new().with_total_clicks(2);
        session.start(&mut click, &onset).unwrap();
        let start = session.start_at.unwrap();

        feed_warmup(&mut analyzer, start);
        feed_transient(&mut analyzer, start - Duration::from_millis(20), 0);
        feed_transient(&mut analyzer, start + Duration::from_millis(30), 12_000);

        assert!(matches!(
            session
                .poll_at(&mut click, &onset, start + Duration::from_millis(1_300))
                .unwrap(),
            CalibrationOutcome::InsufficientPairs {
                matched_pairs: 0,
                total_clicks: 2
            }
        ));
    }
}

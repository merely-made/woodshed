use super::*;

/// A host's bounded mono queue. All reads run on the control thread.
/// Drain at most the frames queued on entry, without waiting for the producer.
pub trait InputFeed {
    fn sample_rate(&self) -> u32;
    fn failure(&self) -> Option<String>;
    fn overflow_count(&self) -> u64;
    fn drain_into(&mut self, samples: &mut Vec<f32>);
}

#[derive(Default)]
pub enum EngineInput {
    #[default]
    Graph,
    Feed(Box<dyn InputFeed>),
}

impl Engine {
    /// Change input without reopening the output or disturbing playback.
    pub fn set_input(&mut self, input: EngineInput) -> Result<(), EngineError> {
        self.mount.with(|_| ())?;
        if !matches!(self.pending_capture, PendingCapture::Idle) {
            return Err(EngineError::Graph(
                "finish capture before changing input".into(),
            ));
        }
        if let EngineInput::Feed(feed) = &input {
            let rate = feed.sample_rate();
            if rate == 0 || rate != self.sample_rate {
                return Err(EngineError::Input(format!(
                    "recording input rate {rate} Hz does not match output rate {} Hz",
                    self.sample_rate
                )));
            }
            if let Some(reason) = feed.failure() {
                return Err(EngineError::Input(reason));
            }
            self.feed_overflow = feed.overflow_count();
        }
        self.reader_state.discard_frames();
        self.input_scratch.clear();
        self.input = input;
        Ok(())
    }

    pub fn input_available(&self) -> bool {
        match &self.input {
            EngineInput::Graph => {
                self.reader_state.is_active() && self.mount.with(|m| m.input_ok()).unwrap_or(false)
            },
            EngineInput::Feed(feed) => self.mount.is_current() && feed.failure().is_none(),
        }
    }

    pub(super) fn read_input(&mut self) -> Result<(), EngineError> {
        let error = match &mut self.input {
            EngineInput::Graph if self.reader_state.overflow_occurred() => {
                let rejected = self
                    .reader_state
                    .stats()
                    .map_or(0, |stats| stats.rejected_source_frames);
                self.reader_state.discard_frames();
                Some(EngineError::InputOverflow(rejected))
            },
            EngineInput::Graph => {
                self.drain_and_advance_capture();
                return Ok(());
            },
            EngineInput::Feed(feed) => {
                self.input_scratch.clear();
                feed.drain_into(&mut self.input_scratch);
                // Check after draining, before promoting any samples from this batch.
                let total = feed.overflow_count();
                let rejected = total.wrapping_sub(self.feed_overflow);
                self.feed_overflow = total;
                if let Some(reason) = feed.failure() {
                    self.input = EngineInput::Graph;
                    Some(EngineError::Input(reason))
                } else if rejected > 0 {
                    Some(EngineError::InputOverflow(rejected))
                } else {
                    None
                }
            },
        };
        if let Some(error) = error {
            self.abort_incomplete_capture();
            self.input_scratch.clear();
            return Err(error);
        }
        self.consume_input();
        Ok(())
    }

    pub(super) fn drain_and_advance_capture(&mut self) {
        self.input_scratch.clear();
        let available = self.reader_state.available_frames();
        if available != 0 {
            self.input_scratch.resize(available, 0.0);
            let _ = self.reader_state.read_interleaved(&mut self.input_scratch);
        }
        self.consume_input();
    }

    fn consume_input(&mut self) {
        if self.input_scratch.is_empty() {
            self.advance_pending_capture_wait_only();
            return;
        }
        let scratch = std::mem::take(&mut self.input_scratch);
        self.advance_pending_capture(&scratch);
        if self.onset_enabled {
            for ts in self.onset_detector.feed(&scratch) {
                if self.recent_onsets.len() >= ONSET_HISTORY {
                    self.recent_onsets.pop_front();
                }
                self.recent_onsets.push_back(ts);
            }
        }
        self.input_scratch = scratch;
    }
}

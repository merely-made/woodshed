use super::*;

impl CpalBackend {
    pub(super) fn retire_output_capture(&mut self) {
        self.pending_capture = None;
        self.recorder_capture_target = None;
        self.pending_calibration = false;
        self.capture_attached = false;
        if let Some(input) = &self.input {
            input.capture.set_enabled(false);
            input.onset.set_enabled(false);
        }
        if self.calib.phase() == woodshed_audio::calibration::CalibrationPhase::Running {
            self.calib = CalibrationSession::new();
        }
    }

    pub(crate) fn request_native_output(&mut self) -> Result<(), String> {
        self.retry_output()?;
        if self.output_stream_count() != 1 {
            return Err("Woodshed has no native audio output stream.".into());
        }
        Ok(())
    }

    /// Only an output request opens a replacement stream. Prepare the new
    /// graph before publishing it so a refused backing or kit remains retryable.
    pub(crate) fn retry_output(&mut self) -> Result<(), String> {
        let replacement = if let Some(output) = self.output.as_mut() {
            output.replacement_after_loss(
                self.gain,
                self.pack_pattern.as_ref().map(|(_, pattern)| pattern),
            )
        } else if self.retry_native_open {
            OutputRuntime::new().map(Some)
        } else {
            return Err(self
                .initial_error
                .clone()
                .unwrap_or_else(|| "Audio output is unavailable.".into()));
        };
        let Some(mut next) = replacement.map_err(|e| self.output_failure(e))? else {
            return Ok(());
        };
        if let Some(wake) = self.input_wake.clone() {
            next.set_wake(wake.clone());
            if self.heartbeat.is_none() {
                self.heartbeat = Some(OutputHeartbeat::start(wake));
            }
        }
        self.retire_output_capture();
        self.native_output = next.native_stream_count() != 0;
        self.output = Some(next);
        self.retry_native_open = false;
        self.last_metronome = None;
        self.song_transport_requested = false;
        self.initial_error = None;
        self.error = self.input_problem.clone();
        Ok(())
    }
}

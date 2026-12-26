use super::*;
use hocket_engine::{EngineAudio, InputFeed};
use hocket_recorder::{CaptureToken, Recorder};
use woodshed_audio::input::CaptureLease;

pub(super) struct PendingInput {
    token: CaptureToken,
    // Keep this request's answer even if another consumer retries before
    // Hocket polls. A later permission grant cannot reverse a denial.
    pub(super) reply: Option<Result<(LooperCaptureHandle, InputHealth), String>>,
}

struct MicrophoneFeed {
    handle: LooperCaptureHandle,
    lease: CaptureLease,
    health: InputHealth,
}

impl InputFeed for MicrophoneFeed {
    fn sample_rate(&self) -> u32 {
        self.lease.source_rate()
    }
    fn failure(&self) -> Option<String> {
        self.health.failure()
    }
    fn overflow_count(&self) -> u64 {
        self.lease.overflow_count()
    }
    fn drain_into(&mut self, samples: &mut Vec<f32>) {
        self.lease.drain_into(samples);
    }
}

impl Drop for MicrophoneFeed {
    fn drop(&mut self) {
        self.handle.set_enabled(false);
        self.lease.discard_pending();
    }
}

impl MicrophoneFeed {
    fn acquire(
        handle: &LooperCaptureHandle,
        health: InputHealth,
    ) -> Result<Box<dyn InputFeed>, String> {
        if let Some(reason) = health.failure() {
            return Err(reason);
        }
        let mut lease = handle
            .lend_consumer()
            .ok_or("Hocket microphone is in use")?;
        lease.discard_pending();
        Ok(Box::new(Self {
            handle: handle.clone(),
            lease,
            health,
        }))
    }
}

impl CpalBackend {
    /// Mount playback only. Record is the first action that can request permission.
    pub fn mount_hocket(&self, recorder: &mut Recorder) -> Result<EngineAudio, String> {
        let host = self.audio_host().ok_or("Audio output is unavailable.")?;
        let audio = EngineAudio::borrowed(host);
        audio.engine()?;
        // This may be the same project returning after its previous mount closed.
        recorder.audio_restarted();
        recorder.set_input_on_demand(true);
        Ok(audio)
    }

    /// Run after the recorder consumes this frame's actions. The normal backend
    /// service polls the same permission worker used by tuner and Looper.
    pub fn service_hocket_input(&mut self, recorder: &mut Recorder, audio: &mut EngineAudio) {
        let Some(token) = recorder.input_request() else {
            self.pending_hocket = None;
            return;
        };
        let result = match self.pending_hocket.take() {
            Some(pending) if pending.token == token => match pending.reply {
                Some(reply) => reply,
                None => {
                    self.pending_hocket = Some(pending);
                    return;
                },
            },
            _ if self.ensure_input() => {
                let input = self.input.as_ref().expect("admitted input");
                Ok((input.hocket.clone(), input.health.clone()))
            },
            _ if self.input_admission_pending() => {
                self.pending_hocket = Some(PendingInput { token, reply: None });
                return;
            },
            _ => Err(self
                .input_problem
                .clone()
                .unwrap_or_else(|| "Audio input is unavailable.".into())),
        };
        match result {
            Err(reason) => audio.resolve_input(recorder, token, Err(reason)),
            Ok((handle, health)) => {
                audio.resolve_input(recorder, token, MicrophoneFeed::acquire(&handle, health));
                if recorder.active_capture_token() == Some(token) {
                    handle.set_enabled(true);
                }
            },
        }
    }
}

use crate::{AudioDeviceSelection, AudioHost, Engine, EngineInput, InputFeed};
use audio_runtime::Health;
use hocket_recorder::{
    AudioAvailability, AudioObservation, CaptureCompletion, CaptureMode, CapturePhase,
    CaptureToken, LayerKey, Recorder, RecorderAudio, StemPlayback, StemVoice,
};

enum HostAccess {
    Owned(Option<AudioHost>),
    Borrowed(AudioHost),
}

/// Recorder audio on a standalone device or a mount serviced by its host.
pub struct EngineAudio {
    host: HostAccess,
    pending: AudioObservation,
    engine: Result<Engine, String>,
    accepted: Option<(CaptureToken, u32, CaptureMode)>,
    device_failure: Option<String>,
    stem_handoffs: Vec<StemHandoff>,
}

struct StemHandoff {
    source: Option<LayerKey>,
    voices: Vec<StemVoice>,
}

impl StemHandoff {
    fn start(self, engine: &mut Engine) -> Result<(), crate::EngineError> {
        let keys: Vec<_> = self.voices.iter().map(|v| key(v.key)).collect();
        let started = self
            .voices
            .into_iter()
            .try_for_each(|v| {
                engine.play_stem_following(
                    key(v.key),
                    v.samples,
                    v.sample_rate,
                    v.gain,
                    self.source.map(key),
                )
            })
            .and_then(|()| {
                if let Some(source) = self.source {
                    engine.stop_layer(key(source))?;
                }
                Ok(())
            });
        if started.is_err() {
            for key in keys {
                engine.stop_layer(key)?;
            }
        }
        started
    }
}

impl EngineAudio {
    pub fn owned(selection: &AudioDeviceSelection) -> Self {
        Self::from_owned(Engine::new_with_audio_devices(selection).map_err(|e| e.to_string()))
    }

    /// Take responsibility for servicing a pre-opened engine, or start inactive.
    pub fn from_owned(engine: Result<Engine, String>) -> Self {
        let host = engine.as_ref().ok().map(|engine| engine.host().clone());
        Self::new(HostAccess::Owned(host), engine)
    }

    /// The owner drives `tick` inside its `AudioHost::service_with` callback.
    pub fn borrowed(host: &AudioHost) -> Self {
        Self::new(HostAccess::Borrowed(host.clone()), Self::mount_guest(host))
    }

    /// Lend a feed for one capture. A stale reply never takes over a newer ticket.
    pub fn resolve_input(
        &mut self,
        recorder: &mut Recorder,
        token: CaptureToken,
        feed: Result<Box<dyn InputFeed>, String>,
    ) {
        if recorder.input_request() != Some(token) {
            return;
        }
        let result = feed.and_then(|feed| {
            self.engine_mut()?
                .set_input(EngineInput::Feed(feed))
                .map_err(|e| e.to_string())
        });
        recorder.resolve_input(token, self, result);
        self.release_idle_feed();
    }

    fn release_idle_feed(&mut self) {
        if self.accepted.is_none()
            && let Ok(engine) = &mut self.engine
            && matches!(engine.input, EngineInput::Feed(_))
        {
            engine.input = EngineInput::Graph;
            engine.input_scratch.clear();
        }
    }

    fn mount_guest(host: &AudioHost) -> Result<Engine, String> {
        let mut engine = Engine::mount(host).map_err(|e| e.to_string())?;
        // Wait for the recorder to supply the project's clock and click choice.
        engine.set_click_enabled(false).map_err(|e| e.to_string())?;
        Ok(engine)
    }

    fn new(host: HostAccess, engine: Result<Engine, String>) -> Self {
        Self {
            host,
            engine,
            accepted: None,
            device_failure: None,
            stem_handoffs: Vec::new(),
            pending: AudioObservation::default(),
        }
    }

    pub fn restart(&mut self, selection: &AudioDeviceSelection) -> Result<(), String> {
        let HostAccess::Owned(host) = &mut self.host else {
            return Err("the host controls the audio device".into());
        };
        if self.accepted.is_some() {
            return Err("stop capture before changing audio".into());
        }
        self.engine = if let Some(host) = host {
            match host.reopen(Engine::runtime_config(selection)) {
                Ok(()) => Engine::mount(host).map_err(|e| e.to_string()),
                Err(e) if host.sample_rate().is_some() => return Err(e.to_string()),
                Err(e) => Err(e.to_string()),
            }
        } else {
            Engine::new_with_audio_devices(selection)
                .inspect(|engine| *host = Some(engine.host().clone()))
                .map_err(|e| e.to_string())
        };
        self.stem_handoffs.clear();
        self.engine.as_ref().map(|_| ()).map_err(Clone::clone)
    }

    /// Advance Hocket between the host's health poll and graph update.
    /// The next recorder poll consumes any error, even if more ticks intervene.
    pub fn tick(&mut self, health: &Health) {
        self.refresh_mount();
        let Ok(engine) = &mut self.engine else { return };
        let issue = match health.messages.last() {
            Some(message) => Some(message.clone()),
            None => engine
                .tick()
                .and_then(|()| Self::advance_stems(engine, &mut self.stem_handoffs))
                .err()
                .map(|e| e.to_string()),
        };
        if self.pending.error.is_none() {
            self.pending.error = issue;
        }
    }

    fn advance_stems(
        engine: &mut Engine,
        handoffs: &mut Vec<StemHandoff>,
    ) -> Result<(), crate::EngineError> {
        let mut i = 0;
        while i < handoffs.len() {
            if handoffs[i]
                .voices
                .iter()
                .any(|v| engine.is_layer_assigned(key(v.key)))
            {
                handoffs.swap_remove(i).start(engine)?;
            } else {
                i += 1;
            }
        }
        Ok(())
    }

    // A stopped host skips the before-update callback. Check on poll as well
    // as on tick so a dead stream can never strand a capture ticket.
    fn refresh_mount(&mut self) {
        let HostAccess::Borrowed(host) = &self.host else {
            return;
        };
        if self
            .engine
            .as_ref()
            .is_ok_and(|engine| engine.mount.is_current())
        {
            return;
        }
        let host = host.clone();
        if self.engine.is_ok() {
            self.retire("audio host stopped".into());
        }
        if host.sample_rate().is_some() {
            self.engine = Self::mount_guest(&host);
            self.pending.restarted = self.engine.is_ok();
        }
    }

    fn retire(&mut self, error: String) {
        self.pending.restarted = false;
        self.pending.error = None;
        if let Ok(engine) = &mut self.engine
            && self.accepted.is_some()
        {
            self.pending.completed = take_completed(engine, &mut self.accepted);
            self.pending.retired_capture = self.accepted.take().map(|(token, _, _)| token);
        }
        self.stem_handoffs.clear();
        self.engine = Err(error);
    }

    fn service_owned(&mut self, host: AudioHost) {
        let error = match host.service_with(|health| self.tick(health)) {
            Ok(health) if health.all_ok() => return,
            Ok(mut health) => health
                .messages
                .pop()
                .unwrap_or_else(|| "audio device stream stopped".into()),
            Err(error) if host.sample_rate().is_some() => {
                self.pending.error = Some(error.to_string());
                return;
            },
            Err(error) => error.to_string(),
        };
        self.device_failure = Some(error.clone());
        self.retire(error);
    }

    pub fn take_device_failure(&mut self) -> Option<String> {
        self.device_failure.take()
    }

    pub fn engine(&self) -> Result<&Engine, &str> {
        self.engine.as_ref().map_err(String::as_str)
    }

    fn engine_mut(&mut self) -> Result<&mut Engine, String> {
        self.engine.as_mut().map_err(|error| error.clone())
    }

    // A borrowed poll doesn't tick. Drain frames under the *previous* capture
    // state so pre-arm audio stays out and the last frames before Stop stay in.
    fn at_capture_boundary(&mut self) -> Result<&mut Engine, String> {
        let borrowed = matches!(self.host, HostAccess::Borrowed(_));
        let engine = self.engine_mut()?;
        if borrowed {
            engine.read_input().map_err(|error| error.to_string())?;
        }
        Ok(engine)
    }
}

fn key(value: LayerKey) -> crate::LayerKey {
    crate::LayerKey::new(value.track_id, value.layer_index)
}

fn take_completed(
    engine: &mut Engine,
    accepted: &mut Option<(CaptureToken, u32, CaptureMode)>,
) -> Option<CaptureCompletion> {
    let samples = engine.take_bar_aligned_capture()?;
    let (token, sample_rate, _) = accepted.take()?;
    Some(CaptureCompletion {
        token,
        sample_rate,
        samples,
    })
}

impl RecorderAudio for EngineAudio {
    fn stem_playback(&mut self) -> Option<&mut dyn StemPlayback> {
        Some(self)
    }
    fn availability(&self) -> AudioAvailability {
        match &self.engine {
            Ok(engine) => AudioAvailability {
                sample_rate: engine.sample_rate(),
                input: engine.input_available(),
                error: None,
            },
            Err(error) => AudioAvailability {
                error: Some(error.clone()),
                ..Default::default()
            },
        }
    }
    fn poll(&mut self) -> AudioObservation {
        match &self.host {
            HostAccess::Borrowed(_) => self.refresh_mount(),
            HostAccess::Owned(Some(host)) if self.engine.is_ok() => {
                self.service_owned(host.clone())
            },
            HostAccess::Owned(_) => {},
        }
        let mut observation = std::mem::take(&mut self.pending);
        let engine = match &mut self.engine {
            Ok(engine) => engine,
            Err(error) => {
                observation.error = Some(error.clone());
                return observation;
            },
        };
        let phase = match engine.pending_capture_progress() {
            crate::CapturePhase::Idle => CapturePhase::Idle,
            crate::CapturePhase::Waiting {
                bars_remaining,
                samples_until_next_bar,
            } => CapturePhase::Waiting {
                bars_remaining,
                samples_until_next_bar,
            },
            crate::CapturePhase::Recording { progress } => CapturePhase::Recording { progress },
            crate::CapturePhase::FreeRecording { samples_done } => {
                CapturePhase::FreeRecording { samples_done }
            },
            crate::CapturePhase::Complete => CapturePhase::Complete,
        };
        observation.phase = phase;
        observation.meter_db = engine.peak_db();
        if observation.completed.is_none() {
            observation.completed = take_completed(engine, &mut self.accepted);
        }
        if matches!(observation.phase, CapturePhase::Idle)
            && observation.completed.is_none()
            && observation.retired_capture.is_none()
        {
            observation.retired_capture = self.accepted.take().map(|(token, _, _)| token);
        }
        self.release_idle_feed();
        observation
    }
    fn set_clock(
        &mut self,
        bpm: f32,
        numerator: u8,
        denominator: u8,
        click: bool,
    ) -> Result<(), String> {
        let engine = self.engine_mut()?;
        engine
            .set_tempo(bpm, numerator, denominator)
            .map_err(|error| error.to_string())?;
        engine.set_click_enabled(click).map_err(|e| e.to_string())
    }
    fn set_click(&mut self, enabled: bool) -> Result<(), String> {
        self.engine_mut()?
            .set_click_enabled(enabled)
            .map_err(|e| e.to_string())
    }
    fn begin_capture(&mut self, token: CaptureToken, mode: CaptureMode) -> Result<(), String> {
        if self.accepted.is_some()
            || self.pending.completed.is_some()
            || self.pending.retired_capture.is_some()
        {
            return Err("capture is still owned by the audio adapter".into());
        }
        let engine = self.at_capture_boundary()?;
        let rate = engine.sample_rate();
        match mode {
            CaptureMode::Clocked { bars, count_in } => {
                engine.arm_bar_aligned_capture(bars, count_in)
            },
            CaptureMode::Free => engine.start_free_capture(),
        }
        .map_err(|error| error.to_string())?;
        self.accepted = Some((token, rate, mode));
        Ok(())
    }
    fn stop_free_capture(&mut self, token: CaptureToken) -> Result<(), String> {
        if self
            .accepted
            .as_ref()
            .is_none_or(|(owned, _, mode)| *owned != token || *mode != CaptureMode::Free)
        {
            return Err("free capture ticket is not current".into());
        }
        self.at_capture_boundary()?.stop_free_capture();
        Ok(())
    }
    fn play_layer(
        &mut self,
        layer: LayerKey,
        samples: Vec<f32>,
        sample_rate: u32,
        gain: f32,
        aligned: bool,
    ) -> Result<(), String> {
        if aligned {
            if let Some(voice) = self
                .stem_handoffs
                .iter_mut()
                .flat_map(|h| &mut h.voices)
                .find(|voice| voice.key == layer)
            {
                voice.samples = samples;
                voice.sample_rate = sample_rate;
                voice.gain = gain;
                return Ok(());
            }
        }
        let engine = self.engine_mut()?;
        if aligned {
            engine.play_layer_at_next_bar_at_sample_rate(
                key(layer),
                samples,
                sample_rate,
                gain,
                true,
            )
        } else {
            engine.play_layer_at_sample_rate(key(layer), samples, sample_rate, gain, true)
        }
        .map_err(|error| error.to_string())?;
        for handoff in &mut self.stem_handoffs {
            if handoff.source == Some(layer) {
                handoff.source = None;
            }
        }
        Ok(())
    }

    fn stop_layer(&mut self, layer: LayerKey) -> Result<(), String> {
        self.engine_mut()?
            .stop_layer(key(layer))
            .map_err(|e| e.to_string())?;
        let mut i = 0;
        while i < self.stem_handoffs.len() {
            let handoff = &mut self.stem_handoffs[i];
            if handoff.source == Some(layer) {
                handoff.source = None;
            }
            handoff.voices.retain(|v| v.key != layer);
            if handoff.voices.is_empty() {
                if let Some(source) = handoff.source {
                    self.engine_mut()?
                        .stop_layer(key(source))
                        .map_err(|e| e.to_string())?;
                }
                self.stem_handoffs.swap_remove(i);
            } else {
                i += 1;
            }
        }
        Ok(())
    }
}

impl StemPlayback for EngineAudio {
    fn queue_stem_group(
        &mut self,
        source: Option<LayerKey>,
        voices: Vec<StemVoice>,
    ) -> Result<(), String> {
        if self
            .stem_handoffs
            .iter()
            .flat_map(|h| &h.voices)
            .any(|v| Some(v.key) == source)
        {
            return Err("wait for the source stem to start before separating it again".into());
        }
        let engine = self.engine_mut()?;
        for (i, voice) in voices.iter().enumerate() {
            if let Err(error) = engine.play_layer_at_next_bar_at_sample_rate(
                key(voice.key),
                vec![0.0],
                voice.sample_rate,
                0.0,
                true,
            ) {
                for reserved in &voices[..i] {
                    engine
                        .stop_layer(key(reserved.key))
                        .map_err(|e| e.to_string())?;
                }
                return Err(error.to_string());
            }
        }
        self.stem_handoffs.push(StemHandoff { source, voices });
        Ok(())
    }
}

#[cfg(test)]
mod tests;

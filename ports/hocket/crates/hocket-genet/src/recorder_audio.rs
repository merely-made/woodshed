// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Standalone native adapter. The reusable recorder never constructs an Engine.
use hocket_engine::{AudioDeviceSelection, AudioHost, Engine};
use hocket_recorder::{
    AudioAvailability, AudioObservation, CaptureCompletion, CaptureMode, CapturePhase,
    CaptureToken, LayerKey, RecorderAudio, StemPlayback, StemVoice,
};

pub struct DesktopRecorderAudio {
    host: Option<AudioHost>,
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
    fn start(self, engine: &mut Engine) -> Result<(), hocket_engine::EngineError> {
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

impl DesktopRecorderAudio {
    pub fn new(receipt: bool) -> Self {
        let engine = if receipt {
            Err("audio inactive in appearance receipt".into())
        } else {
            Engine::new().map_err(|error| error.to_string())
        };
        Self::from_engine(engine)
    }

    pub(crate) fn from_engine(engine: Result<Engine, String>) -> Self {
        Self {
            host: engine.as_ref().ok().map(|engine| engine.host().clone()),
            engine,
            accepted: None,
            device_failure: None,
            stem_handoffs: Vec::new(),
        }
    }

    pub fn restart(&mut self, selection: &AudioDeviceSelection) -> Result<(), String> {
        if self.accepted.is_some() {
            return Err("stop capture before changing audio".into());
        }
        self.engine = if let Some(host) = &self.host {
            match host.reopen(Engine::runtime_config(selection)) {
                Ok(()) => Engine::mount(host).map_err(|e| e.to_string()),
                Err(e) if host.sample_rate().is_some() => return Err(e.to_string()),
                Err(e) => Err(e.to_string()),
            }
        } else {
            Engine::new_with_audio_devices(selection)
                .inspect(|engine| self.host = Some(engine.host().clone()))
                .map_err(|e| e.to_string())
        };
        self.stem_handoffs.clear();
        self.engine.as_ref().map(|_| ()).map_err(Clone::clone)
    }

    pub fn take_device_failure(&mut self) -> Option<String> {
        self.device_failure.take()
    }

    pub(crate) fn output_probe(&self) -> serde_json::Value {
        match &self.engine {
            Ok(engine) => {
                serde_json::json!({"assigned":engine.voice_count(), "queued":engine.pending_layer_count(),
                "bar_phase":engine.click_in_bar_phase(), "sample_rate":engine.sample_rate(),
                "meter_active":engine.peak_db()[0].is_finite(), "input_frames":engine.recent_input().len()})
            },
            Err(error) => serde_json::json!({"error":error}),
        }
    }
    fn engine(&mut self) -> Result<&mut Engine, String> {
        self.engine.as_mut().map_err(|error| error.clone())
    }
}

fn key(value: LayerKey) -> hocket_engine::LayerKey {
    hocket_engine::LayerKey::new(value.track_id, value.layer_index)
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

impl RecorderAudio for DesktopRecorderAudio {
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
        let Ok(engine) = &mut self.engine else {
            return AudioObservation {
                error: self.engine.as_ref().err().cloned(),
                ..Default::default()
            };
        };
        // Check the device before the reader can turn its last buffered input
        // into a take. Media completed in a previous frame remains drainable.
        let host = engine.host().clone();
        let mut tick_error = None;
        let service = host.service_with(|health| {
            tick_error = match health.messages.last() {
                Some(message) => Some(message.clone()),
                None => engine
                    .tick()
                    .and_then(|()| {
                        // Start the stems and retire the source in the same graph update.
                        let mut i = 0;
                        while i < self.stem_handoffs.len() {
                            if self.stem_handoffs[i]
                                .voices
                                .iter()
                                .any(|voice| engine.is_layer_assigned(key(voice.key)))
                            {
                                self.stem_handoffs.swap_remove(i).start(engine)?;
                            } else {
                                i += 1;
                            }
                        }
                        Ok(())
                    })
                    .err()
                    .map(|e| e.to_string()),
            };
        });
        let failure = match service {
            Ok(health) if health.all_ok() => None,
            Ok(mut health) => Some(
                health
                    .messages
                    .pop()
                    .unwrap_or_else(|| "audio device stream stopped".into()),
            ),
            // A reentrant frame cannot service the graph, but the host remains
            // open. Leave its mount and capture ticket for the next frame.
            Err(error) if host.sample_rate().is_some() => {
                tick_error = Some(error.to_string());
                None
            },
            Err(error) => Some(error.to_string()),
        };
        if let Some(error) = failure {
            let completed = take_completed(engine, &mut self.accepted);
            let retired_capture = self.accepted.take().map(|(token, _, _)| token);
            self.device_failure = Some(error.clone());
            self.engine = Err(error.clone());
            return AudioObservation {
                completed,
                retired_capture,
                error: Some(error),
                ..Default::default()
            };
        }
        let phase = match engine.pending_capture_progress() {
            hocket_engine::CapturePhase::Idle => CapturePhase::Idle,
            hocket_engine::CapturePhase::Waiting {
                bars_remaining,
                samples_until_next_bar,
            } => CapturePhase::Waiting {
                bars_remaining,
                samples_until_next_bar,
            },
            hocket_engine::CapturePhase::Recording { progress } => {
                CapturePhase::Recording { progress }
            },
            hocket_engine::CapturePhase::FreeRecording { samples_done } => {
                CapturePhase::FreeRecording { samples_done }
            },
            hocket_engine::CapturePhase::Complete => CapturePhase::Complete,
        };
        let completed = take_completed(engine, &mut self.accepted);
        let retired_capture = if matches!(phase, CapturePhase::Idle) && completed.is_none() {
            self.accepted.take().map(|(token, _, _)| token)
        } else {
            None
        };
        AudioObservation {
            phase,
            meter_db: engine.peak_db(),
            completed,
            retired_capture,
            error: tick_error,
        }
    }
    fn set_clock(
        &mut self,
        bpm: f32,
        numerator: u8,
        denominator: u8,
        click: bool,
    ) -> Result<(), String> {
        let engine = self.engine()?;
        engine
            .set_tempo(bpm, numerator, denominator)
            .map_err(|error| error.to_string())?;
        engine.set_click_enabled(click).map_err(|e| e.to_string())
    }
    fn set_click(&mut self, enabled: bool) -> Result<(), String> {
        self.engine()?
            .set_click_enabled(enabled)
            .map_err(|e| e.to_string())
    }
    fn begin_capture(&mut self, token: CaptureToken, mode: CaptureMode) -> Result<(), String> {
        if self.accepted.is_some() {
            return Err("capture is still owned by the audio adapter".into());
        }
        let engine = self.engine()?;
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
        self.engine()?.stop_free_capture();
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
            // A tempo replay before the boundary updates this member of the
            // admitted group and keeps the group's common start.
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
        let engine = self.engine()?;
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
                // A new unmute supersedes the requested source retirement.
                handoff.source = None;
            }
        }
        Ok(())
    }

    fn stop_layer(&mut self, layer: LayerKey) -> Result<(), String> {
        self.engine()?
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
                    self.engine()?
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

impl StemPlayback for DesktopRecorderAudio {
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
        let engine = self.engine()?;
        // Each silent next-bar start reserves a real engine slot. Any one of
        // them becoming due triggers every member in the same graph update,
        // even when the device crossed a bar between two reservations.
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

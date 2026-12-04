// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Standalone native adapter. The reusable recorder never constructs an Engine.
use hocket_engine::{AudioDeviceSelection, AudioHost, Engine};
use hocket_recorder::{
    AudioAvailability, AudioObservation, CaptureCompletion, CaptureMode, CapturePhase,
    CaptureToken, LayerKey, RecorderAudio,
};

pub struct DesktopRecorderAudio {
    host: Option<AudioHost>,
    engine: Result<Engine, String>,
    accepted: Option<(CaptureToken, u32, CaptureMode)>,
    device_failure: Option<String>,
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
                None => engine.tick().err().map(|e| e.to_string()),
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
        .map_err(|error| error.to_string())
    }
    fn stop_layer(&mut self, layer: LayerKey) -> Result<(), String> {
        self.engine()?
            .stop_layer(key(layer))
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hocket_model::SessionId;

    #[test]
    fn next_bar_layer_is_audible_in_the_first_render_after_the_due_poll() {
        let graph = Engine::runtime_config(&AudioDeviceSelection::default()).graph;
        let host = AudioHost::offline(graph, 48_000, 1, 2).unwrap();
        let mut audio = DesktopRecorderAudio::from_engine(Ok(Engine::mount(&host).unwrap()));
        audio.set_clock(600.0, 1, 4, false).unwrap();
        for _ in 0..4 {
            assert!(audio.poll().error.is_none());
            host.render(&[0.0; 256], &mut [0.0; 512]).unwrap();
        }
        let remaining = audio.engine().unwrap().samples_to_next_bar().unwrap();
        let key = LayerKey {
            track_id: hocket_model::TrackId::new(),
            layer_index: 0,
        };
        audio
            .play_layer(key, vec![0.25; 32], 48_000, 1.0, true)
            .unwrap();
        let frames = remaining + 128;
        let mut before = vec![0.0; frames * 2];
        host.render(&vec![0.0; frames], &mut before).unwrap();
        assert!(before.iter().all(|sample| sample.abs() < 1e-5));
        assert_eq!(audio.engine().unwrap().pending_layer_count(), 1);

        assert!(audio.poll().error.is_none());
        assert_eq!(audio.engine().unwrap().voice_count(), 1);
        let mut after = [0.0; 2048];
        host.render(&[0.0; 1024], &mut after).unwrap();
        assert!(
            after[1024..]
                .iter()
                .all(|sample| (sample - 0.25).abs() < 1e-5)
        );
    }

    #[test]
    fn device_loss_retires_capture_and_restart_remounts_on_the_same_host() {
        let selection = AudioDeviceSelection::default();
        let host =
            AudioHost::offline(Engine::runtime_config(&selection).graph, 48_000, 1, 2).unwrap();
        let mut audio = DesktopRecorderAudio::from_engine(Ok(Engine::mount(&host).unwrap()));
        assert!(audio.poll().error.is_none());
        host.render(&[0.0; 256], &mut [0.0; 512]).unwrap();
        let token = CaptureToken {
            session: SessionId::new(),
            epoch: SessionId::new(),
            generation: 0,
        };
        let generation = host.generation();
        let peer = host.mount("peer", Default::default()).unwrap();
        peer.with(|_| assert!(audio.restart(&selection).is_err()))
            .unwrap();
        audio.begin_capture(token, CaptureMode::Free).unwrap();
        let busy = peer.with(|_| audio.poll()).unwrap();
        assert!(busy.error.is_some());
        assert!(busy.retired_capture.is_none());
        assert!(audio.take_device_failure().is_none());
        assert!(audio.restart(&selection).is_err());
        assert_eq!(host.generation(), generation);

        host.render(&[0.5; 128], &mut [0.0; 256]).unwrap();
        host.close();
        let loss = audio.poll();
        assert!(loss.error.is_some());
        assert!(loss.completed.is_none());
        assert_eq!(loss.retired_capture, Some(token));
        assert!(audio.take_device_failure().is_some());
        assert!(audio.accepted.is_none());
        assert_eq!(audio.availability().sample_rate, 0);
        audio.restart(&selection).unwrap();
        assert_eq!(host.mount_labels().len(), 1);
        assert_eq!(audio.availability().sample_rate, 48_000);
        assert!(audio.poll().error.is_none());
        host.render(&[0.0; 256], &mut [0.0; 512]).unwrap();
        assert!(audio.availability().input);
        assert!(audio.poll().completed.is_none());

        audio.begin_capture(token, CaptureMode::Free).unwrap();
        host.render(&[0.25; 64], &mut [0.0; 128]).unwrap();
        assert!(audio.poll().error.is_none());
        audio.stop_free_capture(token).unwrap();
        host.close();
        let loss = audio.poll();
        assert!(loss.error.is_some());
        assert!(loss.retired_capture.is_none());
        let complete = loss.completed.unwrap();
        assert_eq!(complete.token, token);
        assert_eq!(complete.samples, [0.25; 64]);
    }
}

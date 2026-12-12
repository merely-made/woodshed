//! What every host does with the sound the views ask for: admit the backing,
//! realize queued commands, and report what the runtime accepted.

use crate::CpalBackend;
use woodshed_core::audio::{AudioBackend, AudioRequest, CalibrationStatus};
use woodshed_core::loop_plan::{LoopPlan, LooperSource};
use woodshed_core::song::SongDoc;
use woodshed_views::stage::UiState;

/// Realize everything the state holds continuously: the practice clock, drum
/// kit, metronome, tuner and looper backing. Idempotent; run after a dispatch.
pub fn push_continuous(
    ui: &mut UiState,
    backend: &mut CpalBackend,
    last_song: &mut Option<SongDoc>,
    last_loop_plan: &mut Option<LoopPlan>,
) {
    backend.sync_practice_clock(ui);
    // Calibration owns the shared runtime's click lane during a run.
    if !ui.calib_active {
        if let Err(error) = backend.sync_pack(ui.audio_pack.as_ref(), ui.transport) {
            ui.pack_notice = error;
        }
        backend.set_metronome(ui.transport);
    }
    backend.set_tuner_enabled(ui.tuner.enabled);
    admit_playback(ui, backend, last_song, last_loop_plan);
    backend.set_song_transport(ui.song_playing);
}

/// Write what the runtime accepted back into the view state.
pub fn publish_state(ui: &mut UiState, backend: &mut CpalBackend, song: Option<&SongDoc>) {
    ui.latency_ms = backend.latency_ms();
    backend.song_set_record_replace(ui.song_record_replace);
    // Source controls must include delayed legacy capture as well.
    ui.song_recording = backend.loop_capture_busy();
    ui.song_loop_bars = backend.song_loop_bars();
    ui.audio_error = backend.error().map(str::to_owned);
    ui.audio_availability = backend.availability();
    if !ui.audio_availability.tuner_active {
        ui.tuner.reading = None;
    }
    ui.recorder_observation = backend.recorder_observation(song);
}

/// Realize one queued command that needs only the audio runtime. A request
/// that also touches recording or its saved takes comes back for the host,
/// which owns that custody.
pub fn realize_request(
    ui: &mut UiState,
    backend: &mut CpalBackend,
    request: AudioRequest,
) -> Option<AudioRequest> {
    match request {
        AudioRequest::Audition(request) => {
            service_audition_request(ui, backend, &request);
        },
        AudioRequest::CardPreview(request) => {
            if ui.card_preview_is_current(&request) {
                let outcome = backend.admit_card_preview(&request.preview);
                ui.finish_card_preview_admission(&request, outcome);
            }
        },
        AudioRequest::SongRewind => backend.song_rewind(),
        AudioRequest::CancelPreview => backend.cancel_preview(),
        AudioRequest::PreviewVoicing => match ui.preview_voicing() {
            Ok(preview) => {
                if let Err(error) = backend.admit_card_preview(&preview) {
                    ui.card_timing_notice = Some(format!("Queued preview: {error}"));
                }
            },
            Err(error) => ui.card_timing_notice = Some(error.to_string()),
        },
        AudioRequest::PreviewPitches {
            pitches,
            duration_s,
            strum_s,
        } => {
            if !pitches.is_empty() {
                if let Err(error) = backend.admit_card_preview(&(pitches, duration_s, strum_s)) {
                    ui.card_timing_notice = Some(format!("Queued preview: {error}"));
                }
            }
        },
        AudioRequest::PreviewPhrase {
            before,
            after,
            chord_duration_s,
            gap_s,
            strum_s,
        } => {
            if !before.is_empty() && !after.is_empty() {
                backend.preview_phrase(&before, &after, chord_duration_s, gap_s, strum_s);
            }
        },
        AudioRequest::PreviewNote(freq) => backend.preview_note(freq, 0.9),
        AudioRequest::CalibrationStart => {
            backend.calibration_start();
            ui.calib_status = backend.calibration_poll();
            ui.calib_active = matches!(ui.calib_status, CalibrationStatus::Running { .. });
        },
        AudioRequest::CalibrationCancel => {
            backend.calibration_cancel();
            ui.calib_active = false;
            ui.calib_status = CalibrationStatus::Idle;
        },
        AudioRequest::CalibrationAccept => {
            if let CalibrationStatus::Success { latency_ms, .. } = ui.calib_status {
                backend.set_latency_ms(Some(latency_ms));
            }
            ui.calib_status = CalibrationStatus::Idle;
        },
        other => return Some(other),
    }
    None
}

/// Publish the admitted snapshot to the view. A refused edit must not make the
/// timeline or capture controls describe a plan the engine never loaded.
pub fn admit_playback(
    ui: &mut UiState,
    backend: &mut impl AudioBackend,
    last_song: &mut Option<SongDoc>,
    last_loop_plan: &mut Option<LoopPlan>,
) {
    let loaded_source = last_loop_plan
        .as_ref()
        .map_or(LooperSource::SavedSong, |plan| {
            LooperSource::Set(plan.owner)
        });
    if ui.looper.source != loaded_source && backend.loop_capture_busy() {
        ui.looper.source = loaded_source;
        ui.loop_admitted = last_loop_plan.clone();
        ui.loop_notice = Some("Stop recording / armed capture before changing backing source. The loaded backing remains active.".into());
        return;
    }
    match ui.looper.source {
        LooperSource::SavedSong => {
            if last_loop_plan.is_some() || last_song.as_ref() != Some(&ui.song) {
                match backend.try_set_song(&ui.song) {
                    Ok(()) => {
                        *last_song = Some(ui.song.clone());
                        *last_loop_plan = None;
                        ui.loop_admitted = None;
                        ui.loop_notice = None;
                    },
                    Err(reason) => {
                        ui.looper.source = loaded_source;
                        ui.loop_admitted = last_loop_plan.clone();
                        ui.loop_notice = Some(reason);
                        if last_song.is_none() && last_loop_plan.is_none() {
                            ui.song_playing = false;
                        }
                    },
                }
            }
        },
        LooperSource::Set(_) => {
            match ui.requested_loop_plan() {
                Ok(plan) => {
                    if last_loop_plan.as_ref() != Some(&plan) {
                        match backend.set_loop_plan(&plan) {
                            Ok(()) => {
                                *last_loop_plan = Some(plan);
                                *last_song = None;
                                ui.loop_notice = None;
                                ui.song_bar_live = 0;
                            },
                            Err(reason) => ui.loop_notice = Some(reason),
                        }
                    }
                },
                Err(_) => ui.loop_notice = Some("The selected Set is not ready. The loaded backing remains unchanged; open a Card below to resolve its readiness.".into()),
            }
            ui.loop_admitted = last_loop_plan.clone();
            if let Some(plan) = last_loop_plan.as_ref() {
                if ui
                    .loop_selected
                    .is_none_or(|id| plan.index_of(id).is_none())
                {
                    ui.loop_selected = plan.segments.first().map(|segment| segment.id);
                }
            }
            if last_loop_plan.is_none() && last_song.is_none() {
                ui.song_playing = false;
            }
        },
    }
}

/// Observations come from the accepted runtime, including after a one-shot
/// stops. Reading them does not admit or replace any product source.
pub struct AudioObservation {
    pub playing: bool,
    pub bar: Option<usize>,
    pub capture_busy: bool,
    pub loops: Vec<bool>,
    pub error: Option<String>,
    pub availability: woodshed_core::audio::AudioAvailability,
    pub recorder: woodshed_views::stage::RecorderObservation,
}

impl AudioObservation {
    pub fn changed(&self, ui: &UiState) -> bool {
        self.playing != ui.song_playing
            || self.bar.is_some_and(|bar| bar != ui.song_bar_live)
            || self.capture_busy != ui.song_recording
            || self.loops != ui.song_loop_bars
            || self.error != ui.audio_error
            || self.availability != ui.audio_availability
            || self.recorder != ui.recorder_observation
    }

    pub fn apply(self, ui: &mut UiState) {
        ui.song_playing = self.playing;
        if let Some(bar) = self.bar {
            ui.song_bar_live = bar;
        }
        ui.song_recording = self.capture_busy;
        ui.song_loop_bars = self.loops;
        ui.audio_error = self.error;
        ui.audio_availability = self.availability;
        if !ui.audio_availability.tuner_active {
            ui.tuner.reading = None;
        }
        ui.recorder_observation = self.recorder;
    }
}

/// Service the runtime and read back what it is doing.
pub fn observe_audio(backend: &mut CpalBackend) -> AudioObservation {
    backend.service();
    AudioObservation {
        playing: backend.observe_song_playing(),
        bar: backend.song_bar(),
        capture_busy: backend.loop_capture_busy(),
        loops: backend.song_loop_bars(),
        error: backend.error().map(str::to_owned),
        availability: backend.availability(),
        recorder: backend.recorder_observation(None),
    }
}

/// Explicit control-side preview admission; no fallback to the void audio API.
pub trait CardPreviewAdmission: AudioBackend {
    fn admit_card(
        &mut self,
        preview: &woodshed_core::card_timing::CardPreview,
    ) -> Result<(), String>;
    fn admit_audition(
        &mut self,
        _preview: &woodshed_core::card_timing::CardPreview,
    ) -> Result<(), String> {
        Err("This host cannot confirm audition admission.".into())
    }
}
impl CardPreviewAdmission for CpalBackend {
    fn admit_card(
        &mut self,
        preview: &woodshed_core::card_timing::CardPreview,
    ) -> Result<(), String> {
        self.admit_card_preview(preview)
    }
    fn admit_audition(
        &mut self,
        preview: &woodshed_core::card_timing::CardPreview,
    ) -> Result<(), String> {
        self.admit_audition_preview(preview)
    }
}

pub fn service_audition_request(
    ui: &mut UiState,
    backend: &mut impl CardPreviewAdmission,
    request: &woodshed_core::audio::AuditionRequest,
) {
    if ui.audition_is_current(request) {
        let result = backend.admit_audition(&request.preview);
        ui.finish_audition_admission(request, result);
    }
}

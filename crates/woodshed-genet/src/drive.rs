use woodshed_core::audio::{AudioBackend, CalibrationStatus, TRANSPORT_MAX_BPM, TRANSPORT_MIN_BPM};
use woodshed_core::midi::MidiBackend as _;
use woodshed_playback::{AudioObservation, observe_audio_with};
#[cfg(test)]
use woodshed_playback::{CardPreviewAdmission, observe_audio, service_audition_request};
use woodshed_views::stage::UiState;

use crate::shared::Shared;

pub fn wall_time_ms() -> Option<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|since| since.as_millis() as u64)
}

pub fn requires_live_frame(shared: &Shared, ui: &UiState) -> bool {
    crate::hocket::live(ui)
        || (ui.guitar.snapshot.diagnostics.recording
            && ui.section == woodshed_core::storage::AppSection::Guitar)
        || ui.tuner.enabled
        || ui.song_playing
        || ui.rehearsal_running
        || ui.stage.arpeggio_playing
        || ui.stage.exercise_playing
        || ui.stage.scale_run_playing
        || ui.calib_active
        || shared.midi.needs_service()
        || shared
            .backend
            .as_ref()
            .is_some_and(woodshed_playback::CpalBackend::needs_service)
        || (shared.midi.connected_input().is_some()
            && (ui.midi.clock_slave || ui.section == woodshed_core::storage::AppSection::Settings))
}

pub fn poll_audio(shared: &mut Shared) -> Option<AudioObservation> {
    let backend = shared.backend.as_mut()?;
    let mut observation = observe_audio_with(backend, |health| shared.hocket.observe(health));
    observation.recorder = backend.recorder_observation(shared.last_song.as_ref());
    Some(observation)
}

pub fn frame(shared: &mut Shared, ui: &mut UiState) -> bool {
    if !crate::capture_persistence::session_current(shared, ui) {
        if let Some(backend) = shared.backend.as_mut() {
            backend.service();
            ui.audio_availability = backend.availability();
            if !ui.audio_availability.tuner_active {
                ui.tuner.reading = None;
            }
            return backend.needs_service();
        }
        ui.audio_availability = shared
            .backend
            .as_ref()
            .map(woodshed_playback::CpalBackend::availability)
            .unwrap_or_default();
        if !ui.audio_availability.tuner_active {
            ui.tuner.reading = None;
        }
        return false;
    }
    let mut animating = crate::sync::poll_midi_state(ui, &mut shared.midi);
    let previous_history = ui.practice_history.len();
    let previous_cursor = ui.rehearsal_set().cursor;
    if let Some(observation) = poll_audio(shared) {
        observation.apply(ui);
    }
    crate::hocket::service(shared, ui);
    animating |= crate::hocket::live(ui);
    crate::capture_persistence::persist_if_changed(shared, ui);
    let midi_in_connected = shared.midi.connected_input().is_some();
    let midi_clock_bpm = shared.midi.clock_bpm();
    let midi_events = shared.midi.recent_events();
    ui.now_ms = wall_time_ms();

    let Some(backend) = shared.backend.as_mut() else {
        ui.audio_availability = Default::default();
        ui.tuner.reading = None;
        if ui.practice_clock_managed && ui.rehearsal_running {
            ui.stop_rehearsal();
            ui.card_timing_notice =
                Some("Audio output is unavailable. Run requires an active output clock.".into());
        }
        return animating;
    };

    if ui.tuner.enabled {
        ui.tuner.reading = backend.tuner_reading();
        animating = true;
    }
    animating |= ui.song_playing || backend.needs_service();
    animating |= backend.sync_practice_clock(ui);

    ui.midi.clock_bpm = midi_clock_bpm;
    ui.midi.events = midi_events;
    if midi_in_connected
        && (ui.midi.clock_slave || ui.section == woodshed_core::storage::AppSection::Settings)
    {
        animating = true;
    }
    if midi_in_connected && ui.midi.clock_slave {
        if let Some(bpm) = midi_clock_bpm {
            let bpm = bpm.clamp(TRANSPORT_MIN_BPM, TRANSPORT_MAX_BPM);
            if (ui.transport.bpm - bpm).abs() > 0.3 {
                ui.set_bpm(bpm);
                backend.set_metronome(ui.transport);
            }
        }
    }
    if ui.calib_active {
        let status = backend.calibration_poll();
        ui.calib_status = status;
        animating = true;
        if !matches!(status, CalibrationStatus::Running { .. }) {
            ui.calib_active = false;
        }
    }
    ui.latency_ms = backend.latency_ms();
    ui.sync_neck();
    ui.sync_card_rename();
    if ui.practice_history.len() != previous_history || ui.rehearsal_set().cursor != previous_cursor
    {
        crate::capture_persistence::persist(shared, ui);
    }
    animating
}

pub fn clock_out(ui: &UiState) -> (bool, bool, f32) {
    (ui.midi.clock_out, ui.transport.playing, ui.transport.bpm)
}

#[cfg(test)]
fn refresh_rehearsal_clock(
    last: &mut Option<std::time::Instant>,
    instruction: &mut Option<String>,
    ui: &UiState,
) {
    let current = if ui.rehearsal_running {
        ui.rehearsal_card().map(|card| {
            serde_json::to_string(&(
                ui.rehearsal_owner,
                card,
                ui.transport.bpm.to_bits(),
                ui.card_started_ms,
            ))
            .expect("Card and clock state are serializable")
        })
    } else {
        None
    };
    if current != *instruction {
        *last = None;
        *instruction = current;
    }
}

#[cfg(test)]
fn service_card_requests(ui: &mut UiState, backend: &mut impl CardPreviewAdmission) {
    loop {
        match ui.audio_requests.first() {
            Some(woodshed_core::audio::AudioRequest::Audition(_)) => {
                let woodshed_core::audio::AudioRequest::Audition(request) =
                    ui.audio_requests.remove(0)
                else {
                    unreachable!()
                };
                service_audition_request(ui, backend, &request);
            },
            Some(woodshed_core::audio::AudioRequest::CardPreview(_)) => {
                let woodshed_core::audio::AudioRequest::CardPreview(request) =
                    ui.audio_requests.remove(0)
                else {
                    unreachable!()
                };
                if ui.card_preview_is_current(&request) {
                    let result = backend.admit_card(&request.preview);
                    ui.finish_card_preview_admission(&request, result);
                }
            },
            Some(woodshed_core::audio::AudioRequest::CancelPreview) => {
                ui.audio_requests.remove(0);
                backend.cancel_preview();
            },
            _ => break,
        }
    }
}

#[cfg(test)]
fn rehearsal_dwell(
    last: &mut Option<std::time::Instant>,
    ui: &mut UiState,
    backend: &mut impl CardPreviewAdmission,
    now: std::time::Instant,
) -> bool {
    service_card_requests(ui, backend);
    if !ui.rehearsal_running || ui.rehearsal_set().cards.is_empty() {
        *last = None;
        return false;
    }
    if ui.rehearsal_pending {
        *last = None;
        return true;
    }
    let resolved = ui
        .rehearsal_card()
        .map(|card| woodshed_core::card_dwell(card, ui.transport.bpm));
    let dwell = match resolved {
        Some(Ok(Some(dwell))) => dwell,
        Some(Ok(None)) => {
            *last = None;
            return true;
        },
        Some(Err(error)) => {
            ui.stop_rehearsal();
            ui.card_timing_notice = Some(error.to_string());
            *last = None;
            return false;
        },
        None => {
            *last = None;
            return false;
        },
    };
    match last {
        Some(t) if now.duration_since(*t) >= dwell => {
            if ui.advance_rehearsal_cursor() {
                service_card_requests(ui, backend);
            } else {
                ui.stop_rehearsal();
            }
            *last = Some(now);
        },
        None => *last = Some(now),
        _ => {},
    }
    ui.rehearsal_running
}

#[cfg(test)]
#[path = "drive/tests.rs"]
mod tests;

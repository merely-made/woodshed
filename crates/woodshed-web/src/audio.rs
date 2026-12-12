//! Sound in a tab: the desktop's audio backend over Web Audio.
//!
//! A browser refuses sound until the person has clicked or typed, so the
//! output opens on the first such gesture rather than at boot. What the views
//! asked for before then waits in their queue and is heard once it opens.

use std::cell::RefCell;
use std::rc::Rc;

use cambium_rootstock::HostWake;
use wasm_bindgen::prelude::*;
use woodshed_core::audio::{AudioAvailability, AudioBackend as _, AudioRequest, AudioStreamStatus};
use woodshed_core::loop_plan::LoopPlan;
use woodshed_core::song::SongDoc;
use woodshed_playback::{
    CpalBackend, observe_audio, publish_state, push_continuous, realize_request,
};
use woodshed_views::stage::UiState;

/// Gestures that can start audio. The browser decides which of them count.
const GESTURES: [&str; 4] = ["pointerdown", "mousedown", "pointerup", "keydown"];

/// Requests kept while the output is still closed.
const WAITING_REQUESTS: usize = 8;

#[derive(Default)]
pub(crate) struct WebAudio {
    backend: Option<CpalBackend>,
    last_song: Option<SongDoc>,
    last_loop_plan: Option<LoopPlan>,
}

impl WebAudio {
    /// Open the output on the first gesture the browser accepts, then stop
    /// listening. The wake runs a frame, which picks up whatever is waiting.
    pub(crate) fn open_on_gesture(audio: &Rc<RefCell<Self>>, wake: &HostWake) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let slot: Rc<RefCell<Option<Closure<dyn FnMut()>>>> = Rc::default();
        let (audio, wake) = (audio.clone(), wake.callback());
        let (registered, target) = (slot.clone(), window.clone());
        *slot.borrow_mut() = Some(Closure::new(move || {
            if !target.navigator().user_activation().has_been_active() {
                return;
            }
            let Ok(mut audio) = audio.try_borrow_mut() else {
                return;
            };
            if audio.backend.is_none() {
                let mut backend = CpalBackend::new();
                backend.set_wake(wake.clone());
                audio.backend = Some(backend);
                wake();
            }
            if let Some(callback) = registered.borrow().as_ref() {
                for name in GESTURES {
                    let _ = target.remove_event_listener_with_callback_and_bool(
                        name,
                        callback.as_ref().unchecked_ref(),
                        true,
                    );
                }
            }
        }));
        if let Some(callback) = slot.borrow().as_ref() {
            for name in GESTURES {
                // Capture phase, so the output is open before the canvas
                // handles the same press.
                let _ = window.add_event_listener_with_callback_and_bool(
                    name,
                    callback.as_ref().unchecked_ref(),
                    true,
                );
            }
        }
    }

    /// Realize the view state and its queued requests.
    pub(crate) fn push(&mut self, ui: &mut UiState) {
        ui.sync();
        let Some(backend) = self.backend.as_mut() else {
            ui.audio_availability = AudioAvailability {
                output: AudioStreamStatus::Unopened,
                input: AudioStreamStatus::Unopened,
                tuner_active: false,
            };
            let excess = ui.audio_requests.len().saturating_sub(WAITING_REQUESTS);
            ui.audio_requests.drain(..excess);
            return;
        };
        backend.service();
        push_continuous(ui, backend, &mut self.last_song, &mut self.last_loop_plan);
        for request in std::mem::take(&mut ui.audio_requests) {
            match realize_request(ui, backend, request) {
                None | Some(AudioRequest::LoopPurgeTakes) => {},
                // What is left is recording, and a tab has no microphone yet.
                Some(_) => {
                    ui.loop_notice = Some("Recording is not available in the browser yet.".into());
                },
            }
        }
        publish_state(ui, backend, self.last_song.as_ref());
    }

    /// Observe the runtime once per frame. Returns whether it needs another.
    pub(crate) fn frame(&mut self, ui: &mut UiState) -> bool {
        let Some(backend) = self.backend.as_mut() else {
            return false;
        };
        if !ui.audio_requests.is_empty()
            || ui.audio_availability.output == AudioStreamStatus::Unopened
        {
            self.push(ui);
            return true;
        }
        let mut observation = observe_audio(backend);
        observation.recorder = backend.recorder_observation(self.last_song.as_ref());
        observation.apply(ui);
        let practicing = backend.sync_practice_clock(ui);
        practicing || ui.song_playing || backend.needs_service()
    }
}

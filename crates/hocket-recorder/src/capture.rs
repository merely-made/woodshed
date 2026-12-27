use super::*;

impl Recorder {
    pub fn service(&mut self, audio: &mut impl RecorderAudio, now_ms: u64, delta_secs: f32) {
        let observation = audio.poll();
        let had_error = self.availability.error.is_some();
        let had_input = self.availability.input;
        self.availability = audio.availability();
        if self.availability.sample_rate == 0 {
            self.cancel_input_request();
            self.status = self
                .availability
                .error
                .clone()
                .unwrap_or_else(|| "audio unavailable".into());
        } else if self.availability.error.is_none()
            && (had_error
                || self.status == "audio unavailable"
                || (self.input_on_demand && had_input && !self.availability.input))
        {
            self.reset_status_from_availability();
        }
        if let Some(error) = &self.availability.error {
            self.status = error.clone();
        }
        self.phase = observation.phase;
        self.meter_db = observation.meter_db;
        for (meter, db) in self.meters.iter_mut().zip(self.meter_db) {
            let normalized = if db.is_finite() {
                ((db + 60.0) / 60.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            meter.update(normalized, delta_secs.clamp(0.0, 0.25));
        }
        if let Some(error) = observation.error {
            self.status = error.clone();
            self.availability.input = false;
            // A dropped take is a lasting result, even when the next output
            // tick is healthy. Keep the reason visible until the user retries.
            if !self.input_on_demand || observation.retired_capture.is_none() {
                self.availability.error = Some(error);
            }
        }
        if let Some(completion) = observation.completed {
            if let Err(error) = self.promote(completion, audio, now_ms, observation.restarted) {
                self.status = error;
            }
        } else if observation.retired_capture.is_some_and(|token| {
            self.ticket
                .as_ref()
                .is_some_and(|ticket| ticket.token == token)
        }) {
            self.ticket = None;
        }
        // Account for the old ticket first. Restarting clears the ticket and
        // replays the saved layers, including any take completed before loss.
        if observation.restarted {
            self.audio_restarted();
        }
        for key in self.pending_stops.clone() {
            self.stop_voice(audio, key);
        }
        if self.retire_voices {
            self.stop_voices(audio);
            self.retire_voices = !self.playing.is_empty();
        }
        if self.needs_sync
            && !self.is_recording()
            && !self.retire_voices
            && self.availability.sample_rate != 0
        {
            match self.sync_audio(audio) {
                Ok(()) => {
                    self.needs_sync = false;
                    if self.status.starts_with("previous capture is draining") {
                        self.reset_status_from_availability();
                    }
                },
                Err(error) => self.status = error,
            }
        }
        if self.needs_replay && !self.needs_sync {
            self.reconcile_all(audio);
            self.needs_replay = false;
        }
        while let Some(action) = self.actions.pop_front() {
            if let Err(error) = self.apply(action, audio, now_ms) {
                self.status = error;
            }
        }
        for (track, layer, phrase) in std::mem::take(&mut self.imported_replay) {
            if let Some(index) = self.session.tracks.iter().position(|t| t.id == track) {
                if self
                    .session
                    .tracks
                    .get(index)
                    .and_then(|track| track.layers.get(usize::from(layer)))
                    .is_some_and(|occurrence| occurrence.phrase_id == phrase)
                {
                    self.play_from_store(audio, index, usize::from(layer));
                }
            }
        }
    }

    /// Hosts that can acquire a microphone on Record opt in explicitly.
    pub fn set_input_on_demand(&mut self, enabled: bool) {
        self.input_on_demand = enabled;
        if !enabled {
            self.cancel_input_request();
        }
    }

    /// A hidden panel must not start a new take from a late permission reply.
    /// Finish a free take now and let a timed take reach its normal boundary.
    pub fn finish_on_hide(&mut self, audio: &mut impl RecorderAudio) {
        self.cancel_input_request();
        if let Some(ticket) = &self.ticket
            && ticket.mode == CaptureMode::Free
            && let Err(reason) = audio.stop_free_capture(ticket.token)
        {
            self.status = reason;
        }
    }

    pub fn can_record(&self) -> bool {
        self.input_available() || (self.input_on_demand && self.availability.sample_rate != 0)
    }

    pub fn input_request(&self) -> Option<CaptureToken> {
        self.pending_input.as_ref().map(|ticket| ticket.token)
    }

    pub(super) fn cancel_input_request(&mut self) {
        if self.pending_input.take().is_some() {
            self.reset_status_from_availability();
        }
    }

    /// Only the current request may turn an admitted input into a capture.
    pub fn resolve_input(
        &mut self,
        token: CaptureToken,
        audio: &mut impl RecorderAudio,
        result: Result<(), String>,
    ) {
        if self.input_request() != Some(token) {
            return;
        }
        let ticket = self.pending_input.take().unwrap();
        self.availability = audio.availability();
        let result = result.and_then(|()| {
            if token.session != self.session.id
                || token.epoch != self.epoch
                || self.armed_index().map(|i| self.session.tracks[i].id) != Some(ticket.track)
                || self.availability.sample_rate != ticket.sample_rate
                || !self.input_available()
                || self.needs_sync
            {
                return Err("Recording target or audio changed. Press Record again.".into());
            }
            self.start_capture(audio, ticket)
        });
        match result {
            Ok(()) => self.reset_status_from_availability(),
            Err(reason) => self.status = reason,
        }
    }

    pub(super) fn start_capture(
        &mut self,
        audio: &mut impl RecorderAudio,
        ticket: Ticket,
    ) -> Result<(), String> {
        audio.begin_capture(ticket.token, ticket.mode)?;
        self.phase = match ticket.mode {
            CaptureMode::Free => CapturePhase::FreeRecording { samples_done: 0 },
            CaptureMode::Clocked { count_in, .. } => CapturePhase::Waiting {
                bars_remaining: count_in.saturating_add(1),
                samples_until_next_bar: 0,
            },
        };
        self.ticket = Some(ticket);
        Ok(())
    }

    pub(super) fn promote(
        &mut self,
        completion: CaptureCompletion,
        audio: &mut impl RecorderAudio,
        now: u64,
        restarting: bool,
    ) -> Result<(), String> {
        let Some(ticket) = &self.ticket else {
            return Ok(());
        };
        if completion.token != ticket.token || completion.token.session != self.session.id {
            return Ok(());
        }
        let ticket = self.ticket.take().unwrap();
        if completion.sample_rate != ticket.sample_rate
            || completion.sample_rate == 0
            || completion.samples.iter().any(|sample| !sample.is_finite())
        {
            return Err(
                "captured audio differs from its admitted rate or contains invalid samples".into(),
            );
        }
        if completion.samples.is_empty() {
            return Ok(());
        }
        let index = self
            .session
            .tracks
            .iter()
            .position(|track| track.id == ticket.track)
            .ok_or("captured track is no longer available")?;
        let layer_index = u16::try_from(self.session.tracks[index].layers.len())
            .map_err(|_| "captured layer exceeds recorder bound")?;
        let media = self.store.put(&completion.samples, ticket.sample_rate);
        let phrase = Phrase::new(media, ticket.bars, ticket.bpm, now);
        let layer = Layer::new(phrase.id);
        self.history.commit(
            Edit::AppendLayer {
                track_id: ticket.track,
                phrase,
                layer,
            },
            &mut self.session,
            now,
        );
        let key = LayerKey {
            track_id: ticket.track,
            layer_index,
        };
        if !restarting && self.occurrence_is_audible(index, usize::from(layer_index)) {
            audio.play_layer(
                key,
                completion.samples,
                ticket.sample_rate,
                1.0,
                matches!(ticket.mode, CaptureMode::Clocked { .. }),
            )?;
            self.playing.insert(key);
        }
        Ok(())
    }

    pub(super) fn sync_audio(&mut self, audio: &mut impl RecorderAudio) -> Result<(), String> {
        if !self.session.bpm.is_finite()
            || self.session.bpm < 1.0
            || self.session.time_signature.numerator == 0
            || self.session.time_signature.denominator == 0
        {
            return Err("recorder clock is invalid".into());
        }
        self.stop_voices(audio);
        if !self.playing.is_empty() {
            return Err("previous recorder voices have not stopped".into());
        }
        audio.set_clock(
            self.session.bpm,
            self.session.time_signature.numerator,
            self.session.time_signature.denominator,
            self.click,
        )
    }

    pub(super) fn reset_status_from_availability(&mut self) {
        if self.availability.error.is_some() || !self.pending_stops.is_empty() {
            return;
        }
        self.status = if self.pending_input.is_some() {
            "Waiting for microphone access. Press Record again to cancel."
        } else if self.availability.input {
            "system audio"
        } else if self.input_on_demand {
            "Record to request microphone access"
        } else {
            "output only · input unavailable"
        }
        .into();
    }
}

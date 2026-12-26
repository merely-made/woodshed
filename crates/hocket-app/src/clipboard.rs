use super::*;

impl HocketApp {
    pub fn copy_contact_token(&mut self) {
        if self.services.handoff {
            self.submit(Command::CopyToken);
        }
    }

    pub fn copy_audio(&mut self) {
        if !self.services.clipboard || !self.ready_for("copying audio") {
            return;
        }
        let mix = match hocket_project::export::render_mix(
            &self.recorder.session,
            &self.recorder.store,
            &self.recorder.solo,
            self.export_length,
        ) {
            Ok(mix) => mix,
            Err(error) => {
                self.project_status = ProjectStatus::Error(format!("copy audio: {error}"));
                return;
            },
        };
        let bytes = match hocket_project::export::encode_stereo_wav_bytes(&mix) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.project_status = ProjectStatus::Error(format!("copy audio: {error}"));
                return;
            },
        };
        let label = format!("{} loop", self.project_label());
        self.copied_audio = Some(bytes.clone());
        self.submit(Command::WriteAudio { label, wav: bytes });
    }

    pub fn paste_audio(&mut self) {
        if self.services.clipboard && self.ready_for("pasting audio") {
            self.submit(Command::ReadAudio);
        }
    }

    pub(super) fn paste_bytes(
        &mut self,
        track_id: hocket_model::TrackId,
        from_clipboard: Option<Vec<u8>>,
    ) {
        if self.capture_busy()
            || self
                .recorder
                .armed_index()
                .map(|i| self.recorder.session.tracks[i].id)
                != Some(track_id)
        {
            self.project_status =
                ProjectStatus::Error("the recording target changed before paste".into());
            return;
        }
        let Some(bytes) = from_clipboard.or_else(|| self.copied_audio.clone()) else {
            self.project_status = ProjectStatus::Error("no audio on the clipboard".to_string());
            return;
        };
        let mix = match hocket_project::export::decode_wav_bytes(&bytes) {
            Ok(mix) => mix,
            Err(error) => {
                self.project_status = ProjectStatus::Error(format!("paste audio: {error}"));
                return;
            },
        };
        if mix.samples.is_empty() {
            self.project_status = ProjectStatus::Error("pasted audio is empty".to_string());
            return;
        }
        if let Err(error) = self.recorder.append_imported_audio(
            track_id,
            &mix.samples,
            mix.sample_rate,
            self.now_ms,
        ) {
            self.project_status = ProjectStatus::Error(format!("paste audio: {error}"));
            return;
        }
        self.project_status = ProjectStatus::AudioPasted;
    }

    pub fn recipient_fingerprint(&self) -> Option<String> {
        self.recipient.as_ref().map(fingerprint)
    }

    pub fn paste_recipient(&mut self) {
        if self.services.handoff {
            self.submit(Command::PasteRecipient);
        }
    }

    pub fn can_hand_off(&self) -> bool {
        self.services.handoff && self.recipient.is_some()
    }

    pub fn hand_off(&mut self) {
        if !self.services.handoff || !self.ready_for("handing off") {
            return;
        }
        let Some(recipient) = self.recipient else {
            self.project_status = ProjectStatus::Error("paste a recipient first".into());
            return;
        };
        let mut bundle = self.recorder.project_bundle();
        bundle.audio_pack = None;
        self.submit(Command::WriteHandoff {
            name: format!("{}.hocket", self.project_label()),
            recipient,
            bundle,
            media: self.recorder.store.clone(),
        });
    }

    pub fn choose_handoff_to_open(&mut self) {
        if self.services.handoff {
            self.submit(Command::ReadHandoff);
        }
    }

    pub fn has_incoming(&self) -> bool {
        self.incoming.is_some()
    }

    pub fn incoming_sender_fingerprint(&self) -> Option<String> {
        self.incoming
            .as_ref()
            .map(|received| fingerprint(&received.sender))
    }

    pub fn incoming_summary(&self) -> Option<String> {
        self.incoming.as_ref().map(|received| {
            let session = &received.bundle.session;
            let layers: usize = session.tracks.iter().map(|track| track.layers.len()).sum();
            let continues = session.id == self.recorder.session.id;
            format!(
                "{} \u{00b7} {} tracks \u{00b7} {} layers \u{00b7} {} media",
                if continues {
                    "continues this session"
                } else {
                    "a new session"
                },
                session.tracks.len(),
                layers,
                received.media.len()
            )
        })
    }

    pub fn discard_incoming(&mut self) {
        self.incoming = None;
    }

    pub fn accept_incoming(&mut self) {
        if self.incoming.is_none() || self.preservation.is_some() {
            return;
        }
        self.preservation = Some(Preservation::Accept);
        self.retry_preservation();
    }

    pub(super) fn adopt_incoming(&mut self) {
        if let Some(received) = self.incoming.as_ref() {
            if let Err(error) = received.bundle.validate() {
                self.project_status = ProjectStatus::Error(format!("accept: {error}"));
                return;
            }
        }
        let Some(received) = self.incoming.clone() else {
            return;
        };
        let sender = received.sender;
        if received.bundle.session.id == self.recorder.session.id {
            let mut bundle = self.recorder.project_bundle();
            let mut media = self.recorder.store.clone();
            match received.accept_branch(&mut bundle, &mut media) {
                Ok(_report) => {
                    self.recorder.stop_all();
                    self.retire_project_work();
                    let missing_media = bundle
                        .session
                        .phrases
                        .values()
                        .map(|phrase| phrase.media)
                        .filter(|reference| media.get(reference).is_none())
                        .collect();
                    self.recorder.replace_project(
                        bundle.session,
                        bundle.history,
                        media,
                        missing_media,
                    );
                    self.recorder.audio_pack = bundle.audio_pack;
                    self.recipient = Some(sender);
                    self.project_status = ProjectStatus::HandoffAccepted;
                    self.recorder.resync_tempo();
                    self.recorder.reconcile_all_playback();
                },
                Err(error) => {
                    self.project_status = ProjectStatus::Error(format!("accept: {error}"));
                },
            }
        } else {
            self.recorder.stop_all();
            self.retire_project_work();
            self.recorder.replace_project(
                received.bundle.session,
                received.bundle.history,
                received.media,
                BTreeSet::new(),
            );
            self.recorder.audio_pack = received.bundle.audio_pack;
            self.project_path = None;
            self.shared.stand_alone("untitled");
            self.recipient = Some(sender);
            self.project_status = ProjectStatus::HandoffAccepted;
            self.recorder.resync_tempo();
            self.recorder.reconcile_all_playback();
        }
    }
}

pub(super) fn fingerprint(key: &Ed25519PublicKey) -> String {
    key.to_bytes()
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

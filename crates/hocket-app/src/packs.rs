use super::*;

impl HocketApp {
    pub fn pack_action(&mut self, action: audio_pack_views::PackAction) {
        if let audio_pack_views::PackAction::ShowBar(bar) = action {
            self.pack_bar = bar;
            return;
        }
        if !self.services.packs {
            return;
        }
        if self.capture_busy() || self.is_project_io_active() {
            self.pack_notice =
                "Stop capture and wait for project work before editing a kit.".into();
            return;
        }
        if let Err(error) = self.try_pack_action(action) {
            self.pack_notice = error;
        }
    }
    fn try_pack_action(&mut self, action: audio_pack_views::PackAction) -> Result<(), String> {
        use audio_pack_views::PackAction;
        match action {
            PackAction::Bundled | PackAction::Import => {
                let source = if matches!(action, PackAction::Bundled) {
                    PackSource::Bundled
                } else {
                    PackSource::ChooseFolder
                };
                let before = self
                    .recorder
                    .audio_pack
                    .as_ref()
                    .map(audio_packs::PackSelection::revision);
                self.submit(Command::LoadPack { source, before });
                self.pack_notice = "Preparing kit files…".into();
            },
            PackAction::Clear => {
                self.recorder.audio_pack = None;
                self.pack_notice = "Kit draft cleared. Existing drum layers are retained.".into();
            },
            PackAction::Pattern { revision, id } => {
                let current = self
                    .recorder
                    .audio_pack
                    .as_ref()
                    .ok_or("Load a kit first.")?;
                if current.revision() != revision {
                    return Err("Kit changed. Retry the selection.".into());
                }
                self.recorder.audio_pack =
                    Some(current.select_pattern(&id).map_err(|e| e.to_string())?);
            },
            PackAction::Edit { revision, edit } => {
                self.recorder.audio_pack = Some(
                    self.recorder
                        .audio_pack
                        .as_ref()
                        .ok_or("Load a kit first.")?
                        .edit(&revision, edit)
                        .map_err(|e| e.to_string())?,
                );
                self.pack_notice =
                    "Kit draft updated. Add a loop to audition it through the recorder.".into();
            },
            PackAction::ExportMidi => {
                let selection = self
                    .recorder
                    .audio_pack
                    .as_ref()
                    .ok_or("Load a kit first.")?
                    .at_tempo(self.recorder.session.bpm)
                    .map_err(|e| e.to_string())?;
                self.submit(Command::ExportMidi { selection });
            },
            PackAction::ShowBar(_) => {},
            PackAction::AddLoop => {
                let selection = self
                    .recorder
                    .audio_pack
                    .as_ref()
                    .ok_or("Load a kit first.")?
                    .clone();
                let meter = self.recorder.session.time_signature;
                if selection.pattern().time_signature.numerator != meter.numerator
                    || selection.pattern().time_signature.denominator != meter.denominator
                {
                    return Err(
                        "Choose a kit pattern with the project's meter before adding a loop."
                            .into(),
                    );
                }
                let (held, loop_bars) = (
                    selection.pattern().bars(),
                    self.recorder.session.bars_per_phrase,
                );
                if !usize::from(loop_bars).is_multiple_of(held) {
                    return Err(format!(
                        "This pattern is {held} bars long and the project's loops are \
                         {loop_bars}; the pattern has to fit the loop a whole number of times."
                    ));
                }
                let index = self
                    .recorder
                    .armed_index()
                    .ok_or("Arm a track before adding a drum loop.")?;
                let track = self.recorder.session.tracks[index].id;
                let revision = selection.revision();
                self.submit(Command::RenderPack {
                    selection,
                    revision,
                    track,
                    bpm: self.recorder.session.bpm,
                    meter,
                    bars: self.recorder.session.bars_per_phrase,
                });
                self.pack_notice = "Rendering the current rhythm at project tempo…".into();
            },
        }
        Ok(())
    }

    pub(super) fn kit_loaded(
        &mut self,
        before: Option<String>,
        selection: audio_packs::PackSelection,
    ) {
        self.pack_notice = if before
            == self
                .recorder
                .audio_pack
                .as_ref()
                .map(audio_packs::PackSelection::revision)
        {
            self.recorder.audio_pack = Some(selection);
            "Kit draft loaded. Save retains it with the project.".into()
        } else {
            "The kit changed. The loaded draft was not applied.".into()
        };
        self.project_status = ProjectStatus::Idle;
    }

    pub(super) fn kit_rendered(
        &mut self,
        revision: String,
        track: hocket_model::TrackId,
        bpm: f32,
        meter: hocket_model::TimeSignature,
        bars: u8,
        samples: Vec<f32>,
    ) {
        let current = self
            .recorder
            .audio_pack
            .as_ref()
            .map(audio_packs::PackSelection::revision);
        self.pack_notice = if self.capture_busy()
            || current != Some(revision)
            || self.recorder.session.bpm != bpm
            || self.recorder.session.time_signature != meter
            || self.recorder.session.bars_per_phrase != bars
        {
            "Project rhythm or clock changed. The layer was not added.".into()
        } else {
            match self
                .recorder
                .append_imported_audio(track, &samples, 48_000, self.now_ms)
            {
                Ok(_) => "Drum layer added. Mute the layer to silence it.".into(),
                Err(error) => error,
            }
        };
        self.project_status = ProjectStatus::Idle;
    }
}

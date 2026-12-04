use super::*;

impl OutputRuntime {
    /// Recover the standalone graph on demand. An embedding application owns
    /// replacement of a hosted graph. Already completed takes survive failure,
    /// while new transport and capture require an explicit request.
    pub fn replacement_after_loss(
        &mut self,
        gain: f32,
        kit: Option<&SequencerPattern>,
    ) -> Result<Option<Self>, OutputError> {
        if self.mount.is_current() {
            return Ok(None);
        }
        if !self.owns_host {
            return Err(MountError::Stale.into());
        }
        self.collect_takes();
        let host = self.host().clone();
        let opened = host.sample_rate().is_none();
        if opened {
            host.reopen(RuntimeConfig {
                graph: graph_config(),
                ..Default::default()
            })
            .map_err(|e| err(e.to_string()))?;
        }
        let replacement = self.restore_output(&host, gain, kit);
        if opened && replacement.is_err() {
            host.close();
        }
        replacement.map(Some)
    }

    fn restore_output(
        &self,
        host: &AudioHost,
        gain: f32,
        kit: Option<&SequencerPattern>,
    ) -> Result<Self, OutputError> {
        let mut next = Self::build(host, true)?;
        let mut song = self.song();
        let bar_idx = song.cursor.bar_idx;
        song.playing = false;
        next.set_song(song)?;
        if bar_idx != 0 {
            next.queue(PendingChange::SeekTo { bar_idx })?;
        }
        if let Some(source) = &self.listening_source {
            next.install_listening(source.clone())?;
        }
        next.next_program_epoch = self.next_program_epoch;
        next.set_output_gain(gain)?;
        if let Some(pattern) = kit {
            next.set_pack_pattern_playing(pattern.clone(), false)?;
        }
        Ok(next)
    }

    pub fn output_is_current(&self) -> bool {
        self.mount.is_current()
    }
}

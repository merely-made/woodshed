use super::*;
use hocket_recorder::StemSource;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct Separation {
    pub ticket: Ticket,
    source: StemSource,
    fraction: f32,
    cancel: Arc<AtomicBool>,
    result: Option<Vec<(String, Vec<f32>, u32)>>,
}

impl Drop for Separation {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl HocketApp {
    pub fn stems_fraction(&self) -> Option<f32> {
        self.separation.as_ref().map(|s| s.fraction)
    }

    pub fn cancel_stems(&mut self) {
        if let Some(s) = self.separation.take() {
            self.outbox.retain(|r| r.ticket != s.ticket);
            self.project_status = ProjectStatus::StemNotice("stem separation cancelled".into());
        }
    }

    pub fn separate_stems(&mut self) {
        if !self.services.stems || self.separation.is_some() {
            return;
        }
        if let Err(e) = self.submit_stems() {
            self.project_status = ProjectStatus::Error(e);
        }
    }

    fn submit_stems(&mut self) -> Result<(), String> {
        if self.capture_busy() {
            return Err("stop recording before separating stems".into());
        }
        let track = self
            .recorder
            .armed_index()
            .ok_or("arm a track to separate stems")?;
        let source = self
            .recorder
            .newest_layer_source(self.recorder.session.tracks[track].id)
            .ok_or("the armed track has no available layer to separate")?;
        let media = self
            .recorder
            .session
            .phrases
            .get(&source.phrase)
            .and_then(|phrase| self.recorder.store.get(&phrase.media))
            .ok_or("the source layer's audio is missing")?;
        let cancel = Arc::new(AtomicBool::new(false));
        let command = Command::Separate {
            source,
            samples: media.samples.clone(),
            sample_rate: media.sample_rate,
            cancel: cancel.clone(),
        };
        let ticket = Ticket::issue(self);
        self.outbox.push(Request { ticket, command });
        self.separation = Some(Separation {
            ticket,
            source,
            cancel,
            fraction: 0.0,
            result: None,
        });
        Ok(())
    }

    pub(super) fn stem_reply(&mut self, update: Update) -> bool {
        let Some(job) = &mut self.separation else {
            return false;
        };
        if job.result.is_some() {
            return false;
        }
        match update {
            Update::StemProgress(value) if value.is_finite() => {
                job.fraction = value.clamp(0.0, 1.0)
            },
            Update::Cancelled => self.cancel_stems(),
            Update::Failed(reason) => {
                self.separation = None;
                self.project_status = ProjectStatus::Error(reason);
            },
            Update::Separated(stems) => job.result = Some(stems),
            _ => return false,
        }
        true
    }

    // A live handoff must reserve all voices before committing any layer.
    pub(super) fn finish_stems(&mut self, audio: &mut impl RecorderAudio) {
        let Some(stems) = self.separation.as_mut().and_then(|s| s.result.take()) else {
            return;
        };
        let job = self.separation.take().unwrap();
        if !job.ticket.belongs_to(self) {
            return;
        }
        let result = if audio.availability().sample_rate == 0 {
            self.recorder
                .append_stem_tracks(job.source, &stems, self.now_ms)
        } else if let Some(playback) = audio.stem_playback() {
            self.recorder
                .append_stem_tracks_with_audio(job.source, &stems, self.now_ms, playback)
        } else {
            Err("the host cannot switch to live stems".into())
        };
        self.project_status = match result {
            Ok(ids) => ProjectStatus::StemNotice(format!(
                "{} stem {} added. The source layer is muted.",
                ids.len(),
                if ids.len() == 1 { "track" } else { "tracks" }
            )),
            Err(reason) => ProjectStatus::Error(reason),
        }
    }
}

pub const TRANSPORT_MIN_BPM: f32 = 1.0;
pub const TRANSPORT_MAX_BPM: f32 = 400.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AudioStreamStatus {
    #[default]
    Unavailable,
    Unopened,
    Requested,
    AwaitingPermission,
    Admitted,
    Offline,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioAvailability {
    pub output: AudioStreamStatus,
    pub input: AudioStreamStatus,
    pub tuner_active: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TunerReading {
    pub note: String,
    pub octave: i32,
    pub cents: f64,
    pub in_tune: bool,
    pub level: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransportState {
    pub bpm: f32,
    pub playing: bool,
}

impl Default for TransportState {
    fn default() -> Self {
        Self {
            bpm: 120.0,
            playing: false,
        }
    }
}

impl TransportState {
    pub fn nudge_bpm(&mut self, delta: f32) {
        self.bpm = (self.bpm + delta).clamp(TRANSPORT_MIN_BPM, TRANSPORT_MAX_BPM);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_nudges_respect_shared_one_to_four_hundred_bpm_range() {
        let mut transport = TransportState::default();
        transport.bpm = 30.0;
        transport.nudge_bpm(-100.0);
        assert_eq!(transport.bpm, TRANSPORT_MIN_BPM);

        transport.bpm = 300.0;
        transport.nudge_bpm(100.0);
        assert_eq!(transport.bpm, TRANSPORT_MAX_BPM);

        transport.bpm = TRANSPORT_MIN_BPM;
        transport.nudge_bpm(-1.0);
        assert_eq!(transport.bpm, TRANSPORT_MIN_BPM);
        transport.bpm = TRANSPORT_MAX_BPM;
        transport.nudge_bpm(1.0);
        assert_eq!(transport.bpm, TRANSPORT_MAX_BPM);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CalibrationStatus {
    Idle,
    Running { clicks_fired: usize, total: usize },
    Success {
        latency_ms: f32,
        matched: usize,
        total: usize,
    },
    Insufficient { matched: usize, total: usize },
    Unavailable,
}

#[derive(Clone, Debug, Default)]
pub struct TunerState {
    pub enabled: bool,
    pub reading: Option<TunerReading>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecorderBacking {
    Set(crate::loop_plan::LoopPlan),
    Saved(crate::song::SongDoc),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecorderCommand {
    RecordCard(crate::loop_plan::LoopSegmentId),
    ClearCard(crate::loop_plan::LoopSegmentId),
    RecordSavedBar(crate::song::BarId),
    ClearSavedBar(crate::song::BarId),
    StopCapture {
        start_bar: usize,
        capture_epoch: u64,
    },
}
#[derive(Clone, Debug)]
pub struct RecorderRequest {
    pub session: std::sync::Arc<()>,
    pub backing: RecorderBacking,
    pub command: RecorderCommand,
}
impl PartialEq for RecorderRequest {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.session, &other.session)
            && self.backing == other.backing
            && self.command == other.command
    }
}
impl RecorderRequest {
    pub fn is_current(
        &self,
        session: &std::sync::Arc<()>,
        song: Option<&crate::song::SongDoc>,
        plan: Option<&crate::loop_plan::LoopPlan>,
    ) -> bool {
        std::sync::Arc::ptr_eq(&self.session, session)
            && match &self.backing {
                RecorderBacking::Set(expected) => plan == Some(expected) && song.is_none(),
                RecorderBacking::Saved(expected) => song == Some(expected) && plan.is_none(),
            }
    }
}

#[derive(Clone, Debug)]
pub struct CardPreviewRequest {
    pub session: std::sync::Arc<()>,
    pub owner: crate::working_sets::WorkingSetId,
    pub card_id: woodshedding::rehearsal::CardId,
    pub instruction: serde_json::Value,
    pub fallback_bpm_bits: u32,
    pub run_epoch: Option<u64>,
    pub preview: crate::card_timing::CardPreview,
}
impl PartialEq for CardPreviewRequest {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.session, &other.session)
            && self.owner == other.owner
            && self.card_id == other.card_id
            && self.instruction == other.instruction
            && self.fallback_bpm_bits == other.fallback_bpm_bits
            && self.run_epoch == other.run_epoch
            && self.preview == other.preview
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewObservation {
    pub subject_id: String,
    pub from_id: Option<String>,
    pub provenance: Option<crate::history::ObservationProvenance>,
}

#[derive(Clone, Debug)]
pub struct AuditionRequest {
    pub session: std::sync::Arc<()>,
    pub ticket: std::sync::Arc<()>,
    pub preview: crate::card_timing::CardPreview,
    pub observation: Option<PreviewObservation>,
}
impl PartialEq for AuditionRequest {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.session, &other.session)
            && std::sync::Arc::ptr_eq(&self.ticket, &other.ticket)
            && self.preview == other.preview
            && self.observation == other.observation
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AudioRequest {
    Audition(AuditionRequest),
    CardPreview(CardPreviewRequest),
    Recorder(RecorderRequest),
    SongRewind,
    CancelPreview,
    PreviewVoicing,
    PreviewPitches {
        pitches: Vec<f32>,
        duration_s: f32,
        strum_s: f32,
    },
    PreviewPhrase {
        before: Vec<f32>,
        after: Vec<f32>,
        chord_duration_s: f32,
        gap_s: f32,
        strum_s: f32,
    },
    PreviewNote(f32),
    CalibrationStart,
    CalibrationCancel,
    CalibrationAccept,
    SongRecordToggle,
    SongClearLoop,
    LoopRecordToggle(crate::loop_plan::LoopSegmentId),
    LoopClear(crate::loop_plan::LoopSegmentId),
    LoopPurgeTakes,
}

pub trait AudioBackend {
    fn set_metronome(&mut self, transport: TransportState);
    fn set_tuner_enabled(&mut self, enabled: bool);
    fn tuner_reading(&self) -> Option<TunerReading>;
    fn set_song(&mut self, doc: &crate::song::SongDoc);
    fn try_set_song(&mut self, doc: &crate::song::SongDoc) -> Result<(), String> {
        if self.loop_capture_busy() {
            return Err(
                "Stop recording / armed capture before updating the loaded backing.".into(),
            );
        }
        self.set_song(doc);
        Ok(())
    }
    fn set_loop_plan(&mut self, _plan: &crate::loop_plan::LoopPlan) -> Result<(), String> {
        Err("This host does not support Set backing playback.".into())
    }
    fn clear_loop_session(&mut self) {}
    fn loop_arm_record(&mut self, _id: crate::loop_plan::LoopSegmentId) -> Result<(), String> {
        Err("This host does not support Card recording.".into())
    }
    fn loop_clear(&mut self, _id: crate::loop_plan::LoopSegmentId) -> Result<(), String> {
        Err("This host does not support Card recording.".into())
    }
    fn loop_capture_busy(&self) -> bool {
        self.song_recording()
    }
    fn loop_stop_record(&mut self) {
        self.song_stop_record();
    }
    fn set_song_transport(&mut self, playing: bool);
    fn song_rewind(&mut self);
    fn song_bar(&self) -> Option<usize>;
    fn cancel_preview(&mut self) {}
    fn preview_pitches(&mut self, _pitches_hz: &[f32], _duration_secs: f32, _strum_ms: f32) {}
    fn preview_phrase(
        &mut self,
        _before_hz: &[f32],
        _after_hz: &[f32],
        _chord_duration_secs: f32,
        _gap_secs: f32,
        _strum_ms: f32,
    ) {
    }
    fn preview_note(&mut self, _freq_hz: f32, _duration_secs: f32) {}
    fn calibration_start(&mut self) {}
    fn calibration_poll(&mut self) -> CalibrationStatus {
        CalibrationStatus::Idle
    }
    fn calibration_cancel(&mut self) {}
    fn latency_ms(&self) -> Option<f32> {
        None
    }
    fn set_latency_ms(&mut self, _ms: Option<f32>) {}
    fn song_arm_record(&mut self, _bar_idx: usize) {}
    fn song_stop_record(&mut self) {}
    fn song_clear_loop(&mut self, _bar_idx: usize) {}
    fn song_set_record_replace(&mut self, _replace: bool) {}
    fn song_recording(&self) -> bool {
        false
    }
    fn song_loop_bars(&self) -> Vec<bool> {
        Vec::new()
    }
    fn error(&self) -> Option<&str>;
}

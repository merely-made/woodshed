//! Control-side custody of completed Set takes and their sealed companions.
//!
//! A companion is immutable and verified before the session can refer to it.
//! Session replacement is the commit point; failed publication retains both
//! the previous session and the live take. Unavailable references are retained
//! until an explicit Clear, rather than silently saving an empty capture bank.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use woodshed_audio::SampleBuffer;
use woodshed_core::audio::AudioBackend;
use woodshed_core::loop_capture::{
    LoopCaptureManifest, LoopCaptureRef, MAX_CAPTURE_FRAMES, TakeLinks, TakeTiming,
};
use woodshed_core::loop_plan::LoopSegmentId;
use woodshed_core::storage::SessionStore;
use woodshed_views::persona::PracticeSeal;
use woodshed_views::stage::UiState;

use crate::hosted_recorder::HostedRecorder;
use crate::shared::Shared;
use crate::storage::HostBackend;
use woodshed_playback::{CaptureSnapshot, CpalBackend};

mod codec_worker;
use codec_worker::{CodecWorker, PreparedTake};

/// Durable custody of completed Set takes. The hosted Hocket session owns
/// their audio; the Woodshed session holds the links. Legacy companion refs
/// migrate into the hosted session on the first sealed save after open.
#[derive(Default)]
pub struct CapturePersistence {
    /// Legacy refs not yet migrated; after a save only unavailable ones stay.
    manifest: LoopCaptureManifest,
    /// Committed hosted state, plus an accepted guitar loop while
    /// `guitar_dirty` is set.
    hosted: HostedRecorder,
    /// The links as last stored with the session.
    committed: TakeLinks,
    /// Live snapshots that match the committed hosted active takes.
    buffers: Vec<CaptureSnapshot>,
    /// Hydrated legacy takes awaiting migration.
    legacy_buffers: Vec<CaptureSnapshot>,
    /// Legacy refs whose companions could not be read.
    unavailable: Vec<LoopCaptureRef>,
    /// Cards whose active hosted take has no audio, until explicitly cleared.
    hosted_unavailable: Vec<LoopSegmentId>,
    blocked: Option<String>,
    last_attempt: Option<Instant>,
    cleared: bool,
    purge_requested: bool,
    guitar_dirty: bool,
    audio_absent: bool,
    worker: CodecWorker,
    awaiting_commit: bool,
}

fn same_take(a: &CaptureSnapshot, b: &CaptureSnapshot) -> bool {
    a.id == b.id
        && a.legacy_clock == b.legacy_clock
        && a.bpm == b.bpm
        && a.beats == b.beats
        && a.bars == b.bars
        && a.seconds == b.seconds
        && a.buffer.sample_rate_hz == b.buffer.sample_rate_hz
        && Arc::ptr_eq(&a.buffer.data, &b.buffer.data)
}

fn timing_of(take: &CaptureSnapshot) -> TakeTiming {
    TakeTiming {
        bpm: take.bpm,
        beats: take.beats,
        bars: take.bars,
        seconds: take.seconds,
        clock: take.clock_field(),
    }
}

/// The frame count the clock implies at `rate`, as the output runtime would
/// schedule it.
fn clock_frames(
    legacy_clock: bool,
    bpm: f32,
    beats: u8,
    bars: u8,
    seconds: Option<f64>,
    rate: u32,
) -> Result<u64, String> {
    woodshed_audio::Bar {
        legacy_clock,
        bpm,
        time_signature: woodshed_audio::TimeSignature::new(beats, 4),
        length: if seconds.is_some() { 1 } else { bars },
        duration_seconds: seconds,
        ..Default::default()
    }
    .checked_duration_frames(rate)
    .map_err(|error| error.to_string())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The Card's label for its Hocket track name.
fn card_label(ui: &UiState, id: LoopSegmentId) -> String {
    ui.working_sets
        .get(id.set, &ui.set)
        .and_then(|set| set.card(id.card))
        .map_or_else(
            || format!("Set {} Card {}", id.set.0, id.card.0),
            |card| card.label.clone(),
        )
}

impl CapturePersistence {
    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.worker.set_wake(wake);
    }

    /// Includes a finished codec result awaiting custody publication. Failed
    /// publication keeps live PCM and this reservation until retry or reset.
    pub fn is_busy(&self) -> bool {
        self.worker.is_busy() || self.awaiting_commit
    }
    pub fn preparation_busy(&self) -> bool {
        self.worker.is_busy()
    }

    fn unavailable_ids(&self) -> impl Iterator<Item = LoopSegmentId> + '_ {
        self.unavailable
            .iter()
            .map(|reference| reference.id)
            .chain(self.hosted_unavailable.iter().copied())
    }

    pub(crate) fn permit_export(
        &self,
        plan: Option<&woodshed_core::loop_plan::LoopPlan>,
    ) -> Result<(), String> {
        if let Some(error) = &self.blocked {
            if plan.is_some() {
                return Err(format!(
                    "Resolve the captured-loop catalog before exporting: {error}"
                ));
            }
        }
        if plan.is_some_and(|plan| self.unavailable_ids().any(|id| plan.index_of(id).is_some())) {
            return Err("A captured loop in this backing is unavailable or damaged. Restore it or explicitly Clear stored loop before exporting WAV.".into());
        }
        Ok(())
    }

    fn restore(
        storage: Option<&SessionStore<HostBackend>>,
        manifest: &LoopCaptureManifest,
        links: &TakeLinks,
        backend: &mut CpalBackend,
    ) -> Result<Self, String> {
        let mut state = Self {
            manifest: manifest.clone(),
            committed: links.clone(),
            ..Default::default()
        };
        let hosted = match storage {
            Some(store) => HostedRecorder::open(store.backend(), links.clone()),
            None if links.is_empty() => {
                HostedRecorder::open(muniment::MemoryBackend::new(), links.clone())
            },
            None => Err("Choose a persona to restore captured loops.".into()),
        };
        let hosted = hosted.and_then(|hosted| manifest.validate().map(|()| hosted));
        match hosted {
            Ok(hosted) => state.hosted = hosted,
            Err(error) => {
                state.blocked = Some(error);
                backend.restore_loop_captures(Vec::new())?;
                return Ok(state);
            },
        }
        let active: Vec<LoopSegmentId> = state.hosted.active_ids().collect();
        for id in active {
            let snapshot = state.hosted.active(id).and_then(|(samples, rate, timing)| {
                let legacy_clock = timing.clock.is_none() && timing.seconds.is_none();
                clock_frames(
                    legacy_clock,
                    timing.bpm,
                    timing.beats,
                    timing.bars,
                    timing.seconds,
                    rate,
                )
                .is_ok_and(|frames| frames == samples.len() as u64)
                .then(|| CaptureSnapshot {
                    legacy_clock,
                    id,
                    bpm: timing.bpm,
                    beats: timing.beats,
                    bars: timing.bars,
                    seconds: timing.seconds,
                    buffer: SampleBuffer::new(samples.to_vec(), rate),
                })
            });
            match snapshot {
                Some(snapshot) => state.buffers.push(snapshot),
                None => {
                    eprintln!(
                        "[woodshed] unavailable Card loop {id:?}: Hocket take is missing, damaged or off its clock"
                    );
                    state.hosted_unavailable.push(id);
                },
            }
        }
        for reference in &manifest.takes {
            if state.hosted.links().active_phrase(reference.id).is_some() {
                // Already linked in Hocket; the ref drops on the next save.
                continue;
            }
            let samples = storage
                .ok_or_else(|| "Choose a persona to restore captured loops.".to_string())
                .and_then(|store| {
                    store.try_read_capture(
                        manifest
                            .namespace
                            .as_deref()
                            .expect("validated capture namespace"),
                        reference,
                    )
                });
            match samples {
                Ok(samples)
                    if clock_frames(
                        reference.legacy_clock(),
                        reference.bpm,
                        reference.beats,
                        reference.bars,
                        reference.seconds,
                        reference.sample_rate,
                    )
                    .is_ok_and(|frames| frames == reference.frames as u64) =>
                {
                    state.legacy_buffers.push(CaptureSnapshot {
                        legacy_clock: reference.legacy_clock(),
                        id: reference.id,
                        bpm: reference.bpm,
                        beats: reference.beats,
                        bars: reference.bars,
                        seconds: reference.seconds,
                        buffer: SampleBuffer::new(samples, reference.sample_rate),
                    });
                },
                Err(error) => {
                    eprintln!(
                        "[woodshed] unavailable Card loop {:?}: {error}",
                        reference.id
                    );
                    state.unavailable.push(reference.clone());
                },
                Ok(_) => {
                    eprintln!(
                        "[woodshed] unavailable Card loop {:?}: PCM length differs from captured clock",
                        reference.id
                    );
                    state.unavailable.push(reference.clone());
                },
            }
        }
        let live = state
            .buffers
            .iter()
            .chain(&state.legacy_buffers)
            .cloned()
            .collect();
        backend.restore_loop_captures(live)?;
        Ok(state)
    }

    /// Without output, every take is retained as unavailable so a save
    /// cannot read the missing live buffers as Clears.
    fn restore_without_audio(
        storage: Option<&SessionStore<HostBackend>>,
        manifest: &LoopCaptureManifest,
        links: &TakeLinks,
    ) -> Self {
        let hosted = match storage {
            Some(store) => HostedRecorder::open(store.backend(), links.clone()),
            None if links.is_empty() => {
                HostedRecorder::open(muniment::MemoryBackend::new(), links.clone())
            },
            None => Err("Choose a persona to restore captured loops.".into()),
        };
        let mut state = Self {
            manifest: manifest.clone(),
            committed: links.clone(),
            unavailable: manifest.takes.clone(),
            blocked: manifest.validate().err(),
            audio_absent: true,
            ..Default::default()
        };
        match hosted {
            Ok(hosted) => {
                state.hosted_unavailable = hosted.active_ids().collect();
                state.hosted = hosted;
            },
            Err(error) => state.blocked = Some(error),
        }
        state
    }

    /// The person explicitly cleared the Card: drop an unavailable reference
    /// and let the next save deselect its hosted take.
    pub fn forget(&mut self, id: LoopSegmentId) {
        self.unavailable.retain(|reference| reference.id != id);
        self.hosted_unavailable.retain(|card| *card != id);
        self.legacy_buffers.retain(|take| take.id != id);
        self.cleared = true;
    }

    /// Drop cleared and replaced takes (and undo) on the next save.
    pub fn request_purge(&mut self) {
        self.purge_requested = true;
    }

    /// Takes the next Purge would drop.
    pub fn purgeable(&self) -> usize {
        self.hosted.purgeable()
    }

    /// Frames retained outside the hosted bundle, or live and not yet in it.
    fn pending_frames(&self, takes: &[CaptureSnapshot]) -> usize {
        let unavailable: usize = self
            .unavailable
            .iter()
            .map(|reference| reference.frames)
            .sum();
        let live: usize = takes
            .iter()
            .filter(|take| !self.buffers.iter().any(|old| same_take(old, take)))
            .map(|take| take.buffer.len())
            .sum();
        unavailable + live
    }

    pub fn permit_record(
        &self,
        plan: &woodshed_core::loop_plan::LoopPlan,
        rate: u32,
        takes: Vec<CaptureSnapshot>,
    ) -> Result<(), String> {
        if self.blocked.is_some() {
            return Err("Resolve the unavailable captured-loop catalog before recording.".into());
        }
        if self.unavailable_ids().any(|id| plan.index_of(id).is_some()) {
            return Err("Clear the unavailable captured Card loop before recording this Set. Its saved reference is retained.".into());
        }
        // A take can continue through every loaded segment, so reserve the
        // entire plan rather than just the Card where recording starts.
        let mut reserved = 0usize;
        for segment in &plan.segments {
            let frames = clock_frames(
                false,
                segment.bpm,
                segment.beats,
                segment.bars,
                segment.seconds,
                rate,
            )?;
            let frames = usize::try_from(frames)
                .ok()
                .filter(|frames| *frames > 0 && *frames <= MAX_CAPTURE_FRAMES)
                .ok_or_else(|| "Clear retained Card loops before recording this Set: Loop PCM frame count is empty or exceeds its bounded budget.".to_string())?;
            reserved = reserved.saturating_add(frames);
        }
        let held = self
            .hosted
            .held_frames()
            .saturating_add(self.pending_frames(&takes))
            // Unavailable legacy references are retained until cleared, so
            // they keep their share of the budget.
            .saturating_add(
                self.unavailable
                    .iter()
                    .map(|take| take.frames)
                    .sum::<usize>(),
            );
        if held.saturating_add(reserved) > MAX_CAPTURE_FRAMES {
            return Err("Stored takes have reached their size limit. Use Purge unused takes to drop cleared and replaced takes, then record again.".into());
        }
        Ok(())
    }

    fn notice(&self) -> Option<String> {
        if let Some(error) = &self.blocked {
            return Some(format!(
                "Captured-loop references cannot be opened: {error} The saved session is retained."
            ));
        }
        let stored = self.hosted.links().active.len() + self.manifest.takes.len();
        if self.audio_absent && stored > 0 {
            return Some("Captured Card loops are retained; audio output is unavailable.".into());
        }
        let unavailable = self.unavailable.len() + self.hosted_unavailable.len();
        if unavailable > 0 {
            return Some(format!(
                "{unavailable} captured Card loop(s) are unavailable or damaged. Their saved references are retained. Use Clear stored loop to remove a reference.",
            ));
        }
        (stored > 0).then(|| format!("Card loops saved: {stored}"))
    }

    fn new_takes(&self, takes: &[CaptureSnapshot]) -> Vec<CaptureSnapshot> {
        takes
            .iter()
            .filter(|take| !self.buffers.iter().any(|old| same_take(old, take)))
            .cloned()
            .collect()
    }

    /// Active hosted Cards whose live take is gone: cleared since the last save.
    fn clears(&self, takes: &[CaptureSnapshot]) -> Vec<LoopSegmentId> {
        self.hosted
            .active_ids()
            .filter(|id| {
                !takes.iter().any(|take| take.id == *id) && !self.hosted_unavailable.contains(id)
            })
            .collect()
    }

    fn changed(&self, takes: &[CaptureSnapshot]) -> bool {
        self.cleared
            || self.purge_requested
            || self.guitar_dirty
            || !self.legacy_buffers.is_empty()
            || !self.new_takes(takes).is_empty()
            || !self.clears(takes).is_empty()
    }

    fn retry_ready(&self) -> bool {
        self.last_attempt
            .is_none_or(|last| last.elapsed() >= Duration::from_secs(1))
    }

    fn durable(&self, takes: &[CaptureSnapshot]) -> bool {
        !takes.is_empty()
            || !self.manifest.is_empty()
            || !self.hosted.links().is_empty()
            || self.guitar_dirty
    }

    fn admit(&self, sealed: bool, takes: &[CaptureSnapshot]) -> Result<(), String> {
        if let Some(error) = &self.blocked {
            return Err(format!("{error} The saved session is retained."));
        }
        if self.durable(takes) && !sealed {
            return Err("Choose an unlocked persona to save captured loops. Live takes remain available in this session.".into());
        }
        if self
            .unavailable_ids()
            .any(|id| takes.iter().any(|take| take.id == id))
        {
            return Err(
                "Clear the unavailable Card loop before replacing its saved reference.".into(),
            );
        }
        let mut cards = std::collections::BTreeSet::new();
        if !takes.iter().all(|take| cards.insert(take.id)) {
            return Err("Loop capture repeats a Set/Card identity.".into());
        }
        // Frame admission must finish before any worker request.
        if !self.purge_requested
            && self
                .hosted
                .held_frames()
                .saturating_add(self.pending_frames(takes))
                > MAX_CAPTURE_FRAMES
        {
            return Err("Stored takes have reached their size limit. Use Purge unused takes to drop cleared and replaced takes. Live takes remain available in this session.".into());
        }
        Ok(())
    }

    fn persist_async(
        &mut self,
        storage: &SessionStore<HostBackend>,
        sealed: bool,
        takes: Vec<CaptureSnapshot>,
        ui: &mut UiState,
    ) -> Result<(), String> {
        // New or replaced live PCM must remain available until its hosted take
        // and the current session links are confirmed together.
        let required = self.new_takes(&takes);
        // A legacy take still has its verified companion, so a failed
        // migration need not hold close; only new live audio does.
        self.awaiting_commit = self.guitar_dirty
            || required.iter().any(|take| {
                !self
                    .legacy_buffers
                    .iter()
                    .any(|legacy| same_take(legacy, take))
            });
        if let Err(error) = self.admit(sealed, &takes) {
            // Drain a finished preparation even if the custody seal changed;
            // keep its cached bytes, but never publish under the rejected seal.
            let _ = self.worker.prepare(&ui.audio_session, &takes, Vec::new());
            self.last_attempt = Some(Instant::now());
            return Err(error);
        }
        // Temporarily separate the lane/cache from the transaction borrow. A
        // default lane starts no thread, and the original is always restored.
        let mut worker = std::mem::take(&mut self.worker);
        let prepared = worker.prepare(&ui.audio_session, &takes, required);
        let result = match prepared {
            Ok(true) => {
                let result = self.persist_prepared(storage, sealed, takes, ui, worker.prepared());
                if result.is_ok() {
                    worker.clear_prepared();
                }
                result
            },
            Ok(false) => {
                // Ordinary edits remain durable while the committed links are
                // the only fully verified set of references.
                let mut session = ui.to_persisted();
                session.loop_captures = self.manifest.clone();
                session.recorder_links = self.committed_links();
                session.into_local_checkpoint().and_then(|json| {
                    storage.try_save(&json).map_err(|error| error.to_string())
                }).map(|()| {
                    ui.loop_capture_notice = Some("Preparing captured Card loops for storage. Live takes remain available.".into());
                })
            },
            Err(error) => Err(error),
        };
        self.worker = worker;
        if result.is_err() {
            self.last_attempt = Some(Instant::now());
        }
        result
    }

    /// The links as last committed: an uncommitted guitar loop is not yet
    /// in storage, so the session must not name it.
    fn committed_links(&self) -> TakeLinks {
        self.committed.clone()
    }

    // Exact CPU/fixture helper: production always uses the bounded worker.
    #[cfg(test)]
    fn persist(
        &mut self,
        storage: &SessionStore<HostBackend>,
        sealed: bool,
        takes: Vec<CaptureSnapshot>,
        ui: &mut UiState,
    ) -> Result<(), String> {
        self.admit(sealed, &takes)?;
        let prepared = self
            .new_takes(&takes)
            .into_iter()
            .map(|take| {
                let (media, bytes) = hocket_project::project_store::encode_media_buffer(
                    &take.buffer.data,
                    take.buffer.sample_rate_hz,
                )
                .map_err(|error| error.to_string())?;
                Ok(PreparedTake {
                    take,
                    media,
                    encoded: Arc::new(bytes),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        self.persist_prepared(storage, sealed, takes, ui, &prepared)
    }

    fn persist_prepared(
        &mut self,
        storage: &SessionStore<HostBackend>,
        sealed: bool,
        takes: Vec<CaptureSnapshot>,
        ui: &mut UiState,
        prepared: &[PreparedTake],
    ) -> Result<(), String> {
        self.last_attempt = Some(Instant::now());
        self.admit(sealed, &takes)?;
        let new_takes = self.new_takes(&takes);
        let clears = self.clears(&takes);
        let mut pre_encoded = BTreeMap::new();
        for take in &new_takes {
            let encoded = prepared
                .iter()
                .find(|prepared| same_take(&prepared.take, take))
                .ok_or("Captured-loop codec preparation is not current.")?;
            if encoded.media
                != hocket_project::media::hash_buffer(&take.buffer.data, take.buffer.sample_rate_hz)
            {
                return Err("Captured-loop codec preparation does not match its take.".into());
            }
            pre_encoded.insert(encoded.media, encoded.encoded.as_ref().clone());
        }
        let hosted_changed = !new_takes.is_empty()
            || !clears.is_empty()
            || self.purge_requested
            || self.guitar_dirty;
        let checkpoint = self.hosted.checkpoint();
        let result = (|| {
            let now = now_ms();
            for id in &clears {
                self.hosted.clear(*id, now);
            }
            if self.purge_requested {
                self.hosted.purge(now);
            }
            for take in &new_takes {
                self.hosted.accept_take(
                    take.id,
                    &card_label(ui, take.id),
                    &take.buffer.data,
                    take.buffer.sample_rate_hz,
                    timing_of(take),
                    now,
                )?;
            }
            // Only refs that could not be read stay legacy; the rest migrated
            // above or were cleared.
            let mut manifest = LoopCaptureManifest {
                takes: self.unavailable.clone(),
                ..self.manifest.clone()
            };
            if manifest.takes.is_empty() {
                manifest = LoopCaptureManifest::default();
            }
            manifest.validate_retained()?;
            let mut session = ui.to_persisted();
            session.loop_captures = manifest.clone();
            session.recorder_links = self.hosted.links().clone();
            let json = session.into_local_checkpoint()?;
            if hosted_changed {
                let ops = self.hosted.plan_commit(storage.backend(), &pre_encoded)?;
                storage.try_save_batch(&json, ops)
            } else {
                // Hocket's bundle is unchanged; only the session moves.
                storage.try_save(&json)
            }
            .map_err(|error| error.to_string())?;
            Ok::<_, String>(manifest)
        })();
        let manifest = match result {
            Ok(manifest) => manifest,
            Err(error) => {
                self.hosted.rollback(checkpoint);
                return Err(error);
            },
        };
        self.manifest = manifest.clone();
        self.buffers = takes;
        self.legacy_buffers.clear();
        self.cleared = false;
        self.purge_requested = false;
        self.guitar_dirty = false;
        self.awaiting_commit = false;
        self.worker.clear_prepared();
        ui.loop_captures = manifest;
        self.committed = self.hosted.links().clone();
        ui.recorder_links = self.committed.clone();
        ui.loop_capture_notice = self.notice();
        Ok(())
    }

    /// Export the hosted takes, including an unsaved guitar loop, as a
    /// standalone `.hock` file.
    pub(crate) fn export_hock(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(error) = &self.blocked {
            return Err(format!("{error} The saved session is retained."));
        }
        self.hosted.export_hock(path)
    }

    /// Hydrated legacy takes still wait to move into Hocket.
    #[cfg(test)]
    fn needs_migration(&self) -> bool {
        !self.legacy_buffers.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn hosted(&self) -> &HostedRecorder {
        &self.hosted
    }

    #[cfg(test)]
    pub(crate) fn has_unsaved_guitar_loop(&self) -> bool {
        self.guitar_dirty
    }

    /// Land a loop copied off the guitar on the hosted Guitar loop track. It
    /// is stored with the next save, under the same seal as Card takes.
    pub fn accept_guitar_loop(
        &mut self,
        fetched: &ringdown_session::FetchedLoop,
    ) -> Result<crate::guitar_loop::Imported, String> {
        if let Some(error) = &self.blocked {
            return Err(format!("{error} The saved session is retained."));
        }
        let imported = crate::guitar_loop::import(&mut self.hosted, fetched, now_ms())?;
        self.guitar_dirty = true;
        Ok(imported)
    }
}

/// Reset before hydrating incoming session-local ids. Backpressure keeps the
/// incoming session unadmitted until the reset and restoration can finish.
pub fn begin_session(shared: &mut Shared, ui: &UiState) -> Result<Option<Option<String>>, String> {
    if shared
        .last_audio_session
        .as_ref()
        .is_some_and(|last| Arc::ptr_eq(last, &ui.audio_session))
        && !(shared.capture_persistence.audio_absent && shared.backend.is_some())
    {
        return Ok(None);
    }
    let mut state = if let Some(backend) = shared.backend.as_mut() {
        backend.clear_loop_session();
        CapturePersistence::restore(
            shared.storage.as_ref(),
            &ui.loop_captures,
            &ui.recorder_links,
            backend,
        )?
    } else {
        CapturePersistence::restore_without_audio(
            shared.storage.as_ref(),
            &ui.loop_captures,
            &ui.recorder_links,
        )
    };
    let notice = state.notice();
    state.worker = std::mem::take(&mut shared.capture_persistence.worker);
    state.worker.cancel_epoch();
    shared.capture_persistence = state;
    shared.last_song = None;
    shared.last_loop_plan = None;
    shared.last_audio_session = Some(ui.audio_session.clone());
    Ok(Some(notice))
}

pub fn session_current(shared: &Shared, ui: &UiState) -> bool {
    shared
        .last_audio_session
        .as_ref()
        .is_some_and(|last| Arc::ptr_eq(last, &ui.audio_session))
        && !(shared.capture_persistence.audio_absent && shared.backend.is_some())
}

pub fn pending(shared: &Shared, ui: &UiState) -> bool {
    shared
        .last_audio_session
        .as_ref()
        .is_some_and(|last| Arc::ptr_eq(last, &ui.audio_session))
        && (shared.capture_persistence.worker.completion_ready()
            || (!shared.capture_persistence.worker.is_busy()
                && shared.capture_persistence.retry_ready()
                && shared.backend.as_ref().is_some_and(|backend| {
                    shared
                        .capture_persistence
                        .changed(&backend.capture_snapshot())
                })))
}

/// Used by dispatch, and by completion service without another user action.
pub fn persist(shared: &mut Shared, ui: &mut UiState) {
    if ui.practice_discard_close {
        return;
    }
    if shared
        .last_audio_session
        .as_ref()
        .is_none_or(|last| !Arc::ptr_eq(last, &ui.audio_session))
    {
        return;
    }
    let Some(storage) = shared.storage.as_ref() else {
        return;
    };
    let takes = shared.backend.as_ref().map_or_else(
        || shared.capture_persistence.buffers.clone(),
        CpalBackend::capture_snapshot,
    );
    ui.loop_retained_ids = takes.iter().map(|take| take.id).collect();
    let sealed = matches!(shared.seal, Some(PracticeSeal::Sealed { .. }));
    if let Err(error) = shared
        .capture_persistence
        .persist_async(storage, sealed, takes, ui)
    {
        storage.session_unconfirmed(error.clone());
        ui.loop_capture_notice = Some(format!(
            "Practice save is unconfirmed: {error} Live changes remain available."
        ));
    }
    ui.loop_purgeable = shared.capture_persistence.purgeable();
    crate::session::refresh_save_status(storage, ui);
}

/// Facts used by every host transition that can retire outgoing practice.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Preservation {
    Ready,
    Preparing,
    Blocked(String),
}

/// Preserve the outgoing owner before a caller opens incoming custody or exits.
/// Explicit discard belongs to the caller; it must bypass this write path.
pub(crate) fn preserve_request(shared: &mut Shared, ui: &mut UiState) -> Preservation {
    if shared.storage.is_none() {
        return Preservation::Blocked("This practice has no writable store. Cancel to keep working, or explicitly discard the outgoing changes.".into());
    }
    if !session_current(shared, ui) {
        return Preservation::Blocked(
            "Wait for this practice session to finish restoring, then retry saving.".into(),
        );
    }
    if ui.arrangement_drafts_dirty() {
        return Preservation::Blocked(
            "Save arrangement drafts before switching, or explicitly discard the outgoing changes."
                .into(),
        );
    }
    if shared
        .backend
        .as_ref()
        .is_some_and(AudioBackend::loop_capture_busy)
    {
        return Preservation::Blocked("Stop recording or armed capture before leaving this practice, or explicitly discard the outgoing changes.".into());
    }
    persist(shared, ui);
    if let Some(storage) = shared.storage.as_ref() {
        match ui.app_settings.clone().into_local_checkpoint() {
            Ok(json) => storage.save_settings(&json),
            Err(error) => {
                storage.session_unconfirmed(format!("Settings could not be encoded: {error}"))
            },
        }
        crate::session::refresh_save_status(storage, ui);
    }
    if shared.capture_persistence.preparation_busy() {
        return Preservation::Preparing;
    }
    if !ui.practice_saved || ui.practice_save_notice.is_some() {
        return Preservation::Blocked(ui.practice_save_notice.clone().unwrap_or_else(||
            "This practice session has not been saved. Choose an unlocked persona to retain it, or explicitly discard it before leaving.".into()));
    }
    Preservation::Ready
}

/// Native close uses the same preservation result as persona replacement.
pub fn close_request(shared: &mut Shared, ui: &mut UiState) -> bool {
    if ui.practice_discard_close {
        ui.practice_close_pending = false;
        return false;
    }
    match preserve_request(shared, ui) {
        Preservation::Ready => {
            ui.practice_close_pending = false;
            false
        },
        Preservation::Preparing => true,
        Preservation::Blocked(reason) => {
            ui.practice_close_pending = true;
            ui.practice_save_notice = Some(reason);
            true
        },
    }
}

pub fn persist_if_changed(shared: &mut Shared, ui: &mut UiState) {
    if pending(shared, ui) {
        persist(shared, ui);
    }
}

#[cfg(test)]
mod recorder_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use muniment::backend::WriteOp;
    use muniment::{Backend, MemoryBackend, StoreError};
    use woodshed_core::loop_capture::{CAPTURE_VERSION, LoopCaptureCodec};
    use woodshed_core::sealed_backend::SealedBackend;
    use woodshedding::rehearsal::Hold;

    #[test]
    fn capture_native_scenarios_parse_with_shared_driver() {
        for scenario in [
            include_str!("../../../scenarios/mere_take_seed.scn"),
            include_str!("../../../scenarios/mere_folds.scn"),
            include_str!("../../../scenarios/mere_folds_reopen.scn"),
            include_str!("../../../scenarios/mere_take_reopen.scn"),
            include_str!("../../../scenarios/set_capture_seed.scn"),
            include_str!("../../../scenarios/set_capture_reopen.scn"),
            include_str!("../../../scenarios/set_capture_cleared_reopen.scn"),
            include_str!("../../../scenarios/set_capture_missing_reopen.scn"),
        ] {
            taproot::Scenario::parse(scenario).unwrap();
        }
    }

    fn fixture() -> (UiState, CaptureSnapshot) {
        let mut ui = UiState::new();
        ui.stage.set_lens(woodshed_core::Lens::Chords);
        ui.stage_current(None);
        ui.stage_current(None);
        for card in &mut ui.set.cards {
            card.timing.hold = Hold::Bars(1);
        }
        ui.looper.beats = 1;
        ui.loop_working_set(ui.working_sets.active_id);
        let plan = ui.requested_loop_plan().unwrap();
        let segment = &plan.segments[0];
        let frames = (segment.duration_secs() * 48_000.0) as usize;
        let samples = (0..frames)
            .map(|frame| match frame % 4 {
                0 => 0.125,
                1 => -0.25,
                2 => -0.0,
                _ => 0.5,
            })
            .collect();
        let take = CaptureSnapshot {
            legacy_clock: false,
            id: segment.id,
            bpm: segment.bpm,
            beats: segment.beats,
            bars: segment.bars,
            seconds: None,
            buffer: SampleBuffer::new(samples, 48_000),
        };
        (ui, take)
    }

    const LEGACY_NAMESPACE: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn v3_bars_and_unavailable_old_reference_survive_v4_seconds_restore_and_republication() {
        let inner = MemoryBackend::default();
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(SealedBackend::new(inner.clone(), [79; 32])));
        let (mut ui, mut bars) = fixture();
        let mut backend = CpalBackend::offline_for_test();
        let rate = backend.output_sample_rate().unwrap();
        ui.looper.beats = 5;
        ui.set.cards[0].timing.bpm = Some(113.5);
        ui.set.cards[0].timing.hold = Hold::Bars(2);
        ui.set.cards[1].timing.bpm = Some(137.0);
        ui.set.cards[1].timing.hold = Hold::Seconds(0.50013);
        ui.loop_working_set(ui.working_sets.active_id);
        let plan = ui.requested_loop_plan().unwrap();
        bars.bpm = 113.5;
        bars.beats = 5;
        bars.bars = 2;
        bars.seconds = None;
        bars.legacy_clock = false;
        let frames = woodshed_audio::Bar {
            bpm: bars.bpm,
            time_signature: woodshed_audio::TimeSignature::new(bars.beats, 4),
            length: bars.bars,
            ..Default::default()
        }
        .checked_duration_frames(rate)
        .unwrap() as usize;
        let bar_samples: Vec<_> = (0..frames)
            .map(|i| [0.125, -0.0, -0.25, 0.5][i % 4])
            .collect();
        bars.buffer = SampleBuffer::new(bar_samples.clone(), rate);
        let (codec, digest, frames) = storage
            .try_write_capture_compressed(LEGACY_NAMESPACE, rate, &bar_samples)
            .unwrap();
        let bars_reference = LoopCaptureRef {
            id: bars.id,
            bpm: bars.bpm,
            beats: bars.beats,
            bars: bars.bars,
            seconds: None,
            sample_rate: rate,
            frames,
            codec,
            digest,
            clock: Some(woodshed_core::loop_capture::PER_BEAT_CLOCK.into()),
        };
        let missing = LoopCaptureRef {
            id: LoopSegmentId {
                set: woodshed_core::working_sets::WorkingSetId(9),
                card: woodshedding::rehearsal::CardId(91),
            },
            bpm: 137.0,
            beats: 7,
            bars: 3,
            seconds: None,
            sample_rate: 1_000,
            frames: woodshed_audio::Bar {
                legacy_clock: true,
                bpm: 137.0,
                time_signature: woodshed_audio::TimeSignature::new(7, 4),
                length: 3,
                ..Default::default()
            }
            .checked_duration_frames(1_000)
            .unwrap() as usize,
            codec: LoopCaptureCodec::LegacyRawF32V1,
            digest: "f".repeat(64),
            clock: None,
        };
        let v3 = LoopCaptureManifest {
            version: 3,
            namespace: Some(LEGACY_NAMESPACE.into()),
            takes: vec![bars_reference.clone(), missing.clone()],
        };
        v3.validate().unwrap();
        ui.loop_captures = v3.clone();
        storage
            .try_save(&serde_json::to_string(&ui.to_persisted()).unwrap())
            .unwrap();
        let bars_key =
            woodshed_core::loop_capture::pcm_key(LEGACY_NAMESPACE, &bars_reference.digest).unwrap();
        let bars_blob = ready(inner.get(&bars_key)).unwrap().unwrap();
        let missing_key =
            woodshed_core::loop_capture::pcm_key(LEGACY_NAMESPACE, &missing.digest).unwrap();
        assert!(ready(inner.get(&missing_key)).unwrap().is_none());
        let mut state =
            CapturePersistence::restore(Some(&storage), &v3, &TakeLinks::default(), &mut backend)
                .unwrap();
        assert_eq!(state.unavailable, vec![missing.clone()]);
        assert!(state.needs_migration());
        let mut takes = backend.capture_snapshot();
        assert_eq!(takes.len(), 1);
        assert_eq!(bits(&takes[0].buffer.data), bits(&bar_samples));
        let seconds = plan.segments[1].seconds.unwrap();
        let seconds_frames = woodshed_audio::Bar {
            duration_seconds: Some(seconds),
            length: 1,
            ..Default::default()
        }
        .checked_duration_frames(rate)
        .unwrap() as usize;
        let seconds_samples: Vec<_> = (0..seconds_frames)
            .map(|i| [-0.0, 0.0625, -0.125][i % 3])
            .collect();
        takes.push(CaptureSnapshot {
            id: plan.segments[1].id,
            bpm: plan.segments[1].bpm,
            beats: plan.segments[1].beats,
            bars: 0,
            seconds: Some(seconds),
            legacy_clock: false,
            buffer: SampleBuffer::new(seconds_samples.clone(), rate),
        });
        state.persist(&storage, true, takes, &mut ui).unwrap();
        // The readable legacy take moved into Hocket with its clock; only the
        // unreadable reference stays legacy, and its companion is untouched.
        assert!(!state.needs_migration());
        assert_eq!(ui.loop_captures.takes, vec![missing.clone()]);
        assert_eq!(
            ui.loop_captures.namespace.as_deref(),
            Some(LEGACY_NAMESPACE)
        );
        let links = ui.recorder_links.clone();
        assert_eq!((links.links.len(), links.active.len()), (2, 2));
        let bars_link = links.link(links.active_phrase(bars.id).unwrap()).unwrap();
        assert_eq!(bars_link.timing, TakeTiming::of_ref(&bars_reference));
        let seconds_link = links
            .link(links.active_phrase(plan.segments[1].id).unwrap())
            .unwrap();
        assert_eq!(seconds_link.timing.seconds, Some(seconds));
        assert_eq!(
            seconds_link.timing.clock.as_deref(),
            Some(woodshed_core::loop_capture::SECONDS_CLOCK)
        );
        // Migrated companions are left in place for one release.
        assert_eq!(ready(inner.get(&bars_key)).unwrap().unwrap(), bars_blob);
        assert!(ready(inner.get(&missing_key)).unwrap().is_none());
        let reopened = woodshed_core::storage::decode_session(&storage.load().unwrap())
            .unwrap()
            .session;
        assert_eq!(reopened.recorder_links, links);
        assert_eq!(reopened.loop_captures.takes, vec![missing.clone()]);
        let mut fresh = CpalBackend::offline_for_test();
        let mut restored = CapturePersistence::restore(
            Some(&storage),
            &reopened.loop_captures,
            &reopened.recorder_links,
            &mut fresh,
        )
        .unwrap();
        assert_eq!(restored.unavailable, vec![missing.clone()]);
        assert!(
            !restored.needs_migration(),
            "a second open does no further work"
        );
        let hydrated = fresh.capture_snapshot();
        assert_eq!(hydrated.len(), 2);
        assert!(!restored.changed(&hydrated));
        for (id, expected) in [
            (bars.id, &bar_samples),
            (plan.segments[1].id, &seconds_samples),
        ] {
            assert_eq!(
                bits(
                    &hydrated
                        .iter()
                        .find(|take| take.id == id)
                        .unwrap()
                        .buffer
                        .data
                ),
                bits(expected)
            );
        }
        fresh.set_loop_plan(&plan).unwrap();
        let mut reordered = plan.clone();
        reordered.segments.swap(0, 1);
        fresh.set_loop_plan(&reordered).unwrap();
        restored
            .persist(&storage, true, fresh.capture_snapshot(), &mut ui)
            .unwrap();
        assert_eq!(ui.recorder_links, links, "reordering adds no takes");
        assert_eq!(ui.loop_captures.takes, vec![missing]);
    }

    #[test]
    fn sealed_seconds_capture_reopens_exactly_and_reuses_encoded_bytes_until_clear() {
        let inner = MemoryBackend::default();
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(SealedBackend::new(inner.clone(), [73; 32])));
        let (mut ui, mut take) = fixture();
        let seconds = f64::from(0.50013_f32);
        let rate = 44_100;
        ui.set.cards[0].timing.hold = Hold::Seconds(seconds as f32);
        ui.set.cards[0].timing.bpm = Some(take.bpm);
        ui.loop_working_set(ui.working_sets.active_id);
        take.bars = 0;
        take.seconds = Some(seconds);
        let frames = (seconds * f64::from(rate)).round() as usize;
        let samples: Vec<_> = (0..frames)
            .map(|i| [0.125, -0.0, -0.25, 0.5][i % 4])
            .collect();
        take.buffer = SampleBuffer::new(samples.clone(), rate);
        let mut state = CapturePersistence::default();
        state
            .persist(&storage, true, vec![take.clone()], &mut ui)
            .unwrap();
        assert!(ui.loop_captures.is_empty());
        let links = ui.recorder_links.clone();
        let phrase = links.active_phrase(take.id).unwrap();
        let link = links.link(phrase).unwrap().clone();
        assert_eq!(link.timing.seconds, Some(seconds));
        assert_eq!(link.timing.bars, 0);
        assert_eq!(
            link.timing.clock.as_deref(),
            Some(woodshed_core::loop_capture::SECONDS_CLOCK)
        );
        let prefix = crate::hosted_recorder::session_prefix(links.session);
        let media_keys = || {
            let mut keys = ready(inner.list(&format!("{prefix}media/"))).unwrap();
            keys.sort();
            keys
        };
        let stored = media_keys();
        assert_eq!(stored.len(), 1);
        let original_blob = ready(inner.get(&stored[0])).unwrap().unwrap();
        let reopened = woodshed_core::storage::decode_session(&storage.load().unwrap())
            .unwrap()
            .session;
        assert_eq!(reopened.recorder_links, links);
        let mut backend = CpalBackend::offline_for_test();
        let mut restored = CapturePersistence::restore(
            Some(&storage),
            &reopened.loop_captures,
            &reopened.recorder_links,
            &mut backend,
        )
        .unwrap();
        assert!(restored.unavailable.is_empty() && restored.hosted_unavailable.is_empty());
        let takes = backend.capture_snapshot();
        assert_eq!(takes[0].seconds, Some(seconds));
        assert_eq!(bits(&takes[0].buffer.data), bits(&samples));
        assert!(!restored.changed(&takes));
        assert!(
            restored.new_takes(&takes).is_empty(),
            "restoration must not re-encode existing PCM"
        );
        let mut relabeled = takes[0].clone();
        relabeled.seconds = Some(seconds + 0.25);
        assert!(!same_take(&takes[0], &relabeled));
        // Reordering authorship never rewrites the capture clock or media.
        ui.set.cards.swap(0, 1);
        restored.persist(&storage, true, takes, &mut ui).unwrap();
        assert_eq!(ui.recorder_links, links);
        assert_eq!(
            ready(inner.get(&stored[0])).unwrap().unwrap(),
            original_blob
        );
        restored.forget(take.id);
        backend.clear_stored_capture(take.id).unwrap();
        restored
            .persist(&storage, true, backend.capture_snapshot(), &mut ui)
            .unwrap();
        // Clear silences the Card; Hocket keeps the phrase and its audio.
        assert!(ui.recorder_links.active.is_empty());
        assert_eq!(ui.recorder_links.links, vec![link]);
        let after_clear = woodshed_core::storage::decode_session(&storage.load().unwrap())
            .unwrap()
            .session;
        assert!(after_clear.recorder_links.active.is_empty());
        assert_eq!(media_keys(), stored, "Clear keeps the audio until Purge");
        let track = restored.hosted().bundle().session.tracks[0].clone();
        assert_eq!(track.playback_mode.active_layer(), None);
        assert_eq!(track.layers.len(), 1);
    }

    #[test]
    fn seconds_capture_quota_and_unavailable_recovery_keep_the_absolute_clock() {
        let (mut ui, mut take) = fixture();
        ui.set.cards[0].timing.hold = Hold::Seconds(0.50013);
        ui.loop_working_set(ui.working_sets.active_id);
        let plan = ui.requested_loop_plan().unwrap();
        let seconds = plan.segments[0].seconds.unwrap();
        take.seconds = Some(seconds);
        take.bars = 0;
        take.buffer = SampleBuffer::new(vec![0.25; (seconds * 1_000.0).round() as usize], 1_000);
        let state = CapturePersistence::default();
        state
            .permit_record(&plan, 1_000, vec![take.clone()])
            .unwrap();
        let mut oversized = plan.clone();
        oversized.segments[0].seconds =
            Some(woodshed_core::loop_capture::MAX_CAPTURE_FRAMES as f64 / 1_000.0 + 1.0);
        assert!(
            state
                .permit_record(&oversized, 1_000, vec![take.clone()])
                .is_err()
        );
        let reference = LoopCaptureRef {
            id: take.id,
            bpm: take.bpm,
            beats: take.beats,
            bars: 0,
            seconds: Some(seconds),
            sample_rate: 1_000,
            frames: take.buffer.len(),
            clock: take.clock_field(),
            codec: LoopCaptureCodec::RawF32V1,
            digest: "0".repeat(64),
        };
        let manifest = LoopCaptureManifest {
            namespace: Some(LEGACY_NAMESPACE.into()),
            takes: vec![reference.clone()],
            ..Default::default()
        };
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let mut backend = CpalBackend::offline_for_test();
        let mut restored = CapturePersistence::restore(
            Some(&storage),
            &manifest,
            &TakeLinks::default(),
            &mut backend,
        )
        .unwrap();
        assert_eq!(restored.unavailable, vec![reference.clone()]);
        assert!(restored.permit_record(&plan, 1_000, Vec::new()).is_err());
        restored
            .persist(&storage, true, Vec::new(), &mut ui)
            .unwrap();
        assert_eq!(ui.loop_captures.takes, vec![reference]);
        assert!(ui.recorder_links.is_empty());
    }

    fn seed_legacy(
        storage: &SessionStore<HostBackend>,
        ui: &mut UiState,
        takes: &[CaptureSnapshot],
    ) -> LoopCaptureManifest {
        let mut manifest = LoopCaptureManifest {
            version: 1,
            namespace: Some(LEGACY_NAMESPACE.into()),
            takes: Vec::new(),
        };
        for take in takes {
            let (digest, frames) = storage
                .try_write_capture(
                    LEGACY_NAMESPACE,
                    take.buffer.sample_rate_hz,
                    &take.buffer.data,
                )
                .unwrap();
            manifest.takes.push(LoopCaptureRef {
                clock: None,
                id: take.id,
                bpm: take.bpm,
                beats: take.beats,
                bars: take.bars,
                seconds: None,
                sample_rate: take.buffer.sample_rate_hz,
                frames,
                codec: LoopCaptureCodec::LegacyRawF32V1,
                digest,
            });
        }
        manifest.validate().unwrap();
        ui.loop_captures = manifest.clone();
        storage
            .try_save(&serde_json::to_string(&ui.to_persisted()).unwrap())
            .unwrap();
        manifest
    }

    /// The audio of the session's only active take, read back from Hocket's
    /// stored bundle the way a fresh open would.
    fn stored_take(
        store: &SessionStore<HostBackend>,
        session: &woodshed_core::storage::PersistedSession,
    ) -> Vec<f32> {
        assert_eq!(session.recorder_links.active.len(), 1);
        let hosted = HostedRecorder::open(store.backend(), session.recorder_links.clone()).unwrap();
        hosted
            .active(session.recorder_links.active[0].id)
            .unwrap()
            .0
            .to_vec()
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    fn ready<T>(future: impl std::future::Future<Output = T>) -> T {
        let mut future = std::pin::pin!(future);
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        match future.as_mut().poll(&mut context) {
            std::task::Poll::Ready(value) => value,
            std::task::Poll::Pending => panic!("memory fixture unexpectedly awaited external work"),
        }
    }

    #[test]
    fn hydrated_v1_capture_migrates_with_exact_sealed_readback_and_retains_old_blob() {
        let inner = MemoryBackend::default();
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(SealedBackend::new(inner.clone(), [53; 32])));
        let (mut ui, take) = fixture();
        let old = seed_legacy(&storage, &mut ui, &[take.clone()]);
        let old_key =
            woodshed_core::loop_capture::pcm_key(LEGACY_NAMESPACE, &old.takes[0].digest).unwrap();
        let old_blob = ready(inner.get(&old_key)).unwrap().unwrap();
        let mut backend = CpalBackend::offline_for_test();
        let mut state =
            CapturePersistence::restore(Some(&storage), &old, &TakeLinks::default(), &mut backend)
                .unwrap();
        assert!(state.needs_migration());
        assert!(state.changed(&backend.capture_snapshot()));
        state
            .persist(&storage, true, backend.capture_snapshot(), &mut ui)
            .unwrap();
        // The legacy take now lives in Hocket with the ref's own clock.
        assert!(ui.loop_captures.is_empty());
        let links = ui.recorder_links.clone();
        assert_eq!((links.links.len(), links.active.len()), (1, 1));
        assert_eq!(links.links[0].id, old.takes[0].id);
        assert_eq!(links.links[0].timing, TakeTiming::of_ref(&old.takes[0]));
        let (samples, rate, _) = state.hosted().active(old.takes[0].id).unwrap();
        assert_eq!(rate, old.takes[0].sample_rate);
        assert_eq!(bits(samples), bits(&take.buffer.data));
        // Hocket's bundle is sealed like the session.
        let prefix = crate::hosted_recorder::session_prefix(links.session);
        let manifest = ready(inner.get(&format!("{prefix}manifest.cbor")))
            .unwrap()
            .unwrap();
        assert!(hocket_model::ProjectBundle::from_bytes(&manifest).is_err());
        assert_eq!(ready(inner.get(&old_key)).unwrap().unwrap(), old_blob);
        let reopened = woodshed_core::storage::decode_session(&storage.load().unwrap())
            .unwrap()
            .session;
        assert_eq!(reopened.recorder_links, links);
        assert!(reopened.loop_captures.is_empty());
        assert!(!state.needs_migration());
        assert!(!state.changed(&backend.capture_snapshot()));
        let mut fresh = CpalBackend::offline_for_test();
        let again = CapturePersistence::restore(
            Some(&storage),
            &reopened.loop_captures,
            &reopened.recorder_links,
            &mut fresh,
        )
        .unwrap();
        assert!(
            !again.needs_migration(),
            "a second open does no further work"
        );
        assert_eq!(
            bits(&fresh.capture_snapshot()[0].buffer.data),
            bits(&take.buffer.data)
        );
    }

    #[test]
    fn mixed_legacy_unavailable_reference_can_recover_and_migrate_inside_v2() {
        let inner = MemoryBackend::default();
        let storage: SessionStore<HostBackend> = SessionStore::new(Box::new(inner.clone()));
        let (mut ui, first) = fixture();
        let mut second = first.clone();
        let plan = ui.requested_loop_plan().unwrap();
        second.id = plan.segments[1].id;
        let old = seed_legacy(&storage, &mut ui, &[first.clone(), second.clone()]);
        let missing_key =
            woodshed_core::loop_capture::pcm_key(LEGACY_NAMESPACE, &old.takes[1].digest).unwrap();
        // Different PCM is needed for distinct content addresses.
        assert_eq!(old.takes[0].digest, old.takes[1].digest);
        // Preserve the first take's bytes but publish a missing address for the
        // second owner; later recovery supplies that exact original raw blob.
        let mut mixed = old.clone();
        let mut samples = second.buffer.data.as_ref().clone();
        samples[0] = 0.0625;
        second.buffer = SampleBuffer::new(samples, 48_000);
        let raw = woodshed_core::loop_capture::encode_pcm(48_000, &second.buffer.data).unwrap();
        mixed.takes[1].digest = woodshed_core::loop_capture::pcm_digest(&raw);
        let recovery_key =
            woodshed_core::loop_capture::pcm_key(LEGACY_NAMESPACE, &mixed.takes[1].digest).unwrap();
        assert_ne!(recovery_key, missing_key);
        ui.loop_captures = mixed.clone();
        let mut backend = CpalBackend::offline_for_test();
        let mut state = CapturePersistence::restore(
            Some(&storage),
            &mixed,
            &TakeLinks::default(),
            &mut backend,
        )
        .unwrap();
        assert_eq!(state.legacy_buffers.len(), 1);
        assert_eq!(state.unavailable, vec![mixed.takes[1].clone()]);
        state
            .persist(&storage, true, backend.capture_snapshot(), &mut ui)
            .unwrap();
        assert_eq!(ui.loop_captures.takes.len(), 1);
        assert!(ui.recorder_links.active_phrase(first.id).is_some());
        let retained = ui
            .loop_captures
            .takes
            .iter()
            .find(|r| r.id == second.id)
            .unwrap();
        assert_eq!(retained, &mixed.takes[1]);
        ready(inner.put(&recovery_key, &raw)).unwrap();
        let mut recovered_backend = CpalBackend::offline_for_test();
        let mut recovered = CapturePersistence::restore(
            Some(&storage),
            &ui.loop_captures,
            &ui.recorder_links,
            &mut recovered_backend,
        )
        .unwrap();
        assert!(recovered.needs_migration());
        assert!(recovered.unavailable.is_empty());
        recovered
            .persist(
                &storage,
                true,
                recovered_backend.capture_snapshot(),
                &mut ui,
            )
            .unwrap();
        assert!(ui.loop_captures.is_empty());
        assert_eq!(
            bits(recovered.hosted().active(second.id).unwrap().0),
            bits(&second.buffer.data)
        );
        recovered_backend.clear_stored_capture(second.id).unwrap();
        recovered.forget(second.id);
        recovered
            .persist(
                &storage,
                true,
                recovered_backend.capture_snapshot(),
                &mut ui,
            )
            .unwrap();
        let active: Vec<_> = ui.recorder_links.active.iter().map(|a| a.id).collect();
        assert_eq!(active, vec![first.id]);
        assert_eq!(ui.recorder_links.links.len(), 2, "Clear keeps the take");
    }

    fn completion_wake(state: &mut CapturePersistence) -> std::sync::mpsc::Receiver<()> {
        let (sender, receiver) = std::sync::mpsc::channel();
        state.set_wake(Arc::new(move || {
            let _ = sender.send(());
        }));
        receiver
    }

    fn await_completion(receiver: &std::sync::mpsc::Receiver<()>) {
        receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("bounded codec completion wake");
    }

    #[test]
    fn worker_prepares_without_blocking_authoring_and_publishes_current_edits_on_wake() {
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let (mut ui, take) = fixture();
        let (started, started_rx) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        let release_rx = std::sync::Mutex::new(release_rx);
        let control_thread = std::thread::current().id();
        let mut state = CapturePersistence::default();
        state.worker = CodecWorker::with_encoder(Arc::new(move |rate, samples| {
            assert_ne!(std::thread::current().id(), control_thread);
            started.send(()).unwrap();
            release_rx.lock().unwrap().recv().unwrap();
            super::codec_worker::encode_for_test(rate, samples)
        }));
        let wakes = completion_wake(&mut state);
        state
            .persist_async(&storage, true, vec![take.clone()], &mut ui)
            .unwrap();
        await_completion(&started_rx);
        assert!(state.is_busy());
        assert!(ui.loop_captures.is_empty());
        let provisional = woodshed_core::storage::decode_session(&storage.load().unwrap())
            .unwrap()
            .session;
        assert!(provisional.loop_captures.is_empty());
        ui.set.cards[1].label = "Latest edit while compression waits".into();
        state
            .persist_async(&storage, true, vec![take.clone()], &mut ui)
            .unwrap();
        let ordinary = woodshed_core::storage::decode_session(&storage.load().unwrap())
            .unwrap()
            .session;
        assert_eq!(ordinary.set.cards[1].label, ui.set.cards[1].label);
        assert!(ordinary.loop_captures.is_empty());
        release.send(()).unwrap();
        await_completion(&wakes);
        assert!(state.worker.completion_ready());
        state
            .persist_async(&storage, true, vec![take.clone()], &mut ui)
            .unwrap();
        assert!(!state.is_busy());
        assert!(state.worker.prepared().is_empty());
        let published = woodshed_core::storage::decode_session(&storage.load().unwrap())
            .unwrap()
            .session;
        assert_eq!(
            published.set.cards[1].label,
            "Latest edit while compression waits"
        );
        assert!(published.loop_captures.is_empty());
        assert_eq!(
            bits(&stored_take(&storage, &published)),
            bits(&take.buffer.data)
        );
    }

    #[test]
    fn worker_cache_survives_session_failure_and_close_holds_only_new_live_pcm() {
        let inner = MemoryBackend::default();
        let good: SessionStore<HostBackend> = SessionStore::new(Box::new(inner.clone()));
        let failing: SessionStore<HostBackend> = SessionStore::new(Box::new(Failing {
            inner,
            key: "session",
            refuse_session_read: false,
        }));
        let (mut ui, take) = fixture();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = calls.clone();
        let mut state = CapturePersistence::default();
        state.worker = CodecWorker::with_encoder(Arc::new(move |rate, samples| {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            super::codec_worker::encode_for_test(rate, samples)
        }));
        let wakes = completion_wake(&mut state);
        state
            .persist_async(&good, true, vec![take.clone()], &mut ui)
            .unwrap();
        let previous = good.load().unwrap();
        await_completion(&wakes);
        assert!(
            state
                .persist_async(&good, false, vec![take.clone()], &mut ui)
                .is_err()
        );
        assert!(!state.worker.is_busy());
        assert!(state.is_busy());
        assert_eq!(state.worker.prepared().len(), 1);
        assert_eq!(good.load().unwrap(), previous);
        assert!(
            state
                .persist_async(&failing, true, vec![take.clone()], &mut ui)
                .is_err()
        );
        assert!(state.is_busy());
        assert_eq!(state.worker.prepared().len(), 1);
        assert_eq!(good.load().unwrap(), previous);
        assert!(ui.loop_captures.is_empty());
        state
            .persist_async(&good, true, vec![take], &mut ui)
            .unwrap();
        assert!(!state.is_busy());
        assert!(state.worker.prepared().is_empty());
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);

        let (mut legacy_ui, legacy_take) = fixture();
        let legacy = seed_legacy(&good, &mut legacy_ui, &[legacy_take.clone()]);
        let mut backend = CpalBackend::offline_for_test();
        let mut migration =
            CapturePersistence::restore(Some(&good), &legacy, &TakeLinks::default(), &mut backend)
                .unwrap();
        let wakes = completion_wake(&mut migration);
        migration
            .persist_async(&good, true, backend.capture_snapshot(), &mut legacy_ui)
            .unwrap();
        assert!(migration.is_busy());
        await_completion(&wakes);
        assert!(
            migration
                .persist_async(&failing, true, backend.capture_snapshot(), &mut legacy_ui)
                .is_err()
        );
        assert!(!migration.is_busy());
        assert_eq!(migration.manifest, legacy);
        assert_eq!(
            bits(
                &good
                    .try_read_capture(LEGACY_NAMESPACE, &legacy.takes[0])
                    .unwrap()
            ),
            bits(&legacy_take.buffer.data)
        );
    }

    #[test]
    fn epoch_reset_reuses_one_lane_and_discards_old_prepared_results() {
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let shared = Shared::with_store(
            Some(storage),
            Some(PracticeSeal::Sealed {
                persona: "isolated".into(),
                protection: "fixture".into(),
            }),
            None,
        );
        let (mut old_ui, old_take) = fixture();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = calls.clone();
        let thread_id = Arc::new(std::sync::Mutex::new(None));
        let observed_thread = thread_id.clone();
        let (started, started_rx) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        let release_rx = std::sync::Mutex::new(release_rx);
        let mut shared = shared.borrow_mut();
        shared.backend = Some(CpalBackend::offline_for_test());
        shared.capture_persistence.worker =
            CodecWorker::with_encoder(Arc::new(move |rate, samples| {
                let id = std::thread::current().id();
                let mut observed = observed_thread.lock().unwrap();
                if let Some(previous) = *observed {
                    assert_eq!(previous, id);
                } else {
                    *observed = Some(id);
                }
                drop(observed);
                if count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
                    started.send(()).unwrap();
                    release_rx.lock().unwrap().recv().unwrap();
                }
                super::codec_worker::encode_for_test(rate, samples)
            }));
        let wakes = completion_wake(&mut shared.capture_persistence);
        begin_session(&mut shared, &old_ui).unwrap();
        shared
            .backend
            .as_mut()
            .unwrap()
            .restore_loop_captures(vec![old_take.clone()])
            .unwrap();
        persist(&mut shared, &mut old_ui);
        await_completion(&started_rx);
        assert!(!pending(&shared, &old_ui));
        let (mut incoming, mut replacement) = fixture();
        replacement.buffer = SampleBuffer::new(vec![0.0625; old_take.buffer.len()], 48_000);
        begin_session(&mut shared, &incoming).unwrap();
        assert!(shared.capture_persistence.is_busy());
        shared
            .backend
            .as_mut()
            .unwrap()
            .restore_loop_captures(vec![replacement.clone()])
            .unwrap();
        persist(&mut shared, &mut incoming);
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert!(incoming.loop_captures.is_empty());
        release.send(()).unwrap();
        await_completion(&wakes);
        persist_if_changed(&mut shared, &mut incoming);
        await_completion(&wakes);
        shared.capture_persistence.last_attempt = Some(Instant::now());
        assert!(pending(&shared, &incoming));
        persist_if_changed(&mut shared, &mut incoming);
        assert!(!shared.capture_persistence.is_busy());
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 2);
        let published = incoming.to_persisted();
        assert_eq!(
            bits(&stored_take(shared.storage.as_ref().unwrap(), &published)),
            bits(&replacement.buffer.data)
        );
        assert_ne!(bits(&replacement.buffer.data), bits(&old_take.buffer.data));
    }

    #[test]
    fn explicit_clear_while_preparing_cannot_republish_retired_pcm() {
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let shared = Shared::with_store(
            Some(storage),
            Some(PracticeSeal::Sealed {
                persona: "isolated".into(),
                protection: "fixture".into(),
            }),
            None,
        );
        let (mut ui, take) = fixture();
        let (started, started_rx) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        let release_rx = std::sync::Mutex::new(release_rx);
        let mut shared = shared.borrow_mut();
        shared.backend = Some(CpalBackend::offline_for_test());
        shared.capture_persistence.worker =
            CodecWorker::with_encoder(Arc::new(move |rate, samples| {
                started.send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
                super::codec_worker::encode_for_test(rate, samples)
            }));
        let wakes = completion_wake(&mut shared.capture_persistence);
        begin_session(&mut shared, &ui).unwrap();
        shared
            .backend
            .as_mut()
            .unwrap()
            .restore_loop_captures(vec![take.clone()])
            .unwrap();
        persist(&mut shared, &mut ui);
        await_completion(&started_rx);
        shared
            .backend
            .as_mut()
            .unwrap()
            .clear_stored_capture(take.id)
            .unwrap();
        shared.capture_persistence.forget(take.id);
        persist(&mut shared, &mut ui);
        assert!(ui.loop_captures.is_empty());
        assert!(shared.capture_persistence.worker.is_busy());
        release.send(()).unwrap();
        await_completion(&wakes);
        assert!(pending(&shared, &ui));
        persist_if_changed(&mut shared, &mut ui);
        assert!(!shared.capture_persistence.is_busy());
        assert!(shared.capture_persistence.worker.encoded(&take).is_none());
        assert!(ui.loop_captures.is_empty());
        let published = woodshed_core::storage::decode_session(
            &shared.storage.as_ref().unwrap().load().unwrap(),
        )
        .unwrap()
        .session;
        assert!(published.loop_captures.is_empty());
    }

    #[test]
    fn prepared_wrong_rate_or_frames_cannot_publish_or_touch_companion_storage() {
        for wrong_rate in [true, false] {
            let inner = MemoryBackend::default();
            let storage: SessionStore<HostBackend> = SessionStore::new(Box::new(inner.clone()));
            let (mut ui, take) = fixture();
            let mut state = CapturePersistence::default();
            state.worker = CodecWorker::with_encoder(Arc::new(move |rate, samples| {
                if wrong_rate {
                    super::codec_worker::encode_for_test(rate + 1, samples)
                } else {
                    super::codec_worker::encode_for_test(rate, &samples[..samples.len() - 1])
                }
            }));
            let wakes = completion_wake(&mut state);
            state
                .persist_async(&storage, true, vec![take.clone()], &mut ui)
                .unwrap();
            let previous = storage.load().unwrap();
            await_completion(&wakes);
            assert!(
                state
                    .persist_async(&storage, true, vec![take.clone()], &mut ui)
                    .is_err()
            );
            assert!(ready(inner.list("hocket/")).unwrap().is_empty());
            assert_eq!(storage.load().unwrap(), previous);
            assert!(ui.loop_captures.is_empty());
            assert!(state.is_busy());
            assert_eq!(
                bits(&state.worker.prepared()[0].take.buffer.data),
                bits(&take.buffer.data)
            );
        }
    }

    #[test]
    fn shared_transition_barrier_waits_for_exact_live_capture_publication() {
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let shared = Shared::with_store(
            Some(storage),
            Some(PracticeSeal::Sealed {
                persona: "outgoing".into(),
                protection: "fixture".into(),
            }),
            None,
        );
        let (mut ui, take) = fixture();
        let mut shared = shared.borrow_mut();
        shared.backend = Some(CpalBackend::offline_for_test());
        begin_session(&mut shared, &ui).unwrap();
        shared
            .backend
            .as_mut()
            .unwrap()
            .restore_loop_captures(vec![take.clone()])
            .unwrap();
        shared
            .backend
            .as_mut()
            .unwrap()
            .set_loop_plan(&ui.requested_loop_plan().unwrap())
            .unwrap();
        let (started, started_rx) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        let release_rx = std::sync::Mutex::new(release_rx);
        shared.capture_persistence.worker =
            CodecWorker::with_encoder(Arc::new(move |rate, samples| {
                started.send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
                super::codec_worker::encode_for_test(rate, samples)
            }));
        let completed = completion_wake(&mut shared.capture_persistence);
        let epoch = ui.audio_session.clone();
        assert_eq!(
            preserve_request(&mut shared, &mut ui),
            Preservation::Preparing
        );
        await_completion(&started_rx);
        assert!(Arc::ptr_eq(&epoch, &ui.audio_session));
        assert!(ui.loop_captures.is_empty());
        ui.set.cards[0].label = "latest outgoing instruction".into();
        release.send(()).unwrap();
        await_completion(&completed);
        assert_eq!(preserve_request(&mut shared, &mut ui), Preservation::Ready);
        assert!(Arc::ptr_eq(&epoch, &ui.audio_session));
        let store = shared.storage.as_ref().unwrap();
        let restored = woodshed_core::storage::decode_session(&store.load().unwrap())
            .unwrap()
            .session;
        assert_eq!(restored.set.cards[0].label, "latest outgoing instruction");
        assert_eq!(
            bits(&stored_take(store, &restored)),
            bits(&take.buffer.data)
        );
    }

    #[test]
    fn mounted_main_close_waits_for_capture_worker_then_preserves_dirty_appearance_gate() {
        use cambium_genet_winit_host::{CloseRequest, Harness, Init};
        let directory = tempfile::tempdir().unwrap();
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let shared = Shared::with_store(
            Some(storage),
            Some(PracticeSeal::Sealed {
                persona: "isolated".into(),
                protection: "fixture".into(),
            }),
            None,
        );
        let (mut ui, take) = fixture();
        ui.appearance =
            woodshed_views::appearance::AppearanceState::load(directory.path().join("themes.json"))
                .unwrap();
        ui.appearance
            .begin_edit(&ui.app_settings.appearance)
            .unwrap();
        ui.appearance.workshop.new_copy();
        assert!(ui.appearance.workshop.has_changes());
        let (started, started_rx) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        let release_rx = std::sync::Mutex::new(release_rx);
        {
            let mut shared = shared.borrow_mut();
            shared.backend = Some(CpalBackend::offline_for_test());
            begin_session(&mut shared, &ui).unwrap();
            shared
                .backend
                .as_mut()
                .unwrap()
                .restore_loop_captures(vec![take.clone()])
                .unwrap();
            shared
                .backend
                .as_mut()
                .unwrap()
                .set_loop_plan(&ui.requested_loop_plan().unwrap())
                .unwrap();
            shared.capture_persistence.worker =
                CodecWorker::with_encoder(Arc::new(move |rate, samples| {
                    started.send(()).unwrap();
                    release_rx.lock().unwrap().recv().unwrap();
                    super::codec_worker::encode_for_test(rate, samples)
                }));
        }
        let logic: crate::sync::Logic = Box::new(woodshed_views::stage::stage_root);
        let mut host = Harness::with_hooks(
            Init {
                sheet: crate::appearance::stylesheet(&ui),
                state: ui,
                logic,
                fonts: Vec::new(),
                images: Vec::new(),
            },
            crate::hooks(&shared, None, Default::default()),
        );
        host.layout_at(1280.0, 960.0);
        let wake = host.wake().callback();
        let (completion, completed) = std::sync::mpsc::channel();
        shared
            .borrow_mut()
            .capture_persistence
            .set_wake(Arc::new(move || {
                wake();
                let _ = completion.send(());
            }));
        host.request_close(CloseRequest::Native);
        await_completion(&started_rx);
        assert!(!host.close_requested());
        assert!(shared.borrow().capture_persistence.is_busy());
        host.update(|ui| ui.set.cards[1].label = "Edit while native close waits".into());
        host.after_dispatch();
        host.layout_at(1280.0, 960.0);
        assert_eq!(
            host.state().set.cards[1].label,
            "Edit while native close waits"
        );
        assert!(!host.close_requested());
        assert!(host.state().loop_captures.is_empty());
        release.send(()).unwrap();
        await_completion(&completed);
        assert!(host.process_wake());
        assert!(!shared.borrow().capture_persistence.is_busy());
        assert!(!host.close_requested());
        assert!(host.state().appearance.workshop.has_changes());
        assert!(host.state().appearance.workshop.close_requested());
        assert!(host.state().appearance_close_app);
        let shared = shared.borrow();
        let store = shared.storage.as_ref().unwrap();
        let published = woodshed_core::storage::decode_session(&store.load().unwrap())
            .unwrap()
            .session;
        assert_eq!(
            published.set.cards[1].label,
            "Edit while native close waits"
        );
        assert!(published.loop_captures.is_empty());
        assert_eq!(
            bits(&stored_take(store, &published)),
            bits(&take.buffer.data)
        );
    }

    #[test]
    fn worker_quota_rejection_precedes_thread_request_and_keeps_current_session() {
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let (mut ui, take) = fixture();
        storage.save("previous session");
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = calls.clone();
        let mut state = CapturePersistence::default();
        state.worker = CodecWorker::with_encoder(Arc::new(move |rate, samples| {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            super::codec_worker::encode_for_test(rate, samples)
        }));
        let duplicate = vec![take.clone(), take.clone()];
        assert!(
            state
                .persist_async(&storage, true, duplicate, &mut ui)
                .is_err()
        );
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 0);
        assert!(!state.worker.is_busy());
        assert_eq!(storage.load().unwrap(), "previous session");

        // Past the frame budget, a new take is refused before any encoding,
        // with a notice that names Purge.
        let other = LoopSegmentId {
            set: take.id.set,
            card: woodshedding::rehearsal::CardId(take.id.card.0 + 1000),
        };
        state
            .hosted
            .accept_take(
                other,
                "Filler",
                &vec![0.0; MAX_CAPTURE_FRAMES - take.buffer.len() + 1],
                48_000,
                timing_of(&take),
                1,
            )
            .unwrap();
        let refused = state
            .persist_async(&storage, true, vec![take.clone()], &mut ui)
            .unwrap_err();
        assert!(refused.contains("Purge unused takes"), "{refused}");
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 0);
        assert_eq!(storage.load().unwrap(), "previous session");
        let plan = ui.requested_loop_plan().unwrap();
        assert!(
            state
                .permit_record(&plan, 48_000, Vec::new())
                .unwrap_err()
                .contains("Purge")
        );
    }

    #[test]
    fn wav_export_refuses_only_relevant_unavailable_set_captures() {
        let (ui, take) = fixture();
        let plan = ui.requested_loop_plan().unwrap();
        let mut state = CapturePersistence {
            unavailable: vec![LoopCaptureRef {
                clock: take.clock_field(),
                id: take.id,
                bpm: take.bpm,
                beats: take.beats,
                bars: take.bars,
                seconds: None,
                sample_rate: 48_000,
                frames: take.buffer.len(),
                codec: LoopCaptureCodec::RawF32V1,
                digest: "00".repeat(32),
            }],
            ..Default::default()
        };
        assert!(
            state
                .permit_export(Some(&plan))
                .unwrap_err()
                .contains("unavailable")
        );
        assert!(state.permit_export(None).is_ok());
        state.unavailable[0].id.card.0 += 1000;
        assert!(state.permit_export(Some(&plan)).is_ok());
        state.blocked = Some("invalid catalog".into());
        assert!(state.permit_export(Some(&plan)).is_err());
        assert!(state.permit_export(None).is_ok());
    }

    struct Failing {
        inner: MemoryBackend,
        key: &'static str,
        refuse_session_read: bool,
    }

    #[async_trait]
    impl Backend for Failing {
        async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
            if self.refuse_session_read && key == "session" {
                return Err(StoreError::Backend(
                    "fixture post-commit verification refused".into(),
                ));
            }
            self.inner.get(key).await
        }
        async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), StoreError> {
            if key.starts_with(self.key) {
                return Err(StoreError::Backend("fixture write refused".into()));
            }
            self.inner.put(key, bytes).await
        }
        async fn delete(&self, key: &str) -> Result<(), StoreError> {
            self.inner.delete(key).await
        }
        async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
            self.inner.list(prefix).await
        }
        async fn scan(&self, start: &str, end: &str) -> Result<Vec<String>, StoreError> {
            self.inner.scan(start, end).await
        }
        async fn apply(&self, ops: &[WriteOp]) -> Result<(), StoreError> {
            // All or nothing, like a transactional backend.
            if ops.iter().any(|op| match op {
                WriteOp::Put { key, .. } | WriteOp::Delete { key } => key.starts_with(self.key),
            }) {
                return Err(StoreError::Backend("fixture batch refused".into()));
            }
            self.inner.apply(ops).await
        }
    }

    #[test]
    fn companion_or_session_failure_retains_previous_session_and_live_take() {
        for key in ["hocket/", "session"] {
            let inner = MemoryBackend::default();
            let previous = r#"{"lens":"Chords","root_idx":3}"#;
            let good: SessionStore<HostBackend> = SessionStore::new(Box::new(inner.clone()));
            good.save(previous);
            let storage: SessionStore<HostBackend> = SessionStore::new(Box::new(Failing {
                inner: inner.clone(),
                key,
                refuse_session_read: false,
            }));
            let (mut ui, take) = fixture();
            let mut state = CapturePersistence::default();
            assert!(
                state
                    .persist(&storage, true, vec![take.clone()], &mut ui)
                    .is_err()
            );
            // Atomic failure: neither the Hocket bundle nor the session moved,
            // the in-memory links rolled back and the live take is kept.
            assert_eq!(good.load().unwrap(), previous);
            assert!(ready(inner.list("hocket/")).unwrap().is_empty());
            assert!(ui.recorder_links.is_empty());
            assert!(state.hosted().links().links.is_empty());
            assert!(state.hosted().media().iter().next().is_none());
            assert!(state.buffers.is_empty());
            assert_eq!(take.buffer.data[0].to_bits(), 0.125f32.to_bits());
            state
                .persist(&good, true, vec![take.clone()], &mut ui)
                .unwrap();
            assert_eq!(ui.recorder_links.active.len(), 1);
            assert_eq!(
                ui.recorder_links.links.len(),
                1,
                "the failed attempt left no phrase"
            );
            assert!(Arc::ptr_eq(
                &state.buffers[0].buffer.data,
                &take.buffer.data
            ));
        }
    }

    #[test]
    fn failed_legacy_migration_preserves_previous_refs_namespace_and_pcm_until_retry() {
        for key in ["hocket/", "session"] {
            let inner = MemoryBackend::default();
            let good: SessionStore<HostBackend> =
                SessionStore::new(Box::new(SealedBackend::new(inner.clone(), [59; 32])));
            let (mut ui, take) = fixture();
            let legacy = seed_legacy(&good, &mut ui, &[take.clone()]);
            let previous = good.load().unwrap();
            let mut backend = CpalBackend::offline_for_test();
            let mut state = CapturePersistence::restore(
                Some(&good),
                &legacy,
                &TakeLinks::default(),
                &mut backend,
            )
            .unwrap();
            let hydrated = backend.capture_snapshot();
            assert!(
                state
                    .persist(&good, false, hydrated.clone(), &mut ui)
                    .is_err()
            );
            assert_eq!(good.load().unwrap(), previous);
            let failing: SessionStore<HostBackend> =
                SessionStore::new(Box::new(SealedBackend::new(
                    Failing {
                        inner: inner.clone(),
                        key,
                        refuse_session_read: false,
                    },
                    [59; 32],
                )));
            assert!(
                state
                    .persist(&failing, true, hydrated.clone(), &mut ui)
                    .is_err()
            );
            assert_eq!(good.load().unwrap(), previous);
            assert_eq!(ui.loop_captures, legacy);
            assert_eq!(state.manifest, legacy);
            assert!(state.hosted().links().is_empty());
            assert!(state.needs_migration());
            assert!(Arc::ptr_eq(
                &state.legacy_buffers[0].buffer.data,
                &hydrated[0].buffer.data
            ));
            assert_eq!(
                bits(&backend.capture_snapshot()[0].buffer.data),
                bits(&take.buffer.data)
            );
            state.persist(&good, true, hydrated, &mut ui).unwrap();
            assert!(ui.loop_captures.is_empty());
            assert_eq!(
                ui.recorder_links.links.len(),
                1,
                "no duplicate from the failed try"
            );
            assert!(!state.needs_migration());
        }
    }

    #[test]
    fn legacy_migration_is_pending_on_wake_and_cannot_publish_into_another_epoch() {
        let inner = MemoryBackend::default();
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(SealedBackend::new(inner.clone(), [61; 32])));
        let (mut ui, take) = fixture();
        let legacy = seed_legacy(&storage, &mut ui, &[take]);
        let previous = storage.load().unwrap();
        let shared = Shared::with_store(
            Some(storage),
            Some(PracticeSeal::Sealed {
                persona: "isolated".into(),
                protection: "fixture".into(),
            }),
            None,
        );
        let mut shared = shared.borrow_mut();
        shared.backend = Some(CpalBackend::offline_for_test());
        let wakes = completion_wake(&mut shared.capture_persistence);
        begin_session(&mut shared, &ui).unwrap();
        assert!(pending(&shared, &ui));
        let mut incoming = UiState::new();
        persist(&mut shared, &mut incoming);
        assert_eq!(shared.storage.as_ref().unwrap().load().unwrap(), previous);
        assert_eq!(shared.capture_persistence.manifest, legacy);
        ui.set.cards[1].label = "Edit at legacy migration wake".into();
        crate::drive::frame(&mut shared, &mut ui);
        await_completion(&wakes);
        persist_if_changed(&mut shared, &mut ui);
        assert!(ui.loop_captures.is_empty());
        assert_eq!(ui.recorder_links.active.len(), 1);
        assert!(!pending(&shared, &ui));
        let reopened = woodshed_core::storage::decode_session(
            &shared.storage.as_ref().unwrap().load().unwrap(),
        )
        .unwrap()
        .session;
        assert_eq!(reopened.set.cards[1].label, "Edit at legacy migration wake");
        assert_eq!(reopened.loop_captures, ui.loop_captures);
        assert_eq!(reopened.recorder_links, ui.recorder_links);
        begin_session(&mut shared, &incoming).unwrap();
        assert!(
            shared
                .backend
                .as_ref()
                .unwrap()
                .capture_snapshot()
                .is_empty()
        );
        assert!(!shared.capture_persistence.needs_migration());
    }

    #[test]
    fn unavailable_only_v1_catalog_is_retained_until_explicit_clear() {
        let inner = MemoryBackend::default();
        let storage: SessionStore<HostBackend> = SessionStore::new(Box::new(inner.clone()));
        let (mut ui, take) = fixture();
        let legacy = seed_legacy(&storage, &mut ui, &[take.clone()]);
        let key = woodshed_core::loop_capture::pcm_key(LEGACY_NAMESPACE, &legacy.takes[0].digest)
            .unwrap();
        ready(inner.delete(&key)).unwrap();
        let mut backend = CpalBackend::offline_for_test();
        let mut state = CapturePersistence::restore(
            Some(&storage),
            &legacy,
            &TakeLinks::default(),
            &mut backend,
        )
        .unwrap();
        assert!(!state.needs_migration());
        state
            .persist(&storage, true, backend.capture_snapshot(), &mut ui)
            .unwrap();
        assert_eq!(ui.loop_captures, legacy);
        backend.clear_stored_capture(take.id).unwrap();
        state.forget(take.id);
        state
            .persist(&storage, true, backend.capture_snapshot(), &mut ui)
            .unwrap();
        assert!(ui.loop_captures.is_empty());
    }

    #[test]
    fn pending_seal_cannot_publish_even_an_existing_companion() {
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let (mut ui, take) = fixture();
        let mut state = CapturePersistence::default();
        state
            .persist(&storage, true, vec![take.clone()], &mut ui)
            .unwrap();
        let previous = storage.load().unwrap();
        ui.set.cards[0].label = "Unsaved edit".into();
        assert!(state.persist(&storage, false, vec![take], &mut ui).is_err());
        assert_eq!(storage.load().unwrap(), previous);
    }

    #[test]
    fn accepted_session_with_failed_readback_is_unconfirmed_without_rollback() {
        let inner = MemoryBackend::default();
        let raw: SessionStore<HostBackend> = SessionStore::new(Box::new(inner.clone()));
        let storage: SessionStore<HostBackend> = SessionStore::new(Box::new(Failing {
            inner,
            key: "never-refuse-put",
            refuse_session_read: true,
        }));
        let (mut ui, take) = fixture();
        let mut state = CapturePersistence::default();
        assert!(
            state
                .persist(&storage, true, vec![take.clone()], &mut ui)
                .is_err()
        );
        assert!(ui.loop_captures.is_empty());
        // Publication may have committed even though its verification failed.
        let published = woodshed_core::storage::decode_session(&raw.load().unwrap())
            .unwrap()
            .session;
        assert_eq!(stored_take(&raw, &published)[0], 0.125);
        assert_eq!(take.buffer.data[0], 0.125);
    }

    fn host(
        shared: &std::rc::Rc<std::cell::RefCell<Shared>>,
        ui: UiState,
    ) -> cambium_genet_winit_host::Harness<
        UiState,
        crate::sync::Logic,
        woodshed_views::stage::UiChild,
    > {
        let dispatch = shared.clone();
        let mut hooks = cambium_genet_winit_host::HostHooks::inert();
        hooks.after_dispatch =
            Box::new(move |ctx| crate::sync::after_dispatch(&mut dispatch.borrow_mut(), ctx));
        let logic: crate::sync::Logic = Box::new(woodshed_views::stage::stage_root);
        let mut host = cambium_genet_winit_host::Harness::with_hooks(
            cambium_genet_winit_host::Init {
                sheet: crate::appearance::stylesheet(&ui),
                state: ui,
                logic,
                fonts: Vec::new(),
                images: Vec::new(),
            },
            hooks,
        );
        host.layout_at(1280.0, 960.0);
        host
    }

    #[test]
    fn absent_audio_still_saves_practice_and_retains_then_explicitly_clears_orphan_refs() {
        let inner = MemoryBackend::default();
        let store: SessionStore<HostBackend> =
            SessionStore::new(Box::new(SealedBackend::new(inner.clone(), [31; 32])));
        let (mut ui, take) = fixture();
        CapturePersistence::default()
            .persist(&store, true, vec![take.clone()], &mut ui)
            .unwrap();
        let original = ui.loop_captures.clone();
        ui.select_app_section(woodshed_core::storage::AppSection::Looper);
        let shared = Shared::with_store(
            Some(store),
            Some(PracticeSeal::Sealed {
                persona: "isolated".into(),
                protection: "fixture".into(),
            }),
            None,
        );
        let mut host = host(&shared, ui);
        host.update(|ui| {
            ui.set.cards[1].label = "Practice with no output".into();
            ui.set.remove(0);
        });
        host.after_dispatch();
        assert!(shared.borrow().backend.is_none());
        let mut reopened = UiState::new();
        crate::session::restore(shared.borrow().storage.as_ref().unwrap(), &mut reopened);
        assert_eq!(reopened.set.cards[0].label, "Practice with no output");
        assert_eq!(reopened.loop_captures, original);
        // The removed occurrence's reference has its own explicit Clear action.
        host.update(|ui| ui.loop_notice = Some("Prior capture refusal".into()));
        host.layout_at(1280.0, 960.0);
        assert!(host.click_on(
            &taproot::Selector::role("button").with_attr("data-action", "clear-stored-loop")
        ));
        host.after_dispatch();
        assert!(host.state().loop_notice.is_none());
        crate::session::restore(shared.borrow().storage.as_ref().unwrap(), &mut reopened);
        assert!(reopened.loop_captures.is_empty());
        assert_eq!(reopened.set.cards[0].label, "Practice with no output");
    }

    #[test]
    fn completion_service_saves_without_dispatch_using_current_practice_edits() {
        let store: SessionStore<HostBackend> = SessionStore::new(Box::new(SealedBackend::new(
            MemoryBackend::default(),
            [41; 32],
        )));
        let shared = Shared::with_store(
            Some(store),
            Some(PracticeSeal::Sealed {
                persona: "isolated".into(),
                protection: "fixture".into(),
            }),
            None,
        );
        let (mut ui, take) = fixture();
        let mut shared = shared.borrow_mut();
        shared.backend = Some(CpalBackend::offline_for_test());
        begin_session(&mut shared, &ui).unwrap();
        shared
            .backend
            .as_mut()
            .unwrap()
            .restore_loop_captures(vec![take])
            .unwrap();
        shared
            .backend
            .as_mut()
            .unwrap()
            .set_loop_plan(&ui.requested_loop_plan().unwrap())
            .unwrap();
        let wakes = completion_wake(&mut shared.capture_persistence);
        // A later practice edit must be captured at publication, not replaced
        // by a session JSON prepared when recording began.
        ui.set.cards[1].label = "Current edit at completion".into();
        assert!(pending(&shared, &ui));
        crate::drive::frame(&mut shared, &mut ui);
        await_completion(&wakes);
        persist_if_changed(&mut shared, &mut ui);
        let mut reopened = UiState::new();
        crate::session::restore(shared.storage.as_ref().unwrap(), &mut reopened);
        assert_eq!(reopened.recorder_links.active.len(), 1);
        assert_eq!(reopened.set.cards[1].label, "Current edit at completion");
        assert!(!pending(&shared, &ui));
        assert!(
            shared
                .backend
                .as_ref()
                .unwrap()
                .capture_source_rate()
                .is_none()
        );
    }

    #[test]
    fn unready_incoming_epoch_never_observes_prior_playing_or_cursor() {
        let store: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let shared = Shared::with_store(Some(store), None, None);
        let (old, _) = fixture();
        let mut backend = CpalBackend::offline_for_test();
        backend
            .set_loop_plan(&old.requested_loop_plan().unwrap())
            .unwrap();
        backend.set_song_transport(true);
        for _ in 0..80 {
            backend.song_rewind();
        }
        let mut shared = shared.borrow_mut();
        shared.backend = Some(backend);
        shared.last_audio_session = Some(old.audio_session.clone());
        let mut incoming = UiState::new();
        assert!(begin_session(&mut shared, &incoming).is_err());
        crate::drive::frame(&mut shared, &mut incoming);
        assert!(!incoming.song_playing);
        assert!(!incoming.song_recording);
        assert_eq!(incoming.song_bar_live, 0);
        assert!(!session_current(&shared, &incoming));
        shared.backend.as_mut().unwrap().process_for_test(256);
        assert!(begin_session(&mut shared, &incoming).is_ok());
        assert!(session_current(&shared, &incoming));
        assert!(
            shared
                .backend
                .as_ref()
                .unwrap()
                .capture_snapshot()
                .is_empty()
        );
    }

    #[test]
    fn damaged_companion_reference_survives_saves_until_explicit_clear() {
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let (mut ui, take) = fixture();
        let mut state = CapturePersistence::default();
        state
            .persist(&storage, true, vec![take.clone()], &mut ui)
            .unwrap();
        let links = ui.recorder_links.clone();
        assert_eq!(links.active.len(), 1);
        // Damage the stored Hocket media itself, not a substitute catalog.
        let media: Vec<String> = ready(storage.backend().list("hocket/"))
            .unwrap()
            .into_iter()
            .filter(|key| key.contains("/media/"))
            .collect();
        assert_eq!(media.len(), 1);
        ready(storage.backend().put(&media[0], b"truncated")).unwrap();
        let mut backend = CpalBackend::offline_for_test();
        backend.clear_loop_session();
        let mut restored =
            CapturePersistence::restore(Some(&storage), &ui.loop_captures, &links, &mut backend)
                .unwrap();
        assert_eq!(restored.hosted_unavailable, vec![take.id]);
        assert!(backend.capture_snapshot().is_empty());
        assert!(
            restored
                .permit_record(&ui.requested_loop_plan().unwrap(), 48_000, Vec::new())
                .is_err()
        );
        assert!(
            restored
                .persist(&storage, true, vec![take.clone()], &mut ui)
                .is_err()
        );
        restored
            .persist(&storage, true, Vec::new(), &mut ui)
            .unwrap();
        assert_eq!(ui.recorder_links, links);
        assert!(
            ui.loop_capture_notice
                .as_ref()
                .unwrap()
                .contains("unavailable or damaged")
        );
        restored.forget(take.id);
        restored
            .persist(&storage, true, Vec::new(), &mut ui)
            .unwrap();
        assert!(ui.recorder_links.active.is_empty());
        assert!(ui.loop_capture_notice.is_none());
    }

    #[test]
    fn malformed_manifest_never_overwrites_a_saved_session() {
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let (mut ui, _) = fixture();
        ui.loop_captures.version = 999;
        let previous = serde_json::to_string(&ui.to_persisted()).unwrap();
        storage.save(&previous);
        let mut backend = CpalBackend::offline_for_test();
        backend.clear_loop_session();
        let mut state = CapturePersistence::restore(
            Some(&storage),
            &ui.loop_captures,
            &ui.recorder_links,
            &mut backend,
        )
        .unwrap();
        assert!(state.blocked.is_some());
        assert!(state.persist(&storage, true, Vec::new(), &mut ui).is_err());
        assert_eq!(storage.load().unwrap(), previous);
    }

    #[test]
    fn future_codec_is_retained_unavailable_without_losing_authoring_and_can_be_cleared() {
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        let (mut ui, take) = fixture();
        let mut manifest = seed_legacy(&storage, &mut ui, &[take]);
        manifest.version = 2;
        manifest.takes[0].codec = LoopCaptureCodec::Unsupported("future-exact-f32-v9".into());
        ui.loop_captures = manifest.clone();
        ui.set.cards[0].label = "Authored session with future companion".into();
        let previous = serde_json::to_string(&ui.to_persisted()).unwrap();
        storage.save(&previous);
        let mut reopened = UiState::new();
        crate::session::restore(&storage, &mut reopened);
        assert_eq!(reopened.set.cards[0].label, ui.set.cards[0].label);
        assert_eq!(reopened.loop_captures, manifest);
        let mut backend = CpalBackend::offline_for_test();
        let mut state = CapturePersistence::restore(
            Some(&storage),
            &reopened.loop_captures,
            &reopened.recorder_links,
            &mut backend,
        )
        .unwrap();
        assert!(state.blocked.is_none());
        assert_eq!(state.unavailable, manifest.takes);
        reopened.set.cards[1].label = "Current ordinary edit".into();
        state
            .persist(&storage, true, Vec::new(), &mut reopened)
            .unwrap();
        let published = woodshed_core::storage::decode_session(&storage.load().unwrap())
            .unwrap()
            .session;
        assert_eq!(published.set.cards[1].label, "Current ordinary edit");
        assert_eq!(published.loop_captures, manifest);
        assert!(backend.capture_snapshot().is_empty());
        assert!(
            state
                .permit_export(Some(&reopened.requested_loop_plan().unwrap()))
                .is_err()
        );
        assert!(
            state
                .permit_record(&reopened.requested_loop_plan().unwrap(), 48_000, Vec::new())
                .is_err()
        );
        backend.clear_stored_capture(manifest.takes[0].id).unwrap();
        state.forget(manifest.takes[0].id);
        state
            .persist(&storage, true, Vec::new(), &mut reopened)
            .unwrap();
        assert!(reopened.loop_captures.is_empty());
    }

    #[test]
    fn unavailable_inactive_references_reserve_catalog_budget_before_recording() {
        let (ui, take) = fixture();
        let retained = LoopCaptureRef {
            clock: None,
            id: LoopSegmentId {
                set: woodshed_core::working_sets::WorkingSetId(99),
                card: woodshedding::rehearsal::CardId(1),
            },
            bpm: 120.0,
            beats: 4,
            bars: 1,
            seconds: None,
            sample_rate: 48_000,
            frames: woodshed_core::loop_capture::MAX_CAPTURE_FRAMES,
            codec: LoopCaptureCodec::RawF32V1,
            digest: "0".repeat(64),
        };
        let state = CapturePersistence {
            unavailable: vec![retained],
            ..Default::default()
        };
        assert!(
            state
                .permit_record(&ui.requested_loop_plan().unwrap(), 48_000, vec![take])
                .unwrap_err()
                .contains("size limit")
        );
    }

    #[test]
    fn exact_sealed_set_capture_survives_fresh_process_reorder_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        for mode in [
            "seed-legacy",
            "migrate",
            "reopen",
            "clear",
            "reopen-cleared",
        ] {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "capture_persistence::tests::fresh_process_fixture",
                    "--ignored",
                    "--nocapture",
                ])
                .env("WOODSHED_DATA_DIR", dir.path())
                .env("WOODSHED_CAPTURE_FIXTURE", mode)
                .status()
                .unwrap();
            assert!(status.success(), "fresh-process {mode}");
        }
    }

    /// CPU-only qualification of an explicitly copied Keeper profile. The
    /// caller owns the isolated vault/socket and all supplied filesystem paths.
    #[test]
    #[ignore = "requires an isolated unlocked Keeper and copied application data root"]
    fn sealed_profile_compression_probe() {
        use std::io::Write;
        use std::path::PathBuf;

        let data_root = PathBuf::from(
            std::env::var_os("WOODSHED_DATA_DIR")
                .expect("explicit copied WOODSHED_DATA_DIR is required"),
        );
        let output_dir = PathBuf::from(
            std::env::var_os("WOODSHED_CAPTURE_PROBE_DIR")
                .expect("owned WOODSHED_CAPTURE_PROBE_DIR is required"),
        );
        assert!(data_root.is_absolute() && output_dir.is_absolute());
        assert!(
            output_dir.is_dir(),
            "owned probe output directory must exist"
        );
        let mode = std::env::var("WOODSHED_CAPTURE_PROBE_MODE")
            .expect("WOODSHED_CAPTURE_PROBE_MODE must be inspect or migrate");
        assert!(matches!(mode.as_str(), "inspect" | "migrate"));
        let report_path = output_dir.join(format!("{mode}.json"));
        let mut report_file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&report_path)
            .expect("probe reports never overwrite existing files");

        let crate::storage::OpenedStore {
            storage,
            seal,
            binding,
        } = crate::storage::open_store_as(None);
        assert!(
            matches!(seal, PracticeSeal::Sealed { .. }),
            "actual Keeper custody must be sealed"
        );
        let binding = binding.expect("sealed store binding");
        assert!(binding.directory().starts_with(&data_root));
        assert!(
            binding.directory().join("session").is_file(),
            "copied persona session must exist"
        );
        let original_json = storage
            .load()
            .expect("copied sealed session must be readable");
        let original = woodshed_core::storage::decode_session(&original_json)
            .unwrap()
            .session;
        let mut ui = UiState::new();
        crate::session::restore(&storage, &mut ui);
        assert_eq!(ui.loop_captures, original.loop_captures);
        let shared = Shared::with_store(Some(storage), Some(seal), None);
        let mut shared = shared.borrow_mut();
        shared.store_binding = Some(binding);
        shared.backend = Some(CpalBackend::offline_for_test());
        begin_session(&mut shared, &ui)
            .expect("actual capture bank must hydrate through session reset");
        let plan_admission = ui
            .requested_loop_plan()
            .map(|plan| shared.backend.as_mut().unwrap().set_loop_plan(&plan));
        let native_stream_count = shared.backend.as_ref().unwrap().output_stream_count();
        assert_eq!(native_stream_count, 0);
        assert!(
            shared
                .backend
                .as_ref()
                .unwrap()
                .capture_source_rate()
                .is_none()
        );
        let before = shared.backend.as_ref().unwrap().capture_snapshot();
        let manifest_before = ui.loop_captures.clone();
        let unavailable_before = shared.capture_persistence.unavailable.clone();
        let mut persistence = std::mem::take(&mut shared.capture_persistence);
        let storage = shared.storage.take().unwrap();
        let backend = shared.backend.take().unwrap();
        drop(shared);

        fn captured_metadata(takes: &[CaptureSnapshot]) -> Vec<serde_json::Value> {
            takes
                .iter()
                .map(|take| {
                    let mut exact_bytes = Vec::with_capacity(take.buffer.len() * 4);
                    for sample in take.buffer.data.iter() {
                        exact_bytes.extend_from_slice(&sample.to_le_bytes());
                    }
                    serde_json::json!({
                        "id": take.id,
                        "bpm": take.bpm,
                        "beats": take.beats,
                        "bars": take.bars,
                        "sample_rate": take.buffer.sample_rate_hz,
                        "frames": take.buffer.len(),
                        "pcm_f32le_blake3": muniment::blob::Hash::of(&exact_bytes).to_hex(),
                    })
                })
                .collect()
        }

        let captures_before = captured_metadata(&before);
        let migration_needed_before = persistence.needs_migration();
        let started = Instant::now();
        if mode == "migrate" {
            let wakes = completion_wake(&mut persistence);
            persistence
                .persist_async(&storage, true, backend.capture_snapshot(), &mut ui)
                .expect("production capture preparation must be accepted");
            if persistence.worker.is_busy() {
                wakes
                    .recv_timeout(Duration::from_secs(30))
                    .expect("actual Keeper compression must signal readiness within 30 seconds");
                persistence
                    .persist_async(&storage, true, backend.capture_snapshot(), &mut ui)
                    .expect("prepared captures must publish through actual custody backend");
            }
            assert!(!persistence.is_busy());
            assert!(persistence.worker.prepared().is_empty());
            assert!(!persistence.needs_migration());
        }
        // This read traverses Custodied::get and rechecks the real unlocked
        // identity; a cached PracticeSeal flag alone cannot certify publication.
        let final_json = storage
            .load()
            .expect("actual custody must still permit sealed readback");
        let published = woodshed_core::storage::decode_session(&final_json)
            .unwrap()
            .session;
        let after = backend.capture_snapshot();
        let captures_after = captured_metadata(&after);
        assert_eq!(
            captures_before, captures_after,
            "captured float bits and clocks must remain exact"
        );
        assert_eq!(manifest_before.namespace, ui.loop_captures.namespace);
        assert_eq!(published.loop_captures, ui.loop_captures);
        if mode == "inspect" {
            assert_eq!(
                original_json, final_json,
                "inspect must not save the copied profile"
            );
        }
        let report = serde_json::json!({
            "schema": "woodshed-sealed-profile-compression-probe-v1",
            "mode": mode,
            "seal": "sealed",
            "native_stream_count": native_stream_count,
            "input_opened": false,
            "plan_admission": match plan_admission {
                Ok(Ok(())) => serde_json::json!({"admitted": true}),
                Ok(Err(error)) => serde_json::json!({"admitted": false, "reason": error}),
                Err(readiness) => serde_json::json!({
                    "admitted": false,
                    "readiness": format!("{readiness:?}"),
                }),
            },
            "migration_needed_before": migration_needed_before,
            "elapsed_ms": started.elapsed().as_millis(),
            "manifest_before": manifest_before,
            "manifest_after": ui.loop_captures,
            "unavailable_before": unavailable_before,
            "unavailable_after": persistence.unavailable,
            "captures_before": captures_before,
            "captures_after": captures_after,
            "session_before_blake3": muniment::blob::Hash::of(original_json.as_bytes()).to_hex(),
            "session_after_blake3": muniment::blob::Hash::of(final_json.as_bytes()).to_hex(),
        });
        serde_json::to_writer_pretty(&mut report_file, &report).unwrap();
        report_file.write_all(b"\n").unwrap();
        report_file.sync_all().unwrap();
        println!(
            "sealed profile {mode} probe wrote metadata-only report {}",
            report_path.display()
        );
    }

    #[test]
    #[ignore = "fresh-process child, invoked by the sealed capture test"]
    fn fresh_process_fixture() {
        let mode = std::env::var("WOODSHED_CAPTURE_FIXTURE").unwrap();
        let directory = std::path::PathBuf::from(
            std::env::var_os("WOODSHED_DATA_DIR").expect("isolated application data root required"),
        )
        .join("fixed-test-owner");
        let storage: SessionStore<HostBackend> = SessionStore::new(Box::new(SealedBackend::new(
            crate::storage::FsBackend::at(&directory),
            [37; 32],
        )));
        let (expected_ui, mut expected) = fixture();
        // Each process mints new occurrences. Keep the original target as an
        // independent test witness outside the sealed storage under test.
        let witness = directory.with_file_name("expected-capture-identity.json");
        let mut ui = if matches!(mode.as_str(), "seed" | "seed-legacy") {
            std::fs::write(&witness, serde_json::to_vec(&expected.id).unwrap()).unwrap();
            expected_ui
        } else {
            expected.id = serde_json::from_slice(&std::fs::read(&witness).unwrap()).unwrap();
            let mut ui = UiState::new();
            crate::session::restore(&storage, &mut ui);
            ui
        };
        if mode == "seed-legacy" {
            seed_legacy(&storage, &mut ui, &[expected]);
            assert_eq!(ui.loop_captures.version, 1);
            assert_eq!(
                ui.loop_captures.takes[0].codec,
                LoopCaptureCodec::LegacyRawF32V1
            );
            println!("sealed V1 raw capture seed: exact frames, no input device");
            return;
        }
        let mut backend = CpalBackend::offline_for_test();
        backend.clear_loop_session();
        let mut state = CapturePersistence::restore(
            Some(&storage),
            &ui.loop_captures,
            &ui.recorder_links,
            &mut backend,
        )
        .unwrap();
        if mode == "migrate" {
            let legacy = ui.loop_captures.clone();
            assert_eq!(legacy.version, 1);
            assert!(state.needs_migration());
            state
                .persist(&storage, true, backend.capture_snapshot(), &mut ui)
                .unwrap();
            // The legacy reference moves into Hocket's bundle as a linked take.
            assert!(ui.loop_captures.is_empty());
            assert_eq!(ui.recorder_links.active.len(), 1);
            let published = woodshed_core::storage::decode_session(&storage.load().unwrap())
                .unwrap()
                .session;
            assert_eq!(
                bits(&stored_take(&storage, &published)),
                bits(&expected.buffer.data)
            );
            assert_eq!(
                bits(
                    &storage
                        .try_read_capture(LEGACY_NAMESPACE, &legacy.takes[0],)
                        .unwrap()
                ),
                bits(&expected.buffer.data)
            );
            assert_eq!(
                bits(&backend.capture_snapshot()[0].buffer.data),
                bits(&expected.buffer.data)
            );
            println!(
                "fresh process: V1 raw migrated into the hosted Hocket bundle; legacy blob retained"
            );
        } else if mode == "seed" {
            backend
                .restore_loop_captures(vec![expected.clone()])
                .unwrap();
            backend
                .set_loop_plan(&ui.requested_loop_plan().unwrap())
                .unwrap();
            state
                .persist(&storage, true, backend.capture_snapshot(), &mut ui)
                .unwrap();
            let at_rest = std::fs::read(directory.join("session")).unwrap();
            assert!(serde_json::from_slice::<serde_json::Value>(&at_rest).is_err());
            println!(
                "sealed capture seed: {} exact frames, no input device",
                expected.buffer.len()
            );
        } else if mode == "reopen-cleared" {
            assert!(ui.loop_captures.is_empty());
            assert!(ui.recorder_links.active.is_empty());
            assert!(backend.capture_snapshot().is_empty());
            backend
                .set_loop_plan(&ui.requested_loop_plan().unwrap())
                .unwrap();
            assert!(backend.song_loop_bars().iter().all(|present| !present));
            println!("fresh process: cleared capture remains absent");
        } else {
            assert_eq!(ui.recorder_links.active.len(), 1);
            let restored = backend.capture_snapshot();
            assert_eq!(restored.len(), 1);
            assert_eq!(restored[0].id, expected.id);
            assert!(
                restored[0]
                    .buffer
                    .data
                    .iter()
                    .zip(expected.buffer.data.iter())
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            );
            assert!(backend.capture_source_rate().is_none());
            if mode == "reopen" {
                ui.set.cards.reverse();
                backend
                    .set_loop_plan(&ui.requested_loop_plan().unwrap())
                    .unwrap();
                assert_eq!(backend.song_loop_bars(), vec![false, true]);
                state
                    .persist(&storage, true, backend.capture_snapshot(), &mut ui)
                    .unwrap();
                println!(
                    "fresh process: exact samples and Set/Card identity retained across reorder"
                );
            } else {
                assert_eq!(mode, "clear");
                // Clock edit is refused until explicit clear even after reopen.
                ui.looper.inherited_bpm += 5.0;
                assert!(
                    backend
                        .set_loop_plan(&ui.requested_loop_plan().unwrap())
                        .is_err()
                );
                backend.clear_stored_capture(expected.id).unwrap();
                state.forget(expected.id);
                backend
                    .set_loop_plan(&ui.requested_loop_plan().unwrap())
                    .unwrap();
                state
                    .persist(&storage, true, backend.capture_snapshot(), &mut ui)
                    .unwrap();
                assert!(ui.recorder_links.active.is_empty());
                println!("fresh process: clock refusal resolved by explicit clear and persisted");
            }
        }
    }
    #[test]
    fn sealed_mixed_clock_reopen_preserves_legacy_blob_and_uses_canonical_new_take() {
        let inner = MemoryBackend::default();
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(SealedBackend::new(inner.clone(), [61; 32])));
        let (mut ui, _) = fixture();
        ui.looper.beats = 5;
        ui.set.cards[0].timing.bpm = Some(113.5);
        ui.set.cards[0].timing.hold = Hold::Bars(2);
        ui.set.cards[1].timing.bpm = Some(137.0);
        ui.set.cards[1].timing.hold = Hold::Bars(1);
        ui.loop_working_set(ui.working_sets.active_id);
        let plan = ui.requested_loop_plan().unwrap();
        let samples: Vec<_> = (0..253_744)
            .map(|i| [0.125, -0.0, -0.25, 0.5][i % 4])
            .collect();
        let (codec, digest, frames) = storage
            .try_write_capture_compressed(LEGACY_NAMESPACE, 48_000, &samples)
            .unwrap();
        let original = LoopCaptureRef {
            id: plan.segments[0].id,
            bpm: 113.5,
            beats: 5,
            bars: 2,
            seconds: None,
            sample_rate: 48_000,
            frames,
            digest,
            codec,
            clock: None,
        };
        let old_key =
            woodshed_core::loop_capture::pcm_key(LEGACY_NAMESPACE, &original.digest).unwrap();
        let encrypted_blob = ready(inner.get(&old_key)).unwrap().unwrap();
        let old_manifest = LoopCaptureManifest {
            version: 2,
            namespace: Some(LEGACY_NAMESPACE.into()),
            takes: vec![original.clone()],
        };
        ui.loop_captures = old_manifest.clone();
        storage
            .try_save(&serde_json::to_string(&ui.to_persisted()).unwrap())
            .unwrap();
        let mut backend = CpalBackend::offline_for_test();
        let mut state = CapturePersistence::restore(
            Some(&storage),
            &old_manifest,
            &TakeLinks::default(),
            &mut backend,
        )
        .unwrap();
        assert!(state.unavailable.is_empty());
        // A legacy take is pending migration into Hocket's bundle, so the
        // restored state already differs from what is stored.
        assert!(state.changed(&backend.capture_snapshot()));
        let mut takes = backend.capture_snapshot();
        assert!(takes[0].legacy_clock);
        assert_eq!(bits(&takes[0].buffer.data), bits(&samples));
        let canonical_frames = woodshed_audio::Bar {
            bpm: 137.0,
            time_signature: woodshed_audio::TimeSignature::new(5, 4),
            ..Default::default()
        }
        .duration_samples(48_000.0) as usize;
        assert_eq!(canonical_frames, 105_110);
        takes.push(CaptureSnapshot {
            id: plan.segments[1].id,
            bpm: 137.0,
            beats: 5,
            bars: 1,
            seconds: None,
            legacy_clock: false,
            buffer: SampleBuffer::new(vec![0.0625; canonical_frames], 48_000),
        });
        backend.restore_loop_captures(takes).unwrap();
        backend.set_loop_plan(&plan).unwrap();
        let (backing, rate) = backend.export_backing().unwrap();
        assert!(backing.bars[0].legacy_clock);
        assert!(!backing.bars[1].legacy_clock);
        assert_eq!(backing.bars[0].duration_samples(rate as f32), 253_744);
        let mut wav = std::io::Cursor::new(Vec::new());
        let report = woodshed_audio::offline::export_song_wav_to(&backing, rate, &mut wav).unwrap();
        assert_eq!(report.frames, 253_744 + 105_110);
        state
            .persist(&storage, true, backend.capture_snapshot(), &mut ui)
            .unwrap();
        assert!(ui.loop_captures.is_empty());
        assert_eq!(ui.recorder_links.active.len(), 2);
        let original_after = ui
            .recorder_links
            .link(ui.recorder_links.active_phrase(original.id).unwrap())
            .unwrap();
        assert_eq!(original_after.timing, TakeTiming::of_ref(&original));
        let new_take = ui
            .recorder_links
            .link(
                ui.recorder_links
                    .active_phrase(plan.segments[1].id)
                    .unwrap(),
            )
            .unwrap()
            .clone();
        assert_eq!(
            new_take.timing.clock.as_deref(),
            Some(woodshed_core::loop_capture::PER_BEAT_CLOCK)
        );
        assert_eq!(ready(inner.get(&old_key)).unwrap().unwrap(), encrypted_blob);
        let reopened = woodshed_core::storage::decode_session(&storage.load().unwrap())
            .unwrap()
            .session;
        let mut fresh = CpalBackend::offline_for_test();
        let restored = CapturePersistence::restore(
            Some(&storage),
            &reopened.loop_captures,
            &reopened.recorder_links,
            &mut fresh,
        )
        .unwrap();
        assert!(restored.unavailable.is_empty());
        let snapshots = fresh.capture_snapshot();
        assert_eq!(snapshots.len(), 2);
        let restored_original = snapshots
            .iter()
            .find(|take| take.id == original.id)
            .unwrap();
        assert!(restored_original.legacy_clock);
        assert_eq!(bits(&restored_original.buffer.data), bits(&samples));
        assert!(
            snapshots
                .iter()
                .any(|take| take.id == plan.segments[1].id && !take.legacy_clock)
        );
        fresh.set_loop_plan(&plan).unwrap();
        let (again, _) = fresh.export_backing().unwrap();
        assert_eq!(again.bars[0].duration_samples(48_000.0), 253_744);
        assert!(
            fresh
                .loop_arm_record(plan.segments[0].id)
                .unwrap_err()
                .contains("legacy-clock")
        );
        assert!(fresh.capture_source_rate().is_none());
        assert_eq!(ready(inner.get(&old_key)).unwrap().unwrap(), encrypted_blob);
    }

    /// Read-only accepted fixture intake. Never opens a device, vault or the
    /// real practice store; only writes exports to a caller-owned new folder.
    #[test]
    #[ignore = "requires accepted fixture JSON/WAV and an owned output directory"]
    fn canonical_clock_gold_fixture_probe() {
        let fixture_path = std::env::var("WOODSHED_CLOCK_FIXTURE_JSON").unwrap();
        let gold_path = std::env::var("WOODSHED_CLOCK_GOLD_WAV").unwrap();
        let output = std::path::PathBuf::from(std::env::var("WOODSHED_CLOCK_RECEIPT_DIR").unwrap());
        assert!(output.is_absolute() && output.is_dir());
        let input: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture_path).unwrap()).unwrap();
        let domain = &input["domain"];
        let storage: SessionStore<HostBackend> =
            SessionStore::new(Box::new(MemoryBackend::default()));
        storage
            .try_save(&serde_json::to_string(domain).unwrap())
            .unwrap();
        let mut ui = UiState::new();
        crate::session::restore(&storage, &mut ui);
        let plan = ui.requested_loop_plan().unwrap();
        let reference = &ui.loop_captures.takes[0];
        assert_eq!(reference.frames, 96_000);
        assert_eq!(reference.sample_rate, 48_000);
        let samples: Vec<_> = (0..reference.frames)
            .map(|frame| [0.000125, -0.00025, -0.0, 0.0005][frame % 4])
            .collect();
        // This is the exact deterministic take from the original fixture,
        // checked against its content-address before exporting anything.
        let raw = woodshed_core::loop_capture::encode_pcm(reference.sample_rate, &samples).unwrap();
        assert_eq!(
            woodshed_core::loop_capture::pcm_digest(&raw),
            reference.digest
        );
        let snapshot = CaptureSnapshot {
            id: reference.id,
            bpm: reference.bpm,
            beats: reference.beats,
            bars: reference.bars,
            seconds: None,
            legacy_clock: true,
            buffer: SampleBuffer::new(samples, reference.sample_rate),
        };
        let mut backend = CpalBackend::offline_for_test();
        backend.restore_loop_captures(vec![snapshot]).unwrap();
        backend.set_loop_plan(&plan).unwrap();
        let (mut backing, rate) = backend.export_backing().unwrap();
        let gold = std::fs::read(gold_path).unwrap();
        for legacy in [true, false] {
            for bar in &mut backing.bars {
                bar.legacy_clock = legacy;
            }
            let mut destination = std::io::Cursor::new(Vec::new());
            let report =
                woodshed_audio::offline::export_song_wav_to(&backing, rate, &mut destination)
                    .unwrap();
            assert_eq!(report.frames, 192_000);
            let bytes = destination.into_inner();
            assert_eq!(
                bytes, gold,
                "accepted 120 BPM WAV differs under legacy={legacy}"
            );
            use std::io::Write;
            let path = output.join(if legacy {
                "legacy-gold.wav"
            } else {
                "canonical-gold.wav"
            });
            std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(path)
                .unwrap()
                .write_all(&bytes)
                .unwrap();
        }
        assert!(backend.capture_source_rate().is_none());
        assert_eq!(backend.output_stream_count(), 0);
        println!(
            "accepted WAV: legacy and canonical each byte-identical; 192000 frames, 48000 Hz; exact original 96000-frame take; no input/output devices"
        );
    }
}

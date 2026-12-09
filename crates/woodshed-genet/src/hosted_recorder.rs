//! Woodshed's Set takes, and guitar loops, as a hosted Hocket project.
//!
//! Hocket owns the audio and its take history: one `ProjectBundle` per
//! persona session, stored by `hocket-project` under a `hocket/<session>/`
//! key prefix in the same sealed backend as the Woodshed session. Woodshed
//! owns placement and timing through `TakeLinks`: which Card a track belongs
//! to, which phrase is active on each Card, and each take's clock.
//!
//! Each Card is one `SelectOne` track. A completed take is appended as a new
//! layer and selected; older takes stay as layers until Purge. Clear removes
//! the selection and the Card's active pointer and keeps the audio. Guitar
//! loops land on one Card-less track the same way.
//!
//! Nothing here touches storage except `open` (load) and `plan_commit`
//! (which returns the batch; the caller applies it with the session).

use std::collections::{BTreeMap, BTreeSet};

use async_trait::async_trait;
use hocket_model::{
    Edit, History, Layer, MediaRef, Phrase, PhraseId, PlaybackMode, ProjectBundle, Session,
    SessionId, Track, TrackColor, TrackId,
};
use hocket_project::media::{InMemoryStore, MediaStore as _, hash_buffer};
use hocket_project::project_store::ProjectStore;
use muniment::{Backend, StoreError, WriteOp};
use woodshed_core::loop_capture::{
    ActiveTake, GuitarTake, MAX_CAPTURE_FRAMES, TakeLink, TakeLinks, TakeTiming,
};
use woodshed_core::loop_plan::LoopSegmentId;

/// The name of the Card-less track guitar loops land on.
pub const GUITAR_TRACK: &str = "Guitar loop";

/// A backend view that keeps every key under one prefix, so Hocket's store
/// (which prunes every `media/` key it did not write) never sees Woodshed's
/// keys or another session's.
pub struct Prefixed<B> {
    inner: B,
    prefix: String,
}

impl<B> Prefixed<B> {
    pub fn new(inner: B, prefix: String) -> Self {
        Self { inner, prefix }
    }

    /// The prefix for one hosted session: `hocket/<32 lowercase hex>/`.
    pub fn for_session(inner: B, session: SessionId) -> Self {
        Self::new(inner, session_prefix(session))
    }

    fn key(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    fn strip(&self, keys: Vec<String>) -> Vec<String> {
        keys.into_iter()
            .filter_map(|key| key.strip_prefix(&self.prefix).map(str::to_owned))
            .collect()
    }

    /// Prefix a batch computed against this view, for the caller to apply on
    /// the inner backend together with its own writes.
    pub fn prefix_ops(&self, ops: Vec<WriteOp>) -> Vec<WriteOp> {
        ops.into_iter()
            .map(|op| match op {
                WriteOp::Put { key, value } => WriteOp::Put {
                    key: self.key(&key),
                    value,
                },
                WriteOp::Delete { key } => WriteOp::Delete {
                    key: self.key(&key),
                },
            })
            .collect()
    }
}

pub fn session_prefix(session: SessionId) -> String {
    format!("hocket/{}/", session.0.simple())
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait(?Send))]
impl<B: Backend + Sync> Backend for Prefixed<B> {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(&self.key(key)).await
    }

    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.inner.put(&self.key(key), bytes).await
    }

    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.inner.delete(&self.key(key)).await
    }

    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        let keys = self.inner.list(&self.key(prefix)).await?;
        Ok(self.strip(keys))
    }

    async fn scan(&self, start: &str, end: &str) -> Result<Vec<String>, StoreError> {
        let keys = self.inner.scan(&self.key(start), &self.key(end)).await?;
        Ok(self.strip(keys))
    }

    async fn apply(&self, ops: &[WriteOp]) -> Result<(), StoreError> {
        let ops = self.prefix_ops(ops.to_vec());
        self.inner.apply(&ops).await
    }

    fn single_owner(&self) -> bool {
        self.inner.single_owner()
    }
}

/// Bundle and links as they were before a staged change, so a failed atomic
/// commit can put the in-memory state back.
pub struct Checkpoint {
    bundle: ProjectBundle,
    links: TakeLinks,
}

/// The hosted Hocket session behind Woodshed's Looper takes.
#[derive(Clone)]
pub struct HostedRecorder {
    bundle: ProjectBundle,
    media: InMemoryStore,
    links: TakeLinks,
    /// Media referenced by the bundle that was missing or unreadable at load.
    unavailable: BTreeSet<MediaRef>,
}

impl Default for HostedRecorder {
    fn default() -> Self {
        Self::fresh(TakeLinks::default())
    }
}

fn empty_session() -> Session {
    Session::new_with_track_count(0, PlaybackMode::SelectOne { active: None })
}

impl HostedRecorder {
    fn fresh(mut links: TakeLinks) -> Self {
        let session = empty_session();
        links.session = session.id;
        Self {
            bundle: ProjectBundle::new(session, History::new()),
            media: InMemoryStore::new(),
            links,
            unavailable: BTreeSet::new(),
        }
    }

    /// Load the bundle `links` names from `backend`, or start an empty one
    /// when `links` names none yet.
    ///
    /// # Errors
    /// The links are invalid, or name a bundle that is absent, unreadable, or
    /// belongs to another session.
    pub fn open<B: Backend + Sync>(backend: B, links: TakeLinks) -> Result<Self, String> {
        links.validate()?;
        if links.session.0.is_nil() {
            return Ok(Self::fresh(links));
        }
        let store = ProjectStore::new(Prefixed::for_session(backend, links.session));
        let loaded = match pollster::block_on(store.load()) {
            Ok(loaded) => loaded,
            Err(hocket_project::project_store::ProjectStoreError::MissingManifest)
                if links.is_empty() =>
            {
                // Nothing was ever saved under this id; keep it for the prefix.
                let mut fresh = Self::fresh(links.clone());
                fresh.bundle.session.id = links.session;
                fresh.links.session = links.session;
                return Ok(fresh);
            },
            Err(error) => return Err(format!("Hocket takes could not be opened: {error}")),
        };
        if loaded.bundle.session.id != links.session {
            return Err("Hocket takes belong to another session.".into());
        }
        let unavailable = loaded.unavailable_media();
        Ok(Self {
            bundle: loaded.bundle,
            media: loaded.media,
            links,
            unavailable,
        })
    }

    /// A link whose phrase is not on its track in the bundle (an interrupted
    /// save on a store without transactions) is kept, and its audio counts
    /// as unavailable until the person clears it.
    fn dangling(&self, track: TrackId, phrase: PhraseId) -> bool {
        let session = &self.bundle.session;
        !(session
            .track(track)
            .is_some_and(|t| t.layers.iter().any(|layer| layer.phrase_id == phrase))
            && session.phrases.contains_key(&phrase))
    }

    pub fn links(&self) -> &TakeLinks {
        &self.links
    }

    pub fn bundle(&self) -> &ProjectBundle {
        &self.bundle
    }

    pub fn media(&self) -> &InMemoryStore {
        &self.media
    }

    pub fn unavailable_media(&self) -> &BTreeSet<MediaRef> {
        &self.unavailable
    }

    /// Frames held across every take, cleared and superseded ones included.
    pub fn held_frames(&self) -> usize {
        self.media.total_frames()
    }

    /// Cards with an active take.
    pub fn active_ids(&self) -> impl Iterator<Item = LoopSegmentId> + '_ {
        self.links.active.iter().map(|active| active.id)
    }

    fn media_of(&self, phrase: PhraseId) -> Option<MediaRef> {
        self.bundle.session.phrases.get(&phrase).map(|p| p.media)
    }

    /// The active take on `id`, when its audio is available.
    pub fn active(&self, id: LoopSegmentId) -> Option<(&[f32], u32, &TakeTiming)> {
        let phrase = self.links.active_phrase(id)?;
        let link = self.links.link(phrase)?;
        if self.dangling(link.track, phrase) {
            return None;
        }
        let timing = &link.timing;
        let buffer = self.media.get(&self.media_of(phrase)?)?;
        Some((&buffer.samples, buffer.sample_rate, timing))
    }

    /// Whether `id` has an active take whose audio is unavailable.
    pub fn active_unavailable(&self, id: LoopSegmentId) -> bool {
        self.links.active_phrase(id).is_some() && self.active(id).is_none()
    }

    /// The selected guitar loop, when its audio is available.
    pub fn active_guitar(&self) -> Option<(&[f32], u32, &GuitarTake)> {
        let take = self.links.active_guitar()?;
        if self.dangling(take.track, take.phrase) {
            return None;
        }
        let buffer = self.media.get(&self.media_of(take.phrase)?)?;
        Some((&buffer.samples, buffer.sample_rate, take))
    }

    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            bundle: self.bundle.clone(),
            links: self.links.clone(),
        }
    }

    /// Put back a checkpoint after a failed commit, dropping media only the
    /// abandoned changes referenced.
    pub fn rollback(&mut self, checkpoint: Checkpoint) {
        self.bundle = checkpoint.bundle;
        self.links = checkpoint.links;
        let kept: BTreeSet<MediaRef> = self
            .bundle
            .session
            .phrases
            .values()
            .map(|p| p.media)
            .collect();
        self.media.retain(|reference| kept.contains(reference));
    }

    /// Refuse a take that would carry the bundle past its frame budget.
    pub fn check_budget(&self, samples: &[f32], rate: u32) -> Result<MediaRef, String> {
        let media = hash_buffer(samples, rate);
        let added = if self.media.get(&media).is_some() {
            0
        } else {
            samples.len()
        };
        if self.held_frames().saturating_add(added) > MAX_CAPTURE_FRAMES {
            return Err("Stored takes have reached their size limit. Use Purge unused takes to drop cleared and replaced takes, then record again.".into());
        }
        Ok(media)
    }

    fn commit(&mut self, edit: Edit, now: u64) {
        self.bundle
            .history
            .commit(edit, &mut self.bundle.session, now);
    }

    fn add_track(&mut self, label: &str, now: u64) -> TrackId {
        let track = Track::new_with_mode(
            label,
            TrackColor::from_palette_index(self.bundle.session.tracks.len()),
            PlaybackMode::SelectOne { active: None },
        );
        let id = track.id;
        self.commit(Edit::AddTrack { track }, now);
        id
    }

    /// The Card's track, added on its first take.
    pub fn track_for(&mut self, id: LoopSegmentId, label: &str, now: u64) -> TrackId {
        let existing = self
            .links
            .links
            .iter()
            .map(|link| (link.id, link.track))
            .find(|(card, track)| *card == id && self.bundle.session.track(*track).is_some());
        match existing {
            Some((_, track)) => track,
            None => self.add_track(label, now),
        }
    }

    fn guitar_track(&mut self, now: u64) -> TrackId {
        let existing = self
            .links
            .guitar
            .iter()
            .map(|take| take.track)
            .find(|track| self.bundle.session.track(*track).is_some());
        existing.unwrap_or_else(|| self.add_track(GUITAR_TRACK, now))
    }

    /// Append audio as the newest layer on `track` and select it.
    fn append(
        &mut self,
        track: TrackId,
        samples: &[f32],
        rate: u32,
        bars: u8,
        bpm: f32,
        now: u64,
    ) -> Result<PhraseId, String> {
        self.check_budget(samples, rate)?;
        let media = self.media.put(samples, rate);
        let phrase = Phrase::new(media, bars, bpm, now);
        let phrase_id = phrase.id;
        let layer = Layer::new(phrase_id);
        let (from, index) = {
            let t = self
                .bundle
                .session
                .track(track)
                .ok_or("The take's Hocket track is missing.")?;
            (t.playback_mode.active_layer(), t.layers.len())
        };
        let to = Some(u16::try_from(index).map_err(|_| "This Card holds too many takes.")?);
        self.commit(
            Edit::AppendLayer {
                track_id: track,
                phrase,
                layer,
            },
            now,
        );
        self.commit(
            Edit::SelectActiveLayer {
                track_id: track,
                from,
                to,
            },
            now,
        );
        Ok(phrase_id)
    }

    /// Accept a completed take as the Card's newest, active take.
    ///
    /// # Errors
    /// The bundle would pass its frame budget, or the timing is invalid.
    pub fn accept_take(
        &mut self,
        id: LoopSegmentId,
        label: &str,
        samples: &[f32],
        rate: u32,
        timing: TakeTiming,
        now: u64,
    ) -> Result<PhraseId, String> {
        timing.validate()?;
        self.check_budget(samples, rate)?;
        let track = self.track_for(id, label, now);
        let phrase = self.append(track, samples, rate, timing.bars, timing.bpm, now)?;
        self.links.links.push(TakeLink {
            id,
            track,
            phrase,
            timing,
        });
        self.links.active.retain(|active| active.id != id);
        self.links.active.push(ActiveTake { id, phrase });
        self.links.active.sort_by_key(|active| active.id);
        Ok(phrase)
    }

    /// Accept a guitar loop as the newest, selected take on its track.
    /// `bars` and `bpm` go to Hocket's phrase (quarter-note tempo).
    ///
    /// # Errors
    /// The bundle would pass its frame budget, or the timing is invalid.
    pub fn accept_guitar(
        &mut self,
        samples: &[f32],
        rate: u32,
        bars: u8,
        bpm: f32,
        timing: TakeTiming,
        now: u64,
    ) -> Result<(PhraseId, usize), String> {
        timing.validate()?;
        self.check_budget(samples, rate)?;
        let track = self.guitar_track(now);
        let phrase = self.append(track, samples, rate, bars, bpm, now)?;
        self.links.guitar.push(GuitarTake {
            track,
            phrase,
            timing,
        });
        self.links.guitar_active = Some(phrase);
        let layer = self
            .bundle
            .session
            .track(track)
            .map_or(0, |t| t.layers.len().saturating_sub(1));
        Ok((phrase, layer))
    }

    /// Silence the Card: deselect its layer and drop its active pointer. The
    /// phrase, its audio and its link stay until Purge.
    pub fn clear(&mut self, id: LoopSegmentId, now: u64) {
        let Some(phrase) = self.links.active_phrase(id) else {
            return;
        };
        self.links.active.retain(|active| active.id != id);
        let Some(track) = self.links.link(phrase).map(|link| link.track) else {
            return;
        };
        let from = self
            .bundle
            .session
            .track(track)
            .and_then(|t| t.playback_mode.active_layer());
        if from.is_some() {
            self.commit(
                Edit::SelectActiveLayer {
                    track_id: track,
                    from,
                    to: None,
                },
                now,
            );
        }
    }

    /// Takes Purge would drop: cleared, replaced and earlier guitar loops.
    pub fn purgeable(&self) -> usize {
        let kept = self.links.active.len() + usize::from(self.links.guitar_active.is_some());
        (self.links.links.len() + self.links.guitar.len()).saturating_sub(kept)
    }

    /// Compact outside history: rebuild the bundle from only the active takes
    /// (and the selected guitar loop), keeping the session id and each kept
    /// track's id, so the storage prefix and every kept link stay valid. Undo
    /// history and every other take are dropped; the next commit prunes their
    /// stored media.
    pub fn purge(&mut self, now: u64) {
        let old = std::mem::replace(
            &mut self.bundle,
            ProjectBundle::new(empty_session(), History::new()),
        );
        let mut session = old.session.clone();
        session.tracks.clear();
        session.phrases.clear();
        self.bundle = ProjectBundle::new(session, History::new());
        let replay = |this: &mut Self, track: TrackId, phrase: PhraseId| {
            let (Some(old_track), Some(old_phrase)) =
                (old.session.track(track), old.session.phrases.get(&phrase))
            else {
                return false;
            };
            let mut fresh = old_track.clone();
            fresh.layers.clear();
            fresh.playback_mode = PlaybackMode::SelectOne { active: None };
            this.commit(Edit::AddTrack { track: fresh }, now);
            this.commit(
                Edit::AppendLayer {
                    track_id: track,
                    phrase: old_phrase.clone(),
                    layer: Layer::new(phrase),
                },
                now,
            );
            this.commit(
                Edit::SelectActiveLayer {
                    track_id: track,
                    from: None,
                    to: Some(0),
                },
                now,
            );
            true
        };
        let active: Vec<ActiveTake> = self.links.active.clone();
        let mut kept_links = Vec::new();
        let mut kept_active = Vec::new();
        for take in active {
            let Some(link) = self.links.link(take.phrase).cloned() else {
                continue;
            };
            if replay(self, link.track, link.phrase) {
                kept_links.push(link);
                kept_active.push(take);
            }
        }
        let mut kept_guitar = Vec::new();
        if let Some(take) = self.links.active_guitar().cloned() {
            if replay(self, take.track, take.phrase) {
                kept_guitar.push(take);
            }
        }
        self.links.guitar_active = kept_guitar.first().map(|take| take.phrase);
        self.links.guitar = kept_guitar;
        self.links.links = kept_links;
        self.links.active = kept_active;
        let kept: BTreeSet<MediaRef> = self
            .bundle
            .session
            .phrases
            .values()
            .map(|p| p.media)
            .collect();
        self.media.retain(|reference| kept.contains(reference));
        self.unavailable
            .retain(|reference| kept.contains(reference));
    }

    /// Write the bundle and its available media as a standalone `.hock`
    /// archive at `path`, which must not exist yet. A copy: edits made in
    /// standalone Hocket do not come back.
    ///
    /// # Errors
    /// The archive cannot be created or written.
    pub fn export_hock(&self, path: &std::path::Path) -> Result<(), String> {
        if path.exists() {
            return Err(format!("{} already exists.", path.display()));
        }
        let backend = muniment::ZipBackend::open(path).map_err(|error| error.to_string())?;
        let store = ProjectStore::new(backend);
        let ops = pollster::block_on(store.plan_save(
            &self.bundle,
            &self.media,
            &BTreeMap::new(),
            &self.unavailable,
        ))
        .map_err(|error| error.to_string())?;
        pollster::block_on(store.backend().apply(&ops)).map_err(|error| error.to_string())
    }

    /// The bundle's save batch, prefixed for the inner backend. The caller
    /// applies it in one batch with the Woodshed session that links to it.
    ///
    /// # Errors
    /// The bundle is invalid or a new take's audio is missing.
    pub fn plan_commit<B: Backend + Sync>(
        &self,
        backend: B,
        pre_encoded: &BTreeMap<MediaRef, Vec<u8>>,
    ) -> Result<Vec<WriteOp>, String> {
        self.links.validate()?;
        let prefixed = Prefixed::for_session(backend, self.links.session);
        if self.links.is_empty() {
            // Nothing links here any more, and an empty link set is not saved,
            // so the next open starts a new session: remove this one's keys.
            let keys = pollster::block_on(prefixed.list(""))
                .map_err(|error| format!("Hocket takes could not be listed: {error}"))?;
            let deletes = keys
                .into_iter()
                .map(|key| WriteOp::Delete { key })
                .collect();
            return Ok(prefixed.prefix_ops(deletes));
        }
        let store = ProjectStore::new(prefixed);
        let ops = pollster::block_on(store.plan_save(
            &self.bundle,
            &self.media,
            pre_encoded,
            &self.unavailable,
        ))
        .map_err(|error| format!("Hocket takes could not be prepared for storage: {error}"))?;
        Ok(store.backend().prefix_ops(ops))
    }
}

#[cfg(test)]
mod tests;

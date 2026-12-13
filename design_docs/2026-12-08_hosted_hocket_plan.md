# Hocket owns Woodshed's Looper takes

**Date:** 2026-12-08
**Status (2026-12-13):** steps 1–7 implemented. Desktop crash atomicity
falls short of the decision below; standalone playback and physical capture
remain unqualified. The design below records the intended contract; see
[implementation notes](#implementation-notes) for deviations.
**Decided:** markik, 2026-12-08:
- When Woodshed hosts Hocket, Hocket owns the takes and Woodshed links to them. One data model in every host.
- Hocket bundle writes and Woodshed session replacement commit in one atomic `muniment::Backend::apply` batch.
- `hocket-project` trusts existing content-addressed media keys on save (verifying on load) and splits WavPack encoding from backend writes so encoding stays on `codec_worker`.
- `TakeLinks` keeps one `TakeLink` per phrase plus one active-phrase pointer per Card; Clear removes the active pointer while keeping the phrase and its timing in the bundle and exports.
- Total bundle frames stay bounded by `MAX_CAPTURE_FRAMES`; past the budget, new takes are refused with a notice. Purge compacts outside history by rebuilding the bundle from only the active takes (dropping cleared and superseded takes along with earlier undo states).
## Findings and progress, 2026-12-13

`woodshed-genet/src/hosted_recorder.rs` owns the hosted bundle. Card takes
are layers, guitar loops use a separate track, and legacy PCM companions
are migration inputs. `music-domain/src/capture.rs` owns `TakeLinks`.
[Setup links](2026-12-12_card_setup_link_plan.md) are independent.

- **Crash consistency:** one batch is submitted. Desktop writes Hocket
  records, then the session, then deletions. A crash can leave an ahead
  manifest or unreferenced data. In-memory rollback after a reported error
  is not durable atomicity. Keep the original all-or-nothing criterion
  open until interruption at each boundary reopens a consistent old or
  new session with its corresponding media.
- **Missing media:** hosted saves can preserve already-unavailable
  references. Standalone [project save](../crates/hocket-project/src/project_store.rs)
  still passes an empty allowance. Preserve existing missing references
  without admitting newly missing recordings when closing this gap.
- **Export:** the software round trip exercises project loading. The
  [standalone check](2026-12-07_hands_on_checks.md#6-woodshed-takes-open-in-hocket-mac-first-any-os)
  additionally requires audible playback and reopening Woodshed.

## Relationship to authored transitions, 2026-12-13

[Pair rehearsal and recording](2026-12-13_practice_transitions_plan.md#pair-rehearsal-history-and-recordings)
is Woodshed placement work. D15 keeps the insertion and flags affected
takes and arrangements for realignment. Neither fitted edits nor inserted
time change an existing take's media or clock. Existing Card and guitar
links do not identify a recording across a pair of Cards.

## The split

- **Hocket owns** the audio and its take history: one `ProjectBundle` (session, history) per Woodshed persona session, stored through `hocket-project::ProjectStore`. One `Track` per `LoopSegmentId` (Set + Card), in `PlaybackMode::SelectOne { active: None }`. Each completed take is an `Edit::AppendLayer` followed by `Edit::SelectActiveLayer` to the new layer. Older takes stay as layers until Purge, so per-Card take history comes free.
- **Woodshed owns** placement, active selection for overview/admission, and timing: which Card a track belongs to, which phrase is active on each Card, and each take's clock (bpm, beats, bars, seconds, clock policy). `TakeTiming` is authoritative for Woodshed playback (for `seconds-v1` takes, `bars == 0` so Hocket's `Phrase.length_bars` is `0`, which Hocket does not read for scheduling). Woodshed's output runtime keeps scheduling playback and plays the active layer's media for each Card.
- **Atomic custody**: both the Hocket bundle and the Woodshed session live in the same `SealedBackend`. Durable takes require an unlocked, sealed persona (`PracticeSeal::Sealed`), matching existing behavior; unsealed sessions refuse durable saves rather than writing plaintext.
- Overdub stays in Woodshed's processor. A completed overdub take already contains the mix, so it is a new layer like any other, and `SelectOne` is correct for both replace and overdub.

## Out of scope

- Engine unification. Woodshed plays takes in Set order with synth backing. Hocket's engine plays concurrent loops. They solve different scheduling problems. `hocket-engine` stays in `ports/hocket`.
- Saved-song bar takes (`RecorderTarget::SavedBar`). They are transient today and stay so.
- Live editing of the same session from two processes. Step 6 is a one-way export.
- Undo UI for takes in Woodshed. The history records edits; wiring undo is later work.

## Steps

### 1. Delete the old looper

`crates/woodshed-audio/src/looper.rs` (the one-bar `Looper`) is exported and used nowhere.

- Delete `looper.rs`, the `mod looper;` and `pub use looper::Looper;` lines in `crates/woodshed-audio/src/lib.rs`, and the intra-doc link to `crate::Looper` in `song.rs`'s module docs (reword that sentence without it).
- Check: `cargo check -p woodshed-audio --all-targets` and `cargo doc -p woodshed-audio --no-deps` with no broken-link warnings.

Commit on its own.

### 2. Link types in `music-domain`

In `crates/music-domain/src/capture.rs`, beside `LoopCaptureRef`, add (illustrative; serde derives matching `LoopCaptureRef`):

```rust
/// Woodshed's timing for one Hocket-owned take. Placement, not audio.
pub struct TakeTiming {
    pub bpm: f32,
    pub beats: u8,
    pub bars: u8,
    pub seconds: Option<f64>,
    pub clock: Option<String>,
}

/// Links one Card occurrence to a phrase in the hosted Hocket session.
pub struct TakeLink {
    pub id: LoopSegmentId,
    pub track: [u8; 16],   // hocket TrackId uuid bytes; music-domain does not depend on hocket-model
    pub phrase: [u8; 16],  // hocket PhraseId uuid bytes
    pub timing: TakeTiming,
}

/// The currently active phrase for one Card. Absent after Clear.
pub struct ActiveTake {
    pub id: LoopSegmentId,
    pub phrase: [u8; 16],  // hocket PhraseId uuid bytes
}

pub struct TakeLinks {
    pub version: u32,          // start at 1
    pub session: [u8; 16],     // hocket SessionId uuid bytes
    pub links: Vec<TakeLink>,
    pub active: Vec<ActiveTake>,
}
```

Use `Vec<ActiveTake>` rather than a map keyed by `LoopSegmentId` so JSON serialization stays valid.

`TakeLinks::validate()` refuses:
- unsupported `version` (anything other than `1`);
- an all-zero `session` when `links` or `active` is non-empty;
- more than `MAX_CAPTURE_TAKES * 8` links;
- any `LoopSegmentId` with an unassigned Set or Card ID;
- two links with the same `phrase`;
- two `active` entries with the same `id`;
- an `active` entry whose `(id, phrase)` does not appear in `links`;
- a link whose `timing` fails the same bpm/beats/bars/seconds/clock checks that `LoopCaptureRef` already applies (factor those checks into a shared private fn rather than copying them; frame-count matching against `seconds` remains where frame count is known).

Add `is_empty()` (`links.is_empty() && active.is_empty()`) for `skip_serializing_if`.

`music-domain` has no `uuid` dependency; keep the byte arrays and convert at the Woodshed boundary.

Tests in the same module: round-trip, duplicate phrase refused, duplicate active Card refused, dangling active pointer refused, bad timing refused, empty is skipped.

### 3. Persisted session field

In `crates/woodshed-core/src/storage/session.rs`, add `recorder_links: TakeLinks` next to `loop_captures` (`#[serde(default, skip_serializing_if = "TakeLinks::is_empty")]`). Give it an owner in `storage/partition.rs` (authored, like `loop_captures`). Keep `loop_captures`: it is read only by migration (step 5) and shrinks to empty as takes migrate.

### 4. `hocket-project` save split and atomic ops

In `crates/hocket-project/src/project_store.rs`:

1. **Split encode from write.** Expose a pure encoding function (e.g. `encode_media_buffer(samples: &[f32], sample_rate: u32) -> Result<(MediaRef, Vec<u8>), ProjectStoreError>`) so hosts can run WavPack encoding on a pure codec lane with zero storage or custody access.
2. **Trust existing content-addressed keys on save.** Instead of fetching and decoding every stored `.wv` blob on every save, list `media/` once (already done for pruning) and skip `WriteOp::Put` for any `media/<hash>.wv` key already present. Integrity continues to be verified on `load` via `decode_media` and `hash_buffer`. Update `save_heals_a_corrupt_existing_media_blob` (or move healing to an explicit repair/verify call if needed) so the test suite matches the new contract.
3. **Return `WriteOp`s for atomic host commits.** Add `ProjectStore::plan_save(&self, bundle, media, pre_encoded) -> Result<Vec<WriteOp>, ProjectStoreError>` (accepting a map of already-encoded `MediaRef -> Vec<u8>` bytes and falling back to encoding any uncached new media) that validates the bundle, computes the `Put`/`Delete` ops (including `media/` pruning, `meta.json`, and `manifest.cbor`), and returns them without calling `backend.apply`. Implement `ProjectStore::save` in terms of `plan_save` + `backend.apply`.
4. **Missing or corrupt media resilience.** Allow `plan_save` to tolerate `MediaRef`s that were already absent at load time (passed via an `allowed_missing: &BTreeSet<MediaRef>` set, or equivalent) so one missing blob does not block every subsequent take from saving, while still rejecting newly added phrases whose media is missing. On `load`, record corrupt blobs alongside `missing_media` (e.g. `unreadable_media` or an unavailable set) rather than failing the entire bundle open, so unavailable takes remain visible and retained until the user clears or purges them.

Tests in `hocket-project`: `plan_save` skips re-encoding existing media keys, uses pre-encoded bytes without re-encoding, prunes unreferenced media, and preserves already-missing references without blocking new takes.

### 5. The hosted Hocket store in `woodshed-genet`

Add `crates/woodshed-genet/src/hosted_recorder.rs` (and add `hocket-model` and `hocket-project` to `woodshed-genet`'s dependencies; both are already root workspace deps).

**Prefixed backend.** `ProjectStore::plan_save` lists `media/` and deletes every key it did not just write. It must never see Woodshed's keys. Add `struct Prefixed<B> { inner: B, prefix: String }` implementing `muniment::Backend`:
- Prefix every key in `get`, `put`, `delete`, `list` (strip prefix from results), `scan` (prefix both `start` and `end`, strip prefix from results), and `apply` (prefix every key inside `WriteOp::Put` and `WriteOp::Delete`).
- Delegate `single_owner()` to `self.inner.single_owner()`.
- Provide `prefix_ops(&self, ops: Vec<WriteOp>) -> Vec<WriteOp>` so Woodshed can combine Hocket's prefixed `WriteOp`s with Woodshed's own session `WriteOp::Put` in a single atomic `inner.apply(&combined)` call.
- Prefix: `format!("hocket/{}/", hex(take_links.session))` (32 lowercase hex chars derived from `TakeLinks.session`, never from `LoopCaptureManifest.namespace`). Wrap the same `SealedBackend` that capture companions use today, so the Hocket bundle and media are sealed per persona.
- Tests: a save through `Prefixed` leaves an unrelated key under the same inner backend untouched; `list` and `scan` return only prefixed keys, stripped; `apply` prefixes all ops.

**`HostedRecorder`.** Owns `ProjectBundle`, `InMemoryStore` of loaded media, `TakeLinks`, and the set of unavailable `MediaRef`s reported by `load`. API:

- `open(store, links) -> Result<Self, String>`: if `links.session` is non-zero, load the bundle from `ProjectStore`; otherwise create a fresh `Session::new_with_track_count(0, PlaybackMode::SelectOne { active: None })` with `History::new()` and record `links.session = session.id.0.into_bytes()`.
- `track_for(id: LoopSegmentId, label: &str) -> TrackId`: find the track from an existing `TakeLink` for `id`, or commit `Edit::AddTrack { track: Track::new_with_mode(label, color, PlaybackMode::SelectOne { active: None }) }`.
- `accept_take(id, label, samples, rate, timing, now) -> Result<(), String>`:
  - Check the total-frames budget: sum frames across all unique `MediaRef`s in `InMemoryStore` plus the new take (if its hash is not already present). If the total exceeds `MAX_CAPTURE_FRAMES`, refuse the take with a notice telling the user to Purge old takes.
  - Put media into `InMemoryStore`, build `Phrase::new(media, timing.bars, timing.bpm, now)`, commit `Edit::AppendLayer { track_id, phrase, layer }` then `Edit::SelectActiveLayer { track_id, from, to: Some(new_index as u16) }`, push a `TakeLink`, and set/replace the Card's `ActiveTake` in `TakeLinks.active`.
- `clear(id)`: commit `Edit::SelectActiveLayer { track_id, from, to: None }` on that Card's track and remove `id` from `TakeLinks.active`. The phrase and its `TakeLink` remain in the bundle and in exports. Update the Clear control's tooltip/status text to state that Clear silences the Card while keeping the audio until Purge.
- `purge(&mut self)`: compaction outside history. Ask the person to confirm first, since it drops take history and undo. Build a fresh `Session::new_with_track_count(0, PlaybackMode::SelectOne { active: None })` (preserving `session.id` so the storage prefix stays stable) and `History::new()`, replay only the takes currently listed in `TakeLinks.active` (one `AddTrack`, `AppendLayer`, `SelectActiveLayer` per active Card). Each replayed `AddTrack` reuses the Card's existing `TrackId` and label (clone the old `Track` with its layers and selection emptied, not `Track::new_with_mode`), so every kept `TakeLink.track` still names a live track, retain only those `MediaRef`s in `InMemoryStore`, and retain only the corresponding entries in `TakeLinks.links`. Earlier undo states and all cleared or superseded takes are dropped; the next atomic save prunes their `media/*.wv` keys. Expose a **Purge unused takes** command in the Looper UI and reference it in the budget-exceeded notice.
- `active(id) -> Option<(&[f32], u32, &TakeTiming)>`: return the active layer's media slice, sample rate, and timing from `InMemoryStore` and `TakeLinks` (avoiding per-admission `Vec` clones until copied into a `SampleBuffer` for the audio thread).
- `plan_commit(prefixed_store, pre_encoded, session_key, session_bytes) -> Result<Vec<WriteOp>, String>`: call `ProjectStore::plan_save`, prefix the returned ops, append `WriteOp::Put { key: session_key, value: session_bytes }`, and return the single atomic batch for the control thread to pass to `inner.apply`.

**Off-thread encoding.** Keep `codec_worker`'s contract intact ("No device, storage, UI or custody keys cross it"). `codec_worker` runs `hocket_project::encode_media_buffer` for newly captured takes and returns `PreparedMedia` to the control thread, which builds and applies the atomic `WriteOp` batch.

### 6. Switch the Looper over, with migration

In `crates/woodshed-genet/src/capture_persistence.rs` and its callers in `audio.rs` / `sync.rs`:

- **Ownership**: `HostedRecorder` is the durable custody owner of takes and `TakeLinks`; `CpalBackend` holds admitted playback buffers for active Cards. `capture_persistence.rs` keeps its existing session-reset (`begin_session`), pending-publication, save-before-close (`preserve_request`), and backpressure machinery, driving `codec_worker` for encoding and `HostedRecorder::plan_commit` for atomic publication.
- A completed Set take goes to `HostedRecorder::accept_take` instead of encoding a Woodshed companion and appending a `LoopCaptureRef`.
- `RecorderCommand::ClearCard` calls `HostedRecorder::clear` and clears the Card's admitted buffer in `CpalBackend`.
- Backing admission reads each active Card's take from `HostedRecorder::active` instead of decoding a companion.
- `woodshed-core/src/session_overview.rs`'s `LoopTake` artifacts read from `recorder_links.active` (one artifact per Card with an active take; keep the existing "Set no longer available" wording for links whose Set is gone).

**Migration**, on session open, for a session with non-empty `loop_captures`:

1. Decode each entry of `loop_captures` with the existing `decode_capture`.
2. For each decoded take, stage `accept_take` with the ref's timing (copy `bpm`, `beats`, `bars`, `seconds`, `clock`) and `now` (refs carry no capture time), and remove that entry from `loop_captures`.
3. Commit the Hocket bundle and the updated Woodshed session (with the migrated entries removed from `loop_captures` and added to `recorder_links`) in **one atomic `apply` batch**. Because both land together or neither does, a crash cannot leave duplicate unlinked phrases or re-migrate already-migrated takes.
4. On failure (missing or corrupt companion), leave the entry in `loop_captures`. Existing behavior for unavailable takes stays: shown, retained, cleared only by the person.

Do not delete migrated companions in this step. Leave them for one release; removing them is a follow-up once a real session has migrated.

Tests (extend the existing capture persistence tests and `scenario/mixed_looper.rs`):

- Record a take, reopen: the take plays, `loop_captures` is empty, `recorder_links.active` and `recorder_links.links` each have one entry, and the Hocket bundle has one track with one layer and an active selection.
- Record twice on one Card: two layers, second active; two `TakeLink`s, one `ActiveTake`.
- Clear: Hocket active is `None`, `recorder_links.active` drops the Card, both phrases and their `TakeLink`s remain in the bundle, and overview shows no take for that Card.
- Budget and Purge: exceeding `MAX_CAPTURE_FRAMES` refuses a new take with a notice; Purge drops cleared and superseded takes, shrinks the bundle, `InMemoryStore`, and `TakeLinks.links`, prunes unused `media/*.wv` keys on save, and frees budget for new takes.
- Unsealed persona: refuses durable save and retains live takes in memory.
- Migration: a session with two good refs and one missing companion opens with two links/active takes and one retained legacy ref; a second open does no further work.
- Atomic failure: a failed `apply` leaves neither the Hocket bundle nor the persisted session changed, and retains the live take.

### 7. Open in Hocket (one-way export)

Add a Looper menu command **Export to Hocket…** that writes the hosted bundle and its media to a `.hock` file through `ProjectStore<muniment::ZipBackend>`, using the existing save dialog path. Track names are Card labels, so the file is readable in standalone Hocket. Note that standalone Hocket plays all tracks with an active layer simultaneously, so the export is a multi-track snapshot of the session's Cards rather than sequential Set playback. The export is a copy; edits in standalone Hocket do not come back.

Test: export, then `ProjectStore::load` on the zip returns the same session and no `missing_media`.

## Findings

- **2026-12-08 (review against live tree):**
  - `crates/woodshed-audio/src/looper.rs` is exported in `lib.rs:56` and referenced only in `song.rs:6` doc comments and its own unit tests.
  - `LoopCaptureManifest.namespace` is created on first take and reset to `None` when takes go empty (`crates/woodshed-genet/src/capture_persistence.rs:481-509`), so Hocket's storage prefix must derive from `TakeLinks.session` instead.
  - `muniment::Backend` requires `get`, `put`, `delete`, `list`, `scan`, and `apply`, with defaulted `transact` and `single_owner`.
  - `hocket-project::ProjectStore::save` currently fetches and decodes every existing media blob on every save (`crates/hocket-project/src/project_store.rs:162-171`) and refuses to save when any referenced blob is missing.
  - `crates/woodshed-genet/src/capture_persistence/codec_worker.rs:1` forbids storage and custody keys on the codec lane; encoding must stay split from backend writes.
  - `crates/woodshed-core/src/session_overview.rs` has no access to Hocket state, so `TakeLinks.active` is needed for overview to reflect Clear.

## Progress

- **2026-12-08:** Plan drafted and revised with code-review findings and design rulings (atomic commit, frame budget + Purge compaction, `hocket-project` encode/write split, `TakeLinks.active`).
- **2026-12-09:** Steps 1 to 7 implemented on `main`. Owed: the hands-on `.hock` check on the Mac, and GUI and hardware runs.

## Implementation notes

- **2026-12-09, steps 1 to 4** (commits 8785f6a1, 01fce559, 68f6b89e):
  - `music-domain` already depends on `hocket-model` (it re-exports `ProjectBundle`), so `TakeLink`, `ActiveTake` and `TakeLinks` use Hocket's typed `SessionId`, `TrackId` and `PhraseId` instead of `[u8; 16]`. They serialize as UUID strings; a nil `SessionId` means no session yet. The prefix in step 5 is the session UUID as 32 lowercase hex chars (`Uuid::simple`).
  - `WoodshedCandidate` gained `take_links`, validated under both admissions, so a bad link refuses the session the same way a bad legacy ref does.
  - `plan_save(bundle, media, pre_encoded, allowed_missing)` takes plain `BTreeMap`/`BTreeSet` references. Pre-encoded bytes are trusted as given; only the fallback encode re-checks the in-memory hash.
  - Save no longer heals a corrupt stored blob. `ProjectStore::repair_media(media, bundle)` does that explicitly, and the old heal test now covers it.
  - `LoadedProject` gained `unreadable_media` and `unavailable_media()`. Standalone Hocket passes both sets to its recorder as missing, so a project with a corrupt blob now opens with that layer silent instead of failing to open. Its own save still passes no `allowed_missing`, so such a project opens but will not save until the layer is removed; plumbing the recorder's missing set into its save command is a follow-up.
- **Review fixes folded in (2026-12-09):** Purge keeps each Card's `TrackId` so `TakeLink.track` stays valid, and asks for confirmation. Two review points stay open and are noted, not changed: the bundle budget reuses `MAX_CAPTURE_FRAMES` (about 6.3 minutes at 44.1 kHz for all takes, cleared ones included, which is the same total the legacy manifest already enforced); and a legacy ref refused for budget during migration stays in `loop_captures` and is retried on each open.
- **Decided 2026-12-09 (markik, card): guitar loops get their own Card-less track in the hosted bundle.** `TakeLinks` gains `guitar: Vec<GuitarTake>` (track, phrase, `TakeTiming`) and `guitar_active: Option<PhraseId>`, sharing the phrase-uniqueness check with Card links. `HostedRecorder::accept_guitar` appends to one `Guitar loop` track and selects the new layer, with no session-wide `SetBpm`/`SetTimeSignature`/`SetBarsPerPhrase` edits. Hocket's phrase gets the loop's bars and a quarter-note tempo (`guitar_bpm * 4 / beat_unit`, the review's compound-meter fix); Woodshed's `TakeTiming` for it is a `seconds-v1` clock with the exact duration, since `TakeTiming` has no beat unit. Purge keeps the selected guitar loop. R7's in-memory `GuitarLoops` recorder goes away, so guitar loops are sealed, persisted and exported with Card takes and reset with the persona session. (Superseded in steps 6 and 7: the plaintext WAV copy in Ringdown's `loops/` folder is now removed once read.)
- **Step 5 (2026-12-09):** `SessionStore::try_save_batch(contents, ops)` commits extra ops and the session slot in one `apply`, with the same readback and write-error bookkeeping as `try_save`; `plan_commit` returns only the Hocket ops. `InMemoryStore` gained `retain`, `iter` and `total_frames`. `HostedRecorder` adds `checkpoint`/`rollback` so a failed batch restores the in-memory bundle and links. When Purge leaves no links, `plan_commit` deletes the session's whole prefix, since an empty `TakeLinks` is not saved and the next take starts a new session id. `open` refuses links that name tracks or phrases the bundle lacks (relaxed in step 6). Overview shows `recorder_links.active` (with `TakeTiming` seconds) alongside unmigrated legacy refs; `UiState` carries `recorder_links` and `stored_take(id)`.
- **Steps 6 and 7 (2026-12-09):**
  - The desktop `FsBackend::apply` writes files in order and is not a transaction, so step 6's "one atomic apply" holds only on the memory and IndexedDB stores. `try_save_batch` orders puts as Hocket records first, then the session slot, then deletes, so a crash leaves at worst unreferenced media or a Hocket manifest ahead of the session. Two consequences: `HostedRecorder::open` no longer refuses links that name absent tracks or phrases; such takes open as unavailable and are kept until cleared. And a crash between the Hocket manifest and the session during migration can leave one extra unlinked migration layer, which Purge removes.
  - `FsBackend` gained a strict `hocket/<session>/` slot (`manifest.cbor`, `meta.json`, `media/<blake3>.wv`, lowercase hex only); anything else under `hocket/` is refused. Without it every desktop save failed.
  - The Hocket ops ride with the session save only when hosted state changed (new take, clear, purge, guitar loop, pending migration); otherwise the save is the plain `try_save` it was.
  - Admission refuses two takes for the same Set/Card in one batch. Takes still backed by a legacy companion do not block close while their migration is pending. Unavailable legacy refs keep their frames in the budget until cleared.
  - Card takes are encoded on the codec worker lane; guitar loops are encoded on the control thread by `plan_save`'s fallback, since they arrive outside the recorder.
  - Purge asks for confirmation in the Looper. "Export to Hocket…" stages the zip in a temporary folder beside the destination and renames it into place, refusing destinations inside the persona store.
  - The guitar loop's plaintext staging copy beside Ringdown's settings is deleted once read (success or failure), so the only durable copy is the sealed one in the persona's bundle. A loop not yet saved when the persona switches is dropped with the old session, not carried over; fetch it again from the guitar. The 7/8 tempo fix and the removal of session-wide tempo, meter and bar edits on a failed import (Ringdown review finding 13) landed in step 5.
  - Standalone Hocket's save still passes no `allowed_missing` (unchanged from step 4).

## Done when

- Steps 1 to 7 are committed to `main`, each with its focused checks passing.
- `cargo test -p music-domain -p hocket-project -p woodshed-core -p woodshed-genet` passes, plus `cargo check` in `ports/hocket` (nothing there should change, but it shares the Hocket crates).
- A `.hock` exported from Woodshed opens in `hocket-genet` and plays (manual check on the Mac; record it in `2026-12-07_hands_on_checks.md`).
- `DOC_README.md` lists this plan, and the "Shared recorder boundary" paragraph in `2026-11-03_audio_ports_rehome_plan.md` says that Hocket now owns Woodshed's Set takes and Woodshed owns their placement and timing.

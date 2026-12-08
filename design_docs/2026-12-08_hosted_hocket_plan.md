# Hocket owns Woodshed's Looper takes

**Date:** 2026-12-08
**Status:** ready for implementation.
**Decided:** markik, 2026-12-08: when Woodshed hosts Hocket, Hocket owns the takes and Woodshed links to them. One data model in every host.
**Implementer:** handed to Codex. Claude reviews the result against this plan.

## Why

Woodshed's Looper already draws Hocket's surface (`hocket-views::projected_surface`) and uses Hocket's action rules (`hocket-recorder::host_policy`), but the takes are Woodshed data: `PersistedSession.loop_captures` (a `LoopCaptureManifest`) plus sealed PCM companions, handled by `woodshed-genet/src/capture_persistence.rs`. Standalone Hocket keeps a `Session` + `History` in a `.hock` project. The same widget therefore has two backing models. After this plan, a Woodshed take is a Hocket `Phrase` on a Hocket `Track` in a Hocket `ProjectBundle`, and Woodshed keeps only a link from each Card to it.

## The split

- **Hocket owns** the audio and its take history: one `ProjectBundle` (session, history) per Woodshed persona session, stored through `hocket-project::ProjectStore`. One `Track` per `LoopSegmentId` (Set + Card), in `PlaybackMode::SelectOne`. Each completed take is an `Edit::AppendLayer` followed by `Edit::SelectActiveLayer` to the new layer. Older takes stay as layers, so per-Card take history comes free.
- **Woodshed owns** placement and timing: which Card a track belongs to, and each take's clock (bpm, beats, bars, seconds, clock policy). Woodshed's output runtime keeps scheduling playback. It plays the active layer's media for each Card.
- Overdub stays in Woodshed's processor. A completed overdub take already contains the mix, so it is a new layer like any other, and `SelectOne` is correct for both replace and overdub.

## Out of scope

- Engine unification. Woodshed plays takes in Set order with synth backing. Hocket's engine plays concurrent loops. They solve different scheduling problems. `hocket-engine` stays in `ports/hocket`.
- Saved-song bar takes (`RecorderTarget::SavedBar`). They are transient today and stay so.
- Live editing of the same session from two processes. Step 6 is a one-way export.
- Undo UI for takes in Woodshed. The history records edits; wiring undo is later work.
- Purging old takes. See step 4's note on Clear.

## Steps

### 1. Delete the old looper

`crates/woodshed-audio/src/looper.rs` (the one-bar `Looper`) is exported and used nowhere.

- Delete `looper.rs`, the `mod looper;` and `pub use looper::Looper;` lines in `crates/woodshed-audio/src/lib.rs`, and the intra-doc link to `crate::Looper` in `song.rs`'s module docs (reword that sentence without it).
- Check: `cargo check -p woodshed-audio --all-targets` and `cargo doc -p woodshed-audio --no-deps` with no broken-link warnings.

Commit on its own.

### 2. Link types in `music-domain`

In `crates/music-domain/src/capture.rs`, beside `LoopCaptureRef`, add (serde derives matching `LoopCaptureRef`):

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

pub struct TakeLinks {
    pub version: u32,          // start at 1
    pub session: [u8; 16],     // hocket SessionId uuid bytes
    pub links: Vec<TakeLink>,
}
```

`TakeLinks::validate()` refuses: more than `MAX_CAPTURE_TAKES * 8` links; two links with the same `phrase`; a link whose `timing` fails the same bpm/beats/bars/seconds/clock checks that `LoopCaptureRef` already applies (factor those checks into a shared private fn rather than copying them). Add `is_empty()` for `skip_serializing_if`.

`music-domain` has no `uuid` dependency; keep the byte arrays and convert at the Woodshed boundary.

Tests in the same module: round-trip, duplicate phrase refused, bad timing refused, empty is skipped.

### 3. Persisted session field

In `crates/woodshed-core/src/storage/session.rs`, add `recorder_links: TakeLinks` next to `loop_captures` (`#[serde(default, skip_serializing_if = "TakeLinks::is_empty")]`). Give it an owner in `storage/partition.rs` (authored, like `loop_captures`). Keep `loop_captures`: it is read only by migration (step 5) and shrinks to empty as takes migrate.

### 4. The hosted Hocket store in `woodshed-genet`

Add `woodshed-genet/src/hosted_recorder.rs` (and add `hocket-model` and `hocket-project` to `woodshed-genet`'s dependencies; both are already root workspace deps).

**Prefixed backend.** `ProjectStore::save` lists `media/` and deletes every key it did not just write. It must never see Woodshed's keys. Add `struct Prefixed<B> { inner: B, prefix: String }` implementing `muniment::Backend` by prepending `prefix` on every key in `get`/`put`/`list`/`write` and stripping it from `list` results. Prefix: `hocket/` + the persona session's namespace (the same namespace string `LoopCaptureManifest` uses; validate it with `validate_namespace`). Wrap the same `SealedBackend` that capture companions use today, so the Hocket bundle and media are sealed per persona. Test: a save through `Prefixed` leaves an unrelated key under the same inner backend untouched; a `list` returns only prefixed keys, stripped.

**`HostedRecorder`.** Owns `ProjectBundle`, an `InMemoryStore` of loaded media, and `TakeLinks`. API:

- `open(store) -> Result<Self, String>`: load the bundle, or create a fresh `Session::new_with_track_count(0, PlaybackMode::SelectOne)` with a new `History`.
- `track_for(id: LoopSegmentId, label: &str) -> TrackId`: find the link's track, or commit `Edit::AddTrack` with a `SelectOne` track named after the Card label.
- `accept_take(id, label, samples, rate, timing, now) -> Result<(), String>`: put media, build `Phrase::new(media, timing.bars, timing.bpm, now)`, commit `AppendLayer` then `SelectActiveLayer { to: Some(new_index) }`, push a `TakeLink`.
- `clear(id)`: commit `SelectActiveLayer { to: None }` on that Card's track. **Behavior change:** today Clear deletes the companion. After this, Clear only stops the take playing; its audio stays in the project. Say so in the Clear control's tooltip or status text.
- `active(id) -> Option<(Arc<Vec<f32>>, u32, &TakeTiming)>`: the active layer's media and its link's timing.
- `save(store)`: `ProjectStore::save`, then the caller commits the session with the new `recorder_links`. Order matters: bundle and media first, session reference last, as `capture_persistence.rs` already does for companions ("Session replacement is the commit point").

Run saves off the UI thread the way `capture_persistence.rs`'s `codec_worker` does today. Reuse that worker rather than adding a second one.

### 5. Switch the Looper over, with migration

In `capture_persistence.rs` and its callers in `audio.rs` / `sync.rs`:

- A completed Set take goes to `HostedRecorder::accept_take` instead of encoding a Woodshed companion and appending a `LoopCaptureRef`.
- `RecorderCommand::ClearCard` calls `HostedRecorder::clear`.
- Backing admission reads each Card's take from `HostedRecorder::active` instead of decoding a companion.
- `session_overview.rs`'s `LoopTake` artifacts read from `recorder_links` (one artifact per Card with an active take; keep the existing "Set no longer available" wording for links whose Set is gone).

**Migration**, on session open, per entry of `loop_captures`:

1. Decode the companion with the existing `decode_capture`.
2. On success, `accept_take` with the ref's timing (copy `bpm`, `beats`, `bars`, `seconds`, `clock`) and `now` (refs carry no capture time).
3. After the bundle save succeeds, remove that entry from `loop_captures` and commit the session.
4. On failure (missing or corrupt companion), leave the entry in `loop_captures`. Existing behavior for unavailable takes stays: shown, retained, cleared only by the person.

Do not delete migrated companions in this step. Leave them for one release; removing them is a follow-up once a real session has migrated.

Tests (extend the existing capture persistence tests and `scenario/mixed_looper.rs`):

- Record a take, reopen: the take plays, `loop_captures` is empty, `recorder_links` has one link, the Hocket bundle has one track with one layer and an active selection.
- Record twice on one Card: two layers, the second active.
- Clear: active is `None`, both phrases remain in the pool, overview shows no take for that Card.
- Migration: a session with two good refs and one missing companion opens with two links and one retained legacy ref; a second open does no further work.
- A failed bundle save leaves the previous session and the live take, matching the existing failed-publication test.

### 6. Open in Hocket (one-way export)

Add a Looper menu command **Export to Hocket…** that writes the hosted bundle and its media to a `.hock` file through `ProjectStore<muniment::ZipBackend>`, using the existing save dialog path. Track names are Card labels, so the file is readable in standalone Hocket. The export is a copy; edits in standalone Hocket do not come back.

Test: export, then `ProjectStore::load` on the zip returns the same session and no `missing_media`.

## Done when

- Steps 1 to 6 are committed to `main`, each with its focused checks passing.
- `cargo test -p music-domain -p woodshed-core -p woodshed-genet` passes, plus `cargo check` in `ports/hocket` (nothing there should change, but it shares the Hocket crates).
- A `.hock` exported from Woodshed opens in `hocket-genet` and plays (manual check on the Mac; record it in `2026-12-07_hands_on_checks.md`).
- `DOC_README.md` lists this plan, and the "Shared recorder boundary" paragraph in `2026-11-03_audio_ports_rehome_plan.md` says that Hocket now owns Woodshed's Set takes and Woodshed owns their placement and timing.

# Stems from a Hocket layer

**Date:** 2026-12-04
**Status:** implemented and qualified on Linux with the tiny CPU checkpoint and offline audio.
**Parent:** [ESP audio plan](https://github.com/merely-made/distillery/blob/main/design_docs/implementation_strategy/2026-11-23_esp_audio_plan.md), A1 open item 4 ("a host").
**Decided:** markik, 2026-12-04: the first Distillery/ESP slice is stems. `esp::audio::separation` splits a recorded Hocket layer, and the stems come back as Hocket layers. Woodshed backing reuses the shared crate later.
**Implementer:** handed to Codex. Claude reviews the result against this plan.

## Goal

Hocket gets a **Separate stems** command. It splits the armed track's newest layer with BS-RoFormer on a background worker. Each stem lands on a new track as one layer, and the source layer is muted so the mix sounds the same until the person changes it. Everything goes through normal history, so undo works.

The model never runs on the audio thread or the UI kernel thread. ESP bundles no weights: the person points Hocket at a checkpoint and its `.yaml`.

## What exists

- `esp::audio::separation` (distillery `crates/esp`, feature `audio-separation`): `Config::open(yaml)`, `Weights::open(checkpoint)`, `BsRoformer::load(&weights, &config, Precision, &Device)`, and `BsRoformer::separate(&StereoBuffer, progress: &dyn Fn(f32), cancel: &dyn Fn() -> bool) -> Result<Vec<StereoBuffer>, Cancelled>`. It takes interleaved stereo at `config.sample_rate`, and returns one stereo buffer per stem in config order. CPU runs on `Device::flex()`.
- Hocket media is mono f32 at any stored rate. `Recorder::append_imported_audio(track, samples, rate, now)` (`crates/hocket-recorder/src/lib.rs`) appends a layer, and the engine plays it at its stored rate.
- `hocket-genet` runs long work on armillary actors that reply through `Correlated` updates (`project_io.rs`). `RenderPack` → `ProjectUpdate::PackRendered` → `append_imported_audio` (`state.rs`) is the closest existing pattern.
- `rubato` 5 is already in Hocket's resolved tree through Firewheel's `fixed-resample`.

## Steps

### 1. distillery: stem names and the device type

In `crates/esp/src/audio/separation/config.rs`:

- Add `pub stem_names: Vec<String>` to `Config`.
- Read it from the `.yaml`'s optional `training.instruments`. When `training` or `instruments` is absent, use `"stem 1"`, `"stem 2"` and so on, up to `num_stems`.
- If `instruments` is present and its length differs from `num_stems`, return a new `ConfigError::StemNames { names: usize, stems: usize }`.
- Update `tiny_config()` in `tests/separation_parity.rs` and any other `Config { .. }` literal.

In `separation/mod.rs`, add `pub use burn::prelude::Device;`, so hosts can build a device without naming Burn.

Tests (in `config.rs`'s test module): names come from `training.instruments`; missing names give the numbered defaults; a length mismatch is `ConfigError::StemNames`.

Check: `cargo test -p esp --features audio-separation` (the 7 `separation_parity` cases and the `audio` unit tests, plus the new ones). Commit and push to distillery `main` before step 2.

### 2. woodshed: new root crate `crates/audio-stems`

A shared, device-free crate: no Firewheel, no cpal, no UI, no Hocket types. Add it to the root workspace members and to `[workspace.dependencies]` as `audio-stems = { path = "crates/audio-stems", version = "0.1.0" }`. Set `publish = false` and MPL-2.0 headers.

Dependencies:

- `esp = { git = "https://github.com/merely-made/distillery", branch = "main", default-features = false, features = ["audio-separation"] }`
- `rubato = { version = "5", default-features = false, features = ["fft_resampler"] }`
- `thiserror = "2"`

API, in `src/lib.rs`:

```rust
pub use esp::audio::separation::Precision;

pub struct ModelPaths { pub checkpoint: PathBuf, pub config: PathBuf }

/// A loaded model. Loading takes seconds; keep one and reuse it.
pub struct Separator { /* BsRoformer, stem_names, model_rate */ }

pub struct Stem { pub name: String, pub samples: Vec<f32>, pub sample_rate: u32 }

#[derive(Debug, thiserror::Error)]
pub enum StemsError {
    #[error("stem model config: {0}")] Config(String),
    #[error("stem model weights: {0}")] Weights(String),
    #[error("audio is empty or invalid")] InvalidInput,
    #[error("resample: {0}")] Resample(String),
    #[error("separation cancelled")] Cancelled,
}

impl Separator {
    /// CPU (`Device::flex()`).
    pub fn load(paths: &ModelPaths, precision: Precision) -> Result<Self, StemsError>;
    pub fn stem_names(&self) -> &[String];
    pub fn model_rate(&self) -> u32;
    /// Mono in, one mono stem per model stem out, at the model's rate.
    pub fn separate_mono(
        &self,
        samples: &[f32],
        sample_rate: u32,
        progress: &dyn Fn(f32),
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<Stem>, StemsError>;
}
```

`separate_mono` does four things in order:

1. It rejects empty input, input with a non-finite sample, or a rate of 0, with `InvalidInput`.
2. If the rate differs from the model rate, it resamples to the model rate with rubato's synchronous `Fft` resampler. Equal rates skip this step and copy nothing.
3. It duplicates the mono signal into an interleaved stereo `StereoBuffer` and calls `separate`.
4. It averages each stem's left and right channels into mono.

Stems stay at the model rate. Hocket already plays a layer at its stored rate, so nothing resamples back.

Keep the three transforms as private pure functions (`resample`, `mono_to_stereo` and `stereo_to_mono`) so they can be tested without a model.

Tests that need no model:

- `mono_to_stereo` and then `stereo_to_mono` is exact.
- Resampling one second at 48 kHz to 44.1 kHz gives 44,100 frames, plus or minus one.
- Equal rates return the input unchanged.
- A 1 kHz sine keeps its peak within 1 dB after 48 kHz to 44.1 kHz.
- Empty, NaN and zero-rate input all give `InvalidInput`.

One model test, `#[ignore]`, reads `AUDIO_STEMS_MODEL_DIR` (holding `model.ckpt` and `config.yaml`). It separates 10 s of a fixture-free synthetic signal and checks the stem count, the names and the lengths.

### 3. hocket-recorder: append stems as tracks

Add to `Recorder` (`crates/hocket-recorder/src/lib.rs`):

```rust
pub struct StemSource { pub track: TrackId, pub layer_index: u16, pub phrase: PhraseId }

pub fn newest_layer_source(&self, track: TrackId) -> Option<StemSource>;

/// One new track per stem, named "<source track name> <stem name>", each holding
/// one layer of that stem. Then mute the source layer if it is unmuted.
pub fn append_stem_tracks(
    &mut self,
    source: StemSource,
    stems: &[(String, Vec<f32>, u32)],
    now: u64,
) -> Result<Vec<TrackId>, String>;
```

Rules:

- Refuse with an error string while recording.
- Refuse if `source.track` is gone, or if its layer at `layer_index` no longer holds `source.phrase`. That second case is a stale result: the session changed while separation ran.
- Refuse empty `stems`, and refuse any stem that `append_imported_audio` would refuse. Validate all of them before committing anything, so a refusal leaves history untouched.
- Each new track uses the session's `default_playback_mode` and the next palette color, as `RecorderAction::AddTrack` does: factor out that track construction and reuse it, don't copy it.
- Commit `Edit::AddTrack`, then append the layer through the same path as `append_imported_audio`, so playback replay queues it. Then commit `Edit::SetLayerMute` on the source layer.
- Each edit is its own history node. A history group or batch edit is not part of this plan.

Tests (in `src/tests.rs`):

- Two stems give two named tracks with one layer each, and the source layer ends up muted.
- An already-muted source layer stays muted and commits no extra edit.
- A stale phrase id is refused with no history change.
- A call while recording is refused.
- One invalid stem among valid ones commits nothing.

### 4. hocket-genet: settings, worker and command

**Settings.** Read `stems.json` beside the update settings: `crate::update::settings_path().with_file_name("stems.json")`, overridable with the env var `HOCKET_STEMS_SETTINGS`, as `appearance.rs` does for `HOCKET_APPEARANCE`. The shape is `{ "checkpoint": "<path>", "config": "<path>", "precision": "full" | "half" }`, with `precision` defaulting to `"full"`. Hocket only reads this file and never writes it. A missing or unreadable file means stems are unavailable, and the status line names the file path it looked for.

**Worker.** Add `stems_io.rs` with an armillary actor, spawned in `main.rs` beside `spawn_project_worker`.

- It holds at most one loaded `Separator` and reuses it while `ModelPaths` and the precision are unchanged.
- Requests and replies carry the host's `ProjectScope`, so a reply for a replaced session is dropped, exactly as `ProjectReply` is.
- Command: `Separate { source: StemSource, samples: Vec<f32>, sample_rate: u32, settings: StemSettings }`.
- Updates:
  - `Progress(f32)`, at most one per chunk;
  - `Separated { source, stems: Vec<(String, Vec<f32>, u32)> }`;
  - `Failed(String)`;
  - `Cancelled`.
- Cancellation is an `Arc<AtomicBool>` that the host owns and the worker's `cancel` closure reads.
- The worker takes a `trait StemModel { fn separate_mono(..) }`, implemented for `audio_stems::Separator`, so tests can inject a fake that needs no weights.

**State** (`state.rs`, or a new `state/stems.rs` beside `state/packs.rs`):

- `separate_stems()` refuses while recording, with no armed track, or when the armed track has no layers.
- It reads the newest layer's phrase media from the recorder's store, and refuses if that media is missing.
- Then it submits `Separate` and sets a `StemsStatus::Running { fraction }`.
- `cancel_stems()` sets the flag.
- On `Separated`, it calls `append_stem_tracks` and shows the result as a notice ("3 stem tracks added; the source layer is muted"), or the refusal text.
- Only one separation runs at a time.

**View** (`view.rs`):

- Add a "Separate stems" command next to "Paste audio", with the aria-label "Split the armed track's newest layer into stem tracks".
- While a run is going, the same slot shows "Cancel stems (NN%)" and calls `cancel_stems()`.
- When the settings file is missing, the command stays visible and pressing it shows the status text with the path.

Add `audio-stems` to `ports/hocket/Cargo.toml`'s workspace dependencies by path (`../../crates/audio-stems`), as `audio-runtime` is, and to `hocket-genet`'s dependencies. Leave `hocket-engine` and `hocket-headless` alone.

Tests:

- The worker with the fake model returns `Separated`, sends `Progress` before it, and honors cancel.
- A reply with an old `ProjectScope` is ignored.
- A settings file with a missing `precision` defaults to `Full`.
- A missing settings file leaves the command unavailable, with the path in the message.
- `separate_stems` with no armed track sets an error status and submits nothing.

### 5. Docs

- In the ESP audio plan (distillery), mark A1 open item 4 as started. Link this plan, and record that the host separates layers, with song import still open.
- In `ports/hocket/CLAUDE.md`'s workspace notes, add one line: `audio-stems` supplies model separation for `hocket-genet` only, off the audio thread.
- In root `CLAUDE.md`, add `audio-stems/` to the layout: "Shared stem separation over esp: loads a user-supplied checkpoint, resamples and splits mono audio. No devices, UI or product types."
- In README's crate list, count twenty-two crates.

## Checks

Run each one from its own workspace root, with the lockfiles restored (`house resolved show HEAD --write`):

```sh
# distillery
cargo test -p esp --features audio-separation
# woodshed root
cargo test -p audio-stems
cargo test -p hocket-recorder
cargo clippy -p audio-stems --tests
# hocket
(cd ports/hocket && cargo test -p hocket-genet && cargo check -p hocket-headless)
rg -n 'esp|burn' --glob 'Cargo.toml' crates ports   # only audio-stems
```

## Done when

- Every check above passes, with no test count below today's for `esp`, `hocket-recorder` and `hocket-genet`.
- `rg -n 'burn::|esp::' crates ports --glob '*.rs'` matches only `crates/audio-stems/`.
- `hocket-engine` has no new dependency.
- Distillery is pushed before woodshed. Each commit is on its repo's `main`, and this plan's evidence section is filled in.

Not covered:

- GPU separation (`audio-separation-wgpu`) and timing on real machines. These are A1 open items 1 and 2.
- Importing a whole song as stem tracks, which needs a file decoder.
- Woodshed backing from stems.
- A settings view for the model paths.
- Running the ignored model test needs the checkpoint, which the person fetches. Record any run with its date and machine.

## Evidence

Distillery published [the ESP config and device change](https://github.com/merely-made/distillery/commit/ac1b2da26e401ce13324ed166e47acc7bde1ad17) first. [Woodshed's implementation](https://github.com/merely-made/woodshed/commit/4fa761320ca7b80634036a4a3722f46be660070e) uses that revision in the root and Hocket workspaces. The baselines were Distillery `948421ec` and Woodshed `c67a7627`.

| Package | Baseline passed | Final passed | Ignored in the ordinary run |
| --- | ---: | ---: | ---: |
| ESP with `audio-separation` | 124 | 127 | 3 |
| audio-stems | New | 7 | 1 |
| hocket-recorder | 39 | 45 | 0 |
| hocket-genet | 100 | 107 | 3 |

All seven CPU separation parity cases passed in ESP. Woodshed ran its package checks with `--locked --offline`. Clippy passed for `audio-stems --tests`, and `cargo check -p hocket-headless` passed from the Hocket workspace. The Hocket baseline comes from the preceding host-mounts run on identical package source. The desktop suite adds one opt-in checkpoint test to its two existing ignores.

On 2026-12-03 (US Eastern), a ThinkPad L14 Gen 1 with a Ryzen 3 PRO 4450U ran both opt-in tests on the Flex CPU backend. The first separated ten seconds of synthetic mono and checked names, output lengths and progress. The second submitted an armed 8 kHz layer through Hocket's desktop worker and checked the imported layers and source mute. Both used Distillery's checked-in `crates/esp/tests/fixtures/roformer/tiny.ckpt`, with the matching tiny model geometry, a 1 kHz fixture rate and two named outputs. Full-size trained weights, listening quality and physical audio were untested.

An offline 48 kHz render verified that a playing source persists until both stems start in one graph update, including when their reservations straddle a bar. A second render occupied 31 of 32 voices and verified that a two-stem split preserved the source PCM, history and media store. The initial implementation restarted the stems at frame zero. The follow-up uses the audio callback clock to carry the source position across the switch. An offline regression followed a free-length loop through its wrap with two stems at different rates. A second compared output samples after an extra 377 frames of source playback between queuing and applying the switch, then separated the replacement again. Each added track, layer and the source mute has its own undo step. WAV mix export retains its existing requirement that audible layers share a sample rate.

Cargo updated both affected locks from the previous resolved note. The commit hook appended five unused patch records to the root lock. Cargo regenerated the tested bytes before the resolved note was recorded. The seven other locks stayed byte-identical. The resolved native dependency tree for `hocket-engine` matched the baseline. The two dependency searches returned the following lines.

```text
crates/audio-stems/Cargo.toml:15:esp = { git = "https://github.com/merely-made/distillery.git", branch = "main", default-features = false, features = ["audio-separation"] }
crates/audio-stems/src/lib.rs:12:pub use esp::audio::separation::Precision;
crates/audio-stems/src/lib.rs:13:use esp::audio::separation::{BsRoformer, Config, Device, StereoBuffer, Weights};
```

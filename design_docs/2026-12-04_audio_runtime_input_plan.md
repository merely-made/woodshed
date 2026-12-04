# Microphone input through audio-runtime

**Date:** 2026-12-04
**Status:** implemented and checked on Linux. Native device qualification remains in parent item 3.
**Parent:** [Audio foundation and packs](2026-11-03_audio_ports_rehome_plan.md#shared-device-runtime-2026-12-04), open item 1.
**Implementer:** handed to Codex. Claude reviews the result against this plan.

## Goal

`crates/audio-runtime` already owns the output device and the Firewheel context for Woodshed, Hocket and Redshank (commit `31e4c49`). Two places still open the microphone with raw cpal:

- `crates/woodshed-audio/src/input.rs`, `InputEngineBuilder::build`: the tuner, onset and looper-capture analyzers. It accepts only f32 devices.
- `ports/redshank/desktop/src/voice.rs`, `LocalVoiceCapture`: voice notes. It accepts every cpal sample format through a generic `input_stream::<T>`.

After this work, both open input through `audio-runtime`. No crate outside `audio-runtime` declares a `cpal` dependency.

## Rules to keep

- Hocket's duplex input is unchanged. It already goes through `AudioRuntime::open` with `with_input: true`.
- Woodshed's input stays lazy and separate from its output runtime. It opens only when a tuner, onset or capture feature asks for it. Capture still requires equal input and output rates (`capture_control.rs`), and that check stays.
- Nothing runs on the audio callback that it does not run today. The callback converts samples to f32 and calls the product's closure. It allocates nothing after the first call, which matches the reserve-then-reuse pattern in `input.rs`.
- Device selection uses `AudioDeviceSelection::input_id`. `None`, or an id that won't parse, means the system default, as for output.

## API to add in `crates/audio-runtime/src/input.rs`

Re-export it from `lib.rs`. Use `firewheel::cpal::cpal` for the cpal types, so the version is always the one Firewheel resolves. Add `pub use firewheel::cpal::cpal;` to `lib.rs` for diagnostics only (see step 4).

```rust
/// A running input stream. Dropping it stops the device.
pub struct InputStream { /* cpal::Stream, sample_rate: u32, channels: u16, name: Option<String> */ }

impl InputStream {
    pub fn sample_rate(&self) -> u32;
    pub fn channels(&self) -> u16;
    /// Device description, for settings readouts.
    pub fn device_name(&self) -> Option<&str>;
}

pub struct InputRequest<'a> {
    /// `None` or an unparsable id selects the default input.
    pub device_id: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputError {
    NoDevice,
    Config(String),
    UnsupportedFormat(String),
    Build(String),
    Play(String),
}
// impl Display + Error. The messages keep today's wording: "no audio input device available",
// "stream config: …", "stream build: …", "stream play: …".

/// Open an input stream. `on_frames` receives interleaved f32 samples and the
/// channel count for every callback, converted from whatever format the
/// device uses (all ten cpal formats that voice.rs handles today). `on_error`
/// receives the device's error text and must not block.
pub fn open_input<F, E>(request: InputRequest<'_>, on_frames: F, on_error: E)
    -> Result<InputStream, InputError>
where
    F: FnMut(&[f32], usize) + Send + 'static,
    E: FnMut(String) + Send + 'static;

/// The default input exists and reports a configuration.
pub fn default_input_available() -> bool;
/// The default input device's description.
pub fn default_input_name() -> Option<String>;
```

Implementation notes:

- Move Redshank's generic `input_stream::<T>` and the `SampleFormat` match from `voice.rs` into `open_input`. For non-f32 formats, convert into a scratch `Vec<f32>` owned by the callback closure: reserve on the first callback and reuse afterwards.
- For the f32 format, pass the device slice straight through with no copy.
- Resolve `device_id` with `host.input_devices()` and match on `DeviceId` parsed from the string, as `cpal_config` does for output. Fall back to `default_input_device()`.
- Call `stream.play()` before returning. A play failure returns `InputError::Play`.

## Steps

1. **audio-runtime.** Add `input.rs` with the API above. Add unit tests that need no device:
   - the format-conversion helper is pure: `i16::MIN` gives -1.0, `u8` 128 gives about 0.0, an f32 slice is unchanged;
   - an unparsable `device_id` falls back to the default (test the id-resolution helper, not the device);
   - every `InputError` variant's `Display` text matches the wording above.
2. **woodshed-audio.** Rewrite `InputEngineBuilder::build` on `open_input`. The closure does today's mono downmix and analyzer loop unchanged. `InputEngine` holds an `audio_runtime::InputStream` in place of `cpal::Stream`; `source_rate()` comes from `InputStream::sample_rate()`. In `engine.rs`, replace the cpal-typed variants of `AudioError` with one `Input(audio_runtime::InputError)` variant. Keep `NoOutputDevice` and `NoInputDevice`; map `InputError::NoDevice` to `NoInputDevice`. Update the `Display` arms and every match on the old variants (grep `AudioError::` across `crates/`). Remove `cpal` from `crates/woodshed-audio/Cargo.toml`. The f32-only restriction goes away: non-f32 microphones now work. Say so in the commit message.
3. **Redshank desktop.** Rewrite `LocalVoiceCapture::begin_capture`, `is_available` and `label` on `open_input`, `default_input_available` and `default_input_name`. `CaptureBuffer::accept` takes `&[f32]`, and its generic bound goes. Keep the `MAX_CAPTURE_SECONDS` limit, the error text the user sees, and `accepted_prefix_and_limit_are_invariant_across_callback_chunks`. Add `audio-runtime` to `ports/redshank/desktop/Cargo.toml`. Remove `cpal` from that file and from `ports/redshank/Cargo.toml`'s workspace dependencies.
4. **Diagnostics.** `crates/woodshed-audio/examples/audio_ddx.rs` deliberately opens raw cpal to compare against the runtime. Change its import to `use audio_runtime::cpal;` and leave its logic alone.
5. **Docs.** In the parent plan, mark open item 1 done with the evidence below. In `CLAUDE.md`, change the `woodshed-audio` line from "cpal drivers" to "input analyzers and output graph on audio-runtime". Remove `cpal` from the root `Cargo.toml` workspace dependencies if nothing else uses it.

## Checks

Run each from its own workspace root, with the lockfiles restored (`house resolved show HEAD --write`):

```sh
cargo test -p audio-runtime
cargo test -p woodshed-audio            # 178 today; expect 178 plus any added
cargo test -p woodshed-genet audio      # 111 today
cargo check -p woodshed-genet
(cd ports/redshank && cargo test -p redshank-desktop -p redshank-playback)   # 103 and 40 today
(cd ports/hocket && cargo test -p hocket-engine && cargo check -p hocket-genet)
cargo clippy -p audio-runtime --tests   # no new warnings in audio-runtime
rg -n 'cpal' --glob 'Cargo.toml' crates ports   # comments and Firewheel feature selections
```

## Done when

- Every check above passes, with no test count below today's.
- `rg -n 'use cpal|cpal::' crates ports --glob '*.rs'` matches only `crates/audio-runtime/` and `audio_ddx.rs`'s re-exported import.
- Commit pushed to `main` with this plan's evidence section filled in.

Not covered: native microphone runs. Opening a real input on macOS, Windows and Linux belongs to open item 3 in the parent plan. Record any hardware run there, with its date and machine.

## Evidence

Linux software qualification at `3b0f097d0c41`. Woodshed and Redshank used Rust 1.100.0. Hocket used its pinned Rust 1.99.1. Upstream base `611ec8f0` had no resolved note. The starting locks came from `1607aab9`. Cargo reconciled local dependencies offline, retaining Firewheel `1a80867f` and CPAL 0.18.2. The implementation commit carries the resulting lockfiles in its resolved note.

| Workspace check | Result |
| --- | --- |
| audio-runtime tests and Clippy with tests | 10 passed. No warnings in audio-runtime. |
| woodshed-audio tests | 178 passed |
| woodshed-genet tests matching audio and cargo check | 111 passed. Host compiled. |
| redshank-desktop tests | 103 passed, 1 ignored |
| redshank-playback tests | 40 passed, 7 ignored |
| hocket-engine tests and hocket-genet check | 39 unit and 3 integration tests passed. Host compiled. |

Both capture clients resolve the device and prepare their rate-dependent state on the control thread before opening the stream. The f32 path borrows the device buffer. Integer and f64 conversion reuse storage and split oversized buffers at frame boundaries. A regression test covers a one-frame startup followed by a normal read and an oversized read. Native microphone and unplug checks remain in parent item 3.

The manifest matches are two comments and two Firewheel feature selections. Inspection of all 41 root, crate and port manifests found zero direct CPAL dependency declarations.

```text
$ rg -n cpal --glob Cargo.toml crates ports | LC_ALL=C sort
crates/audio-primitives/Cargo.toml:16:# Anything that needs cpal/Firewheel/UI is a *driver* and lives in the
crates/hocket-model/Cargo.toml:16:# No cpal, no xilem, no masonry, no winit.
ports/hocket/Cargo.toml:59:    "cpal",
ports/redshank/Cargo.toml:47:firewheel = { git = "https://github.com/mark-ik/firewheel", branch = "main", default-features = false, features = ["std", "cpal", "stream_nodes", "tracing"] }
```

```text
$ rg -n 'use cpal|cpal::' crates ports --glob '*.rs' | LC_ALL=C sort
crates/audio-runtime/src/input.rs:112:    device_name(&cpal::default_host().default_input_device()?)
crates/audio-runtime/src/input.rs:115:fn device_name(device: &cpal::Device) -> Option<String> {
crates/audio-runtime/src/input.rs:12:    _stream: cpal::Stream,
crates/audio-runtime/src/input.rs:156:        let error = move |e: cpal::Error| on_error(e.to_string());
crates/audio-runtime/src/input.rs:197:    device: &cpal::Device,
crates/audio-runtime/src/input.rs:198:    config: cpal::StreamConfig,
crates/audio-runtime/src/input.rs:200:    error: impl FnMut(cpal::Error) + Send + 'static,
crates/audio-runtime/src/input.rs:201:) -> Result<cpal::Stream, cpal::Error> {
crates/audio-runtime/src/input.rs:5:use crate::cpal::{
crates/audio-runtime/src/input.rs:66:    lookup: impl FnOnce(cpal::DeviceId) -> Option<D>,
crates/audio-runtime/src/input.rs:77:    device: cpal::Device,
crates/audio-runtime/src/input.rs:78:    supported: cpal::SupportedStreamConfig,
crates/audio-runtime/src/input.rs:87:        let host = cpal::default_host();
crates/audio-runtime/src/lib.rs:24:pub use firewheel::cpal::cpal;
crates/audio-runtime/src/lib.rs:29:    cpal::{CpalConfig, CpalInputConfig, CpalOutputConfig, CpalStream, CpalStreamInfo},
crates/audio-runtime/src/lib.rs:74:    let host = firewheel::cpal::default_host_enumerator();
crates/audio-runtime/src/lib.rs:75:    let map = |device: firewheel::cpal::DeviceInfo| AudioDevice {
crates/woodshed-audio/examples/audio_ddx.rs:161:    let device = cpal::default_host()
crates/woodshed-audio/examples/audio_ddx.rs:169:    let config: cpal::StreamConfig = supported.into();
crates/woodshed-audio/examples/audio_ddx.rs:8:use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
```

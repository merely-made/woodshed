# Hosted audio: one runtime, many mounts

**Date:** 2026-12-04
**Status:** implemented and qualified offline on Linux. Native qualification remains open.
**Parent:** [Audio foundation and packs](2026-11-03_audio_ports_rehome_plan.md#shared-device-runtime-2026-12-04), item 2 ("one runtime per process").
**Decided:** markik, 2026-12-04: the host lends its runtime. A process has one `AudioRuntime`. A hosted, docked or torn-out surface adds its nodes through a handle that the host gives it, and a torn-out window in the same process keeps that handle. A separate audio process may come later behind the same handle.
**Implementer:** handed to Codex. Claude reviews the result against this plan.
**Order:** land after the [microphone input plan](2026-12-04_audio_runtime_input_plan.md). Both edit `audio-runtime`, and this one doesn't touch input streams.

## Goal

At the baseline, each product owned an `AudioRuntime` and wired its nodes straight to `graph_out_node_id()`:

- Woodshed: `woodshed-audio/src/output_runtime.rs`.
- Hocket: `hocket-engine/src/lib.rs`, `Engine { runtime }`.
- Redshank: `redshank-playback/src/output.rs`.

So two products in one process would open two device streams.

After this work, every product builds its graph inside a **mount**: a bounded set of nodes on a shared host, summed through its own bus node into the graph output. Standalone products open a host and take one mount, which sounds and tests exactly as today. A product embedded in another takes a mount from the embedding host instead. Docking and tear-out UI is not part of this plan. It only needs the handle to live with the surface and the host to live with the process, and this plan makes both true.

## API to add in `crates/audio-runtime/src/host.rs`

Re-export from `lib.rs`.

```rust
/// Owns the process's one runtime. Cheap to clone; main-thread only (not Send).
#[derive(Clone)]
pub struct AudioHost(Rc<RefCell<HostInner>>);
// HostInner { runtime: Option<AudioRuntime>, config: RuntimeConfig,
//             generation: u64, mounts: BTreeMap<MountId, MountRecord> }

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MountId(u64);

/// What a mount needs from the host's graph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MountNeeds {
    /// 0 for output-only products.
    pub input_channels: u32,
}

/// A product's share of the host. Dropping it removes every node it added and its bus.
pub struct AudioMount { /* host: AudioHost, id: MountId, generation: u64 */ }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MountError {
    /// The host is closed (no runtime).
    Closed,
    /// The host reopened or closed since this mount was made; mount again.
    Stale,
    /// Another `with` call on this host is still running.
    Busy,
    /// The host's graph has fewer input channels than the mount needs.
    Unsupported(String),
    Graph(String),
}
// impl Display + Error.

impl AudioHost {
    pub fn open(config: RuntimeConfig) -> Result<Self, RuntimeError>;
    pub fn offline(graph: FirewheelConfig, sample_rate: u32, inputs: u32, outputs: u32)
        -> Result<Self, RuntimeError>;
    pub fn mount(&self, label: &str, needs: MountNeeds) -> Result<AudioMount, MountError>;
    /// Poll device health and run `update` once. Call once per frame from the
    /// process owner, never from a mount. A failed health check closes the
    /// runtime and bumps the generation, so every mount turns stale.
    pub fn service(&self) -> Result<Health, RuntimeError>;
    /// Close, reopen with `config`, bump the generation.
    pub fn reopen(&self, config: RuntimeConfig) -> Result<(), RuntimeError>;
    pub fn close(&self);
    pub fn generation(&self) -> u64;
    pub fn sample_rate(&self) -> Option<u32>;
    pub fn is_native(&self) -> bool;
    pub fn stream_info(&self) -> Option<CpalStreamInfo>;
    /// Offline only; same contract as `AudioRuntime::render`.
    pub fn render(&self, input: &[f32], output: &mut [f32]) -> Result<(), RuntimeError>;
    pub fn offline_frames(&self) -> Option<u64>;
    pub fn mount_labels(&self) -> Vec<(MountId, String)>;
}

impl AudioMount {
    pub fn id(&self) -> MountId;
    pub fn is_current(&self) -> bool;
    pub fn host(&self) -> &AudioHost;
    /// Run `f` against this mount's view of the graph.
    pub fn with<R>(&self, f: impl FnOnce(&mut MountCx<'_>) -> R) -> Result<R, MountError>;
}

/// Borrowed for the length of one `with` call.
pub struct MountCx<'a> { /* &mut AudioRuntime, &mut MountRecord */ }

impl MountCx<'_> {
    /// Adds a node and records it, so dropping the mount removes it.
    pub fn add_node<T: AudioNode + 'static>(&mut self, node: T, config: Option<T::Configuration>)
        -> Result<NodeID, MountError>;
    /// Removes one of this mount's nodes. A node id from another mount is `Graph`.
    pub fn remove_node(&mut self, id: NodeID) -> Result<(), MountError>;
    pub fn connect(&mut self, from: NodeID, to: NodeID, ports: &[(PortIdx, PortIdx)])
        -> Result<(), MountError>;
    /// This mount's bus. Connect final nodes here, never to the graph output.
    pub fn output(&self) -> NodeID;
    /// The graph input node (shared by every mount; reading fans out).
    pub fn input(&self) -> NodeID;
    pub fn sample_rate(&self) -> u32;
    pub fn input_channels(&self) -> u32;
    pub fn output_channels(&self) -> u32;
    pub fn input_ok(&self) -> bool;
    /// For node events, parameter queues and memo updates. Not for adding nodes.
    pub fn context(&mut self) -> &mut FirewheelContext;
}
```

Implementation notes:

- The bus is a `VolumeNode` at unity gain, with as many channels as the graph output (`VolumeNodeConfig { channels }`, as Redshank's `output.rs` does). It is connected to `graph_out_node_id()` on every channel. `mount` creates it, and dropping the mount removes it.
- `with` uses `try_borrow_mut`. A nested `with` on the same host returns `Busy` and never panics.
- `with` checks the generation before running `f`, so a stale mount runs nothing.
- `Drop for AudioMount` removes the recorded nodes only when the generation still matches. If the runtime it belonged to is gone, there is nothing to remove. Drop never panics: if the host is borrowed, it records the id in a `pending_unmount` list, and `service` drains that list.
- `mount` refuses with `Unsupported` when `needs.input_channels` is above the graph's input count. The host never reopens itself to grow input. Reopening is the owner's call, through `reopen`.
- Keep `AudioRuntime` public and unchanged. `AudioHost` wraps it. Nothing outside `audio-runtime` should need `AudioRuntime` after step 4.

## Steps

### 1. audio-runtime

Add `host.rs` with the API above. Tests, all offline:

- Two mounts, each feeding a constant-value node into its bus, render the sum. Dropping one leaves only the other's value.
- Dropping a mount removes exactly the nodes it added. Check the node count through `context().nodes()`, or the equivalent Firewheel count.
- After `reopen`, the earlier mounts are stale: `with` returns `Stale`, and dropping them doesn't touch the new graph.
- A nested `with` returns `Busy`.
- `mount` with `input_channels: 1` on a zero-input host returns `Unsupported`.
- `service` on an offline host returns healthy, and leaves the generation where it was.
- A drop while borrowed is deferred, and `service` completes it.

### 2. hocket-engine

**Update, 2026-12-25.** [Embedded Hocket step 2](archive_docs/2026-12-27/2026-12-24_embedded_hocket_plan.md#2-move-the-engine-and-split-servicing-from-ticking)
supersedes the input requirement and desktop adapter below. Hocket now
plays on output-only hosts. Only the owner services the host.

- `Engine` holds an `AudioMount` instead of `AudioRuntime`. Every `self.runtime.context_mut()` becomes `self.mount.with(|m| ..)`, and nodes are added with `m.add_node`. The meter node connects to `m.output()`, and the input reader to `m.input()`.
- Add `Engine::mount(host: &AudioHost) -> Result<Self, EngineError>`, with `MountNeeds { input_channels: 1 }`.
- `Engine::new` and `new_with_audio_devices` open an `AudioHost` with today's `RuntimeConfig` and call `mount`, so standalone behavior is unchanged.
- `Engine::host()` returns the host, for the app to service.
- `tick` stops polling the device, and the owner calls `host.service()` instead:
  - `hocket-genet`'s `DesktopRecorderAudio` keeps the `AudioHost` and services it each frame.
  - On `Err`, or on a health result that isn't ok, it follows today's restart path (`recorder.audio_restarted()`).
  - `restart` reopens the host and remounts.
- Offline tests use `AudioHost::offline` plus `Engine::mount`.
- Keep `input_available()` meaning what it means today. It reads `input_ok` through the mount.

### 3. woodshed-audio

- `OutputRuntime` holds an `AudioMount`. `OutputRuntime::new` and `offline` open a host and mount it, with `MountNeeds::default()`.
- Add `OutputRuntime::mount(host)`.
- `service` calls `host.service()`, and closes and later reopens lazily as today. Keep the existing `observation_id` and `native_stream_count` semantics: one host stream counts as one.
- Capture input stays separate and lazy (`capture_control.rs` and the input plan). Woodshed's graph keeps zero graph inputs.

### 4. redshank-playback

- The `native` `AudioRuntime` wrapper in `output.rs` holds an `AudioMount`. Its volume node becomes the mount's own node, connected to `m.output()`.
- Its open path opens a host and mounts it. `tick` services the host.

### 5. One process, two products: the proof

Add `crates/woodshed-audio/tests/shared_host.rs`. It lives in `woodshed-audio` because `audio-runtime` cannot depend on a product.

- Open one offline `AudioHost` with one graph input.
- Mount a Woodshed `OutputRuntime` and a second plain mount that plays a constant.
- Render, and assert that Woodshed's click and the constant both reach the output.
- Drop the Woodshed runtime. The constant remains, and Woodshed's nodes are gone.

This is the evidence that a hosted surface can come and go without touching its host's audio.

### 6. Docs

- In the parent plan, mark open item 2 done, with the evidence below.
- In `CLAUDE.md`, change the `audio-runtime` line to: "The one Firewheel context and CPAL stream per process, shared through mounts: device listing and selection, native or offline activation, stream health. Products add nodes only inside their mount."
- In the rules paragraph, add: "Products connect to their mount's bus, never to the graph output. The process owner services the host once per frame."

## Checks

Run each from its own workspace root, with the lockfiles restored (`house resolved show HEAD --write`):

```sh
cargo test -p audio-runtime
cargo test -p woodshed-audio
cargo test -p woodshed-genet audio
cargo test -p hocket-engine
(cd ports/hocket && cargo test -p hocket-genet && cargo check -p hocket-headless)
(cd ports/redshank && cargo test -p redshank-playback -p redshank-desktop)
cargo clippy -p audio-runtime --tests
rg -n 'graph_out_node_id' crates ports --glob '*.rs'   # only crates/audio-runtime/
rg -n 'AudioRuntime::(open|offline)' crates ports --glob '*.rs'   # only crates/audio-runtime/
```

## Done when

- Every check above passes, with no test count below the count at the commit before this work. Record those baselines first.
- The two `rg` checks match only `audio-runtime`.
- Hocket's alloc tests (`alloc_tests.rs`) still pass, which shows that mounts added no allocation on the audio callback.
- Commit pushed to `main`, with this plan's evidence section filled in.

Not covered:

- Docking or tear-out UI.
- A separate audio process.
- Reopening the host to add input on a mount's request.
- Ringdown audio.
- Native qualification, which is open item 3 in the parent plan.

## Evidence

Implementation [`3c3f81444e43`](https://github.com/merely-made/woodshed/commit/3c3f81444e43), compared with `9858e3490916`. The package tests, headless check and audio-runtime Clippy check ran on Linux with `--locked --offline`. The root and Redshank used Rust 1.100.0. Hocket used its pinned Rust 1.99.1.

| Package | Baseline passed | Final passed | Ignored |
| --- | ---: | ---: | ---: |
| audio-runtime | 10 | 23 | 0 |
| woodshed-audio | 178 | 181 | 0 |
| woodshed-genet (audio filter) | 111 | 115 | 0 |
| hocket-engine | 42 | 43 | 0 |
| hocket-genet | 97 | 100 | 2 |
| redshank-playback | 40 | 43 | 7 |
| redshank-desktop | 103 | 103 | 1 |
| **Total** | 581 | 608 | 10 |

The full Woodshed desktop suite also passed (377 passed, 8 ignored), including the 115 tests in its audio filter. Hocket headless passed `cargo check`, both Hocket capture allocation tests passed, and `cargo clippy -p audio-runtime --tests` passed. The seven package rows retain their baseline ignored counts. Cargo updated Redshank's lock after the removal of a direct test dependency. All external package versions, sources and checksums match the baseline. After the commit hook added unused patch entries to the root lock, Cargo regenerated it to match the tested copy byte for byte. The commit’s resolved note carries all nine tested locks.

**Shared output.** The Woodshed proof feeds a constant of 0.125 into the right channel. Before the owner flushes the click, the left channel is silent. After the flush, the left contains the click and the right exceeds the left by 0.125 in every frame. Dropping Woodshed removes its two nodes and restores the sibling's original samples. Redshank's public mounted player also decodes a WAV on its worker and sends the samples through the host.

**Timing and recovery.** Hocket schedules its due layer between the owner’s health check and graph update. The first block following the bar crossing contains that layer. A full Firewheel queue retains pending topology and events for the next service after the processor drains. A stopped stream invalidates every mount. After simulated device loss, Woodshed's desktop Play command restored the backing and gain. Record reused the existing microphone, and a hosted surface left recovery to its owner. An incompatible kit left the host closed for a later retry. Retained takes still require an output rate compatible with their backing. A physical stream shared by two audible surfaces and device unplug on macOS, Windows and Linux remain open under parent item 3.

Both source searches below cover `crates` and `ports`, including tests. Matches are sorted by path.

```text
$ rg -n 'graph_out_node_id' crates ports --glob '*.rs' | LC_ALL=C sort
crates/audio-runtime/src/host.rs:231:        if let Err(error) = context.connect(bus, context.graph_out_node_id(), &ports, false) {
crates/audio-runtime/tests/host.rs:157:        let physical_out = m.context().graph_out_node_id();

$ rg -n 'AudioRuntime::(open|offline)' crates ports --glob '*.rs' | LC_ALL=C sort
crates/audio-runtime/src/host.rs:148:        Ok(Self::new(AudioRuntime::open(&config)?, config.graph, None))
crates/audio-runtime/src/host.rs:161:        let runtime = AudioRuntime::offline(graph, sample_rate, inputs, outputs)?;
crates/audio-runtime/src/host.rs:345:                AudioRuntime::offline(config.graph, format.rate, format.inputs, format.outputs)?
crates/audio-runtime/src/host.rs:347:            None => AudioRuntime::open(&config)?,
crates/audio-runtime/src/lib.rs:412:        let mut rt = AudioRuntime::offline(stereo_out(), 48_000, 0, 2).unwrap();
crates/audio-runtime/src/lib.rs:425:        let mut rt = AudioRuntime::offline(stereo_out(), 48_000, 0, 2).unwrap();
crates/audio-runtime/src/lib.rs:438:        let mut rt = AudioRuntime::offline(stereo_out(), 48_000, 0, 2).unwrap();
crates/audio-runtime/src/lib.rs:466:            AudioRuntime::offline(stereo_out(), 0, 0, 2),
crates/audio-runtime/src/lib.rs:473:        let mut rt = AudioRuntime::offline(stereo_out(), 44_100, 0, 2).unwrap();
```

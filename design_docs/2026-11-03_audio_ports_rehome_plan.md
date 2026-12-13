# Audio foundation and packs

Historical source: [Audio ports rehome plan](archive_docs/2026-11-03/2026-09-09_audio_ports_rehome_plan.md).

**Status (2026-12-13):** shared input and mounted output implemented. Physical audio, latency and the wider pack matrix remain open.

## Ownership
Hocket and Ringdown remain independently named nested workspaces; product execution, scheduling and media ownership stay in their hosts. Opening the audio device moved to the shared `audio-runtime` crate on 2026-12-04 (below); each host still decides what a device failure means. Shared primitives return facts rather than replacing product transport or custody. Rehome itself landed; audio foundation and packs retain open work (original 1–51, 129–153).

## Work and done conditions
Recheck F4/F5 portable seams and shared DSP against current owners before extraction. Preserve Hocket and Woodshed distinct capture scheduling, overflow and format contracts; qualify actual adapters and allocation guards. Retain input resampling, sample-accurate calibration, callback-safe output/recording, native handoff and project/reopen gates where not subsequently qualified (184–376, 396–692).

AP1/AP2 implemented and AP3 has bounded macOS/guitar evidence. Complete desktop platform matrix, latency and broader instruments; verify exact saved pack sources and asset restoration, production runtime MIDI/WAV parity and actual instrument delivery separately. Mere quantized operation and Firewheel/FunDSP adapter directions remain distinct supplier work; variable patch graphs and composition surfaces are future work (693–1000, 1014–1118).

## Deferred and limits
Physical input, audibility and timing are not established by offline PCM; release terms and adapter provenance belong to Ringdown. No additional hardware operation is authorized by this draft.


## Shared device runtime (2026-12-04)

Mark ruled one root crate for the Firewheel context and CPAL stream after the 2026-12-04 audit found three copies (Woodshed output runtime, Hocket engine, Redshank playback), with Redshank also on a second cpal.

`crates/audio-runtime` owns device listing and selection (moved from `hocket-engine`, which re-exports it), native or offline activation, the stream-before-context drop order, status polling and the control-side `update` with real-time garbage collection. The first migration moved Woodshed's output, Hocket's engine and offline harness, and Redshank playback onto that crate. Products initially added nodes directly to the context. They now build inside a mount and connect to its bus. The host owns the shared output stream. Woodshed and Redshank open separate microphone streams on demand through the same crate.

Evidence, 2026-12-04, Rust 1.100.1 on Linux, offline only: `audio-runtime` 6 tests; `woodshed-audio` 178 of 178, unchanged from the baseline at `56ea55e`; `hocket-engine` 39 unit and 3 integration tests, the 40th (invalid device ids fall back to defaults) moved into `audio-runtime`; `redshank-playback` 40 passed, 7 ignored; `redshank-desktop` 103 passed, 1 ignored, after one cpal 0.18 signature change in voice capture; `woodshed-genet` tests matching `audio` 111 passed; `hocket-genet`, `hocket-headless` and `woodshed-genet` compile. Redshank resolves one cpal (0.18.2). No device was opened and no headed or physical run was made.

Follow-up work and qualification:

1. Input streams complete in `3b0f097d0c41`. Woodshed and Redshank open their microphones through `audio-runtime`. The device-free suites passed across all three workspaces. [Checks and CPAL dependency audit](2026-12-04_audio_runtime_input_plan.md#evidence).
2. Shared host and product mounts complete in software. The offline proof mixes Woodshed's click with a sibling signal and removes Woodshed while the sibling keeps playing. [Implementation and checks](2026-12-04_audio_host_mounts_plan.md#evidence).
3. Native qualification remains open. Verify both graphs sound together on one device stream in a headed process, and that each product opens, plays and survives a device unplug on macOS, Windows and Linux.

## Findings and progress

2026-12-13: `audio-runtime/src/host.rs` owns the output stream and graph
output. A mount supplies a product bus in that process; separate desktop
executables do not share a stream. Ringdown uses the runtime for pattern
audition. `woodshed-playback` supplies the common desktop and browser
backend. [Hosted takes](2026-12-08_hosted_hocket_plan.md) use Hocket's
project model, not a second standalone engine in Woodshed. Wavicle encodes
project media and earlier Woodshed captures. [Stem separation](2026-12-04_hocket_stems_plan.md)
is a standalone Hocket worker with offline playback checks, not a shared
real-time effect.

## Closure carry-forward check (2026-11-03)

Shared capture accumulator/seams extraction is complete only within its recorded CPU/offline scope. Native, reopened-profile, physical-input, mixed-device and latency evidence were not refreshed. Scheduling, clock identity, integrity admission, storage and completion stamps remain product-owned. Original Closure carry-forward.

## Port ruling details

Original ruling, lines 27–45: generic multi-product code belongs in root `crates/`, and a port must not depend on another solely because they share a repository. The independent workspaces retain their own locks, package versions, executable hosts, release tags, indexes and checks. Product-qualified tags are `woodshed-v*`, `hocket-v*`, `redshank-v*`, `ringdown-v*`; Hocket has [retired the updater transports](../ports/hocket/design_docs/RELEASING.md). Preserve this ruling when proposing source placement or releases.

## Portable seam acceptance details

Original F5, lines 351–375: Hocket project/media/store/export/handoff work without device runtime; Redshank shares transitions for actual standalone and Turnstone hosts with explicit playback/microphone capability admission. Shared path crates need independent Git/package sourcing before extraction. Package renaming and browser-preview promotion require explicit product decisions. Project-worker session/generation correlation was historically flagged; recheck the subsequently completed correlation slice before reopening it. Browser fixtures do not prove real clocks, physical capture or durable storage.

## Guitar-specific export follow-up

[Ringdown Patterns](../ports/ringdown/design_docs/2026-12-08_gui_plan.md)
implements the guitar-specific export and explicit USB send alongside
generic MIDI export. The earlier guitar trial established one lead-in bar
and bars 2–5 repeating in 4/4. Check the new app on the device separately;
other lengths, meters, firmware and timing remain unqualified.

## Shared recorder boundary and Hocket adoption

The shared recorder boundary remains: `hocket-model` owns Session/History/Phrase/Layer; `hocket-project` owns portable media, waveform, storage, export and handoff; `hocket-recorder` owns gestures, capture promotion and fallible host-audio seams; `hocket-views` owns shared presentation. The Hocket host owns native devices, identity, workers, dialogs, appearance, updates and lifecycle. Device-free library construction must not open devices or create host services. Since 2026-12-09 ([hosted Hocket plan](2026-12-08_hosted_hocket_plan.md)) Hocket owns Woodshed's Set takes: they are layers in a hosted Hocket session stored under the persona's `hocket/<session>/` prefix. Woodshed owns their placement and timing (`TakeLinks`), accepted backing, custody and WAV export; legacy capture companions are read only for migration. Engines stay separate. Capture completions must remain correlated with session generation, stable target and ticket. [Host-refactor:397–428.]

Shared frame-driven DSP/audio-kernel consolidation is still later work. Done when both product adapters preserve their admitted capture schedules, audio authority, custody, timing and export behavior, with focused shared-boundary checks and separate native/physical gates. The historical standalone packet does not qualify arbitrary sizes, compact scrolling, default startup or physical audio; later native project/handoff and worker correlation have their own bounded evidence. [Host-refactor:430–454, 520–550.]

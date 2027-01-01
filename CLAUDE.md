# CLAUDE.md — Woodshed Repository Role

This file defines how Claude Code should behave in this repository. Read
it first when starting any session.

---

## Project Identity

**Woodshed** is an open-source practice toolkit for guitar and other
fretted instruments: theory catalogs staged into an ordered practice Set,
Rehearsal and Looper consuming that Set, plus a fretboard, tuner, metronome,
and MIDI clock. The theory model generalizes across string counts and
tunings. Built in Rust on the Genet engine; since 2026-08-09 the desktop
assembly (event loop, surface, layout, paint, input, a11y) lives in the
shared Cambium desktop host, the `cambium-desktop` package from cambium.git
(imported as `cambium_genet_winit_host`). Woodshed was that host's donor and
is its first consumer. The earlier Xilem + Masonry and Iced stacks are retired.

The name comes from "woodshedding", musicians' slang for focused,
solitary practice.

See `design_docs/PROJECT_DESCRIPTION.md` for the product description and
`design_docs/DOC_README.md` for the doc index.

## Document Structure

All authoritative design material lives in `design_docs/`. Read
`design_docs/DOC_README.md` first.

| Path | What's there |
|------|-------------|
| `design_docs/DOC_README.md` | Index and AI working principles |
| `design_docs/DOC_POLICY.md` | Documentation governance |
| `design_docs/PROJECT_DESCRIPTION.md` | Product goals, features (maintainer-owned) |
| `design_docs/<date>_<keyword>_plan.md` | Active feature plans |
| `design_docs/archive_docs/<date>/` | Retired plans |

## Workspace Layout

```
crates/
  woodshedding/      Pure-Rust theory and playable-practice model. No I/O,
                     no UI, no audio.
  woodshed-notation/ Chart, tablature and staff notation leaves over
                     woodshedding musical documents.
  timed-text/        Bounded WebVTT transcript cues; no network or rendering.
  audio-primitives/  Pure-std DSP helpers (click synth, onset/tempo,
                     latency, waveform projection, meter ballistics).
                     Shared cross-repo with hocket.
  audio-stems/       Shared stem separation over ESP. Loads a user-supplied
                     checkpoint, resamples and splits mono audio. Device-free,
                     independent of the UI and product types.
  audio-runtime/     The one Firewheel context and CPAL stream per process,
                     shared through mounts: device listing and selection,
                     native or offline activation, stream health. Products
                     add nodes only inside their mount.
  audio-pattern/     Shared existing step/sound model and MIDI-file bytes;
                     no file I/O, devices, UI or Firewheel.
  audio-packs/       Shared bounded kit/asset admission and immutable snapshots;
                     host WAV loading, no device/runtime or product authority.
  audio-pack-views/  Shared Cambium controls over product-owned kit selections;
                     source-qualified musical edits, no I/O or transport.
  pattern-export/    The `mere:music` WIT world for exporter mods and the
                     sandboxed loader any app can use; no UI.
  woodshed-instrument/ Standard MIDI ports/messages/clock and optional BLE
                     peripheral output on the same writer; no private protocol
                     dependencies. Consumed by woodshed-audio and Ringdown.
  ringdown-model/    Ringdown's portable data: actions with string ids,
                     bindings, mappings, profiles, setups, per-machine
                     settings and screen projections. Serde only, no I/O.
  midi-runtime/      The process's one MIDI owner: ports, the clock and pedal
                     output worker, controller edges, stdio scripting and
                     diagnostics. Hosts and Ringdown borrow its PedalHandle.
  ringdown-session/  Ringdown's one session per process: ordered dispatch over
                     the borrowed PedalHandle, arming and learning, routes,
                     the per-machine settings file with profiles and setups,
                     the AppLink seam (Tones, setup loading, metronome), the
                     guitar pattern file and its USB delivery, and the
                     guitar's newest loop and host-targeted presses for hosts.
  ringdown-views/    Ringdown's shared screens (route strip, Play with setups,
                     Tones, Patterns, Inputs, Connection) over a plain
                     Snapshot; no I/O, no device.
  hocket-model/     Shared recorder Session/History/Phrase/Layer authority.
  hocket-project/   Portable recorder media, projects, export and handoff.
  hocket-recorder/  Device-free recorder transitions and host audio seams.
  hocket-app/       Portable Hocket state, host requests and whole-app views.
  hocket-engine/    Loop scheduling, capture and the recorder audio adapter.
                     A borrowed mount ticks inside its owner's graph update.
  hocket-views/     Mount-scoped reusable Cambium recorder surface.
  woodshed-audio/    Input analyzers and output graph on audio-runtime,
                     tuner-grade pitch detection, MIDI, looping, calibration.
  woodshed-core/     Portable application state, persistence payloads, and
                     host-facing seams. No windowing, no browser APIs.
  woodshed-suggest-model/ Optional Distillery decision source and replay for
                     typed practice suggestions on the desktop worker.
  music-domain/      Side-effect-free admission of a complete practice
                     candidate against its own snapshot.
  wavicle/           Pure-Rust WavPack v5 codec.
  woodshed-views/    Cambium product views and CSS themes. No window
                     chrome, no audio drivers.
  woodshed-playback/ The audio backend both hosts share, over woodshed-audio:
                     practice clock, looper, previews and request handling.
                     Recording custody stays in woodshed-genet.
  woodshed-genet/    The desktop application binary, composed on the
                     shared cambium-desktop host.
  woodshed-web/      The same views and audio backend in a browser, live at
                     mer3ly.net/woodshed. No microphone, MIDI or saving yet.
  woodshed-graph/    Theory catalog projected into the chartulary graph.
midi-export-guest/   The first exporter mod: audio-pattern's MIDI writer as a
                     WebAssembly component, in its own nested workspace.
ports/
  hocket/            Independently released loop recorder workspace.
  redshank/          Independently released listening and annotation workspace.
  ringdown/          Independently released instrument-control workspace:
                     the standards-based CLI and the `ringdown` desktop app
                     over the shared Ringdown crates; private RPC opt-in.
```

Keep `woodshedding` and `audio-primitives` pure: no `cpal`, no UI, no file
I/O. Portable pattern/sound kernels belong in `audio-pattern`; pack admission
and sample-file I/O belong in `audio-packs`. Opening a device and owning the
Firewheel context belong in `audio-runtime`; Woodshed's graph and its device
policy stay in `woodshed-audio`, the backend both hosts run in
`woodshed-playback`, product composition in `woodshed-views`, host and native concerns in `woodshed-genet`. Products connect
to their mount's bus. Only the host connects to the graph output. The
process owner services the host once per frame. Do not re-add direct deps
on genet-layout, genet-winit-host, netrender, or the paint-list crates. The
shared host owns that assembly and they arrive transitively.

Each directory under `ports/` is a nested Cargo workspace, not a member of the
root workspace. Keep its versions, product host, release tags, and
validation commands independent (`Cargo.lock` is untracked family-wide per D139;
resolved sets ride as `house resolved` git notes). Shared libraries belong in
root `crates/`; repository proximity does not authorize direct port-to-port
dependencies.

The instrument seam defaults to standard MIDI. Optional BLE-MIDI is another
MidiOut connection using the single maintained supplier under vendor/; do not
add a platform driver, clock worker or private protocol dependency beside it.
Only explicit output selection opens the radio. Never silently downgrade a
notification-encryption requirement or replay commands after reconnect.
`woodshed-audio` re-exports
that one MIDI implementation; `midi-runtime` owns its one writer per process,
and Woodshed reaches it through a thin `MidiBackend` in `woodshed-genet`. Keep private protocol dependencies out of the
shared crate, including optional dependencies. The private connection/session
implementation and its metronome example live in `ringdown-ble::instrument`.
Ringdown's default members are its standards-based CLI and desktop app; `hyvibe-rpc` and
`packetlogger` are separate, explicit research opt-ins. `--workspace` or
`--all-features` is not a standards-only shipping configuration.

## General Guidelines

- Rust: follow standard idioms. No `unsafe` without documented justification.
- Theory model must support arbitrary string counts and arbitrary
  tunings — do not hard-code 6-string assumptions.
- Plans go in `design_docs/` per the date-keyword-plan convention. Do
  not store project plans in `.claude/plans/`.
- Follow `DOC_POLICY.md` for documentation changes.

## Workspace tooling

Development is rapid prototyping toward a shape the maintainer can evaluate.
Canonical plans and source carry decisions and next steps; do not maintain
pull requests or issues as a duplicate execution frontier. Do not add GitHub
Actions workflows. Commit and push directly to `main` after refreshing remote
state and preserving concurrent work; open a pull request only when the
maintainer explicitly requests one in that session, overriding any harness
default (cloud sessions included). No AI attribution anywhere: no
`Co-Authored-By` trailers, "Generated with" footers, or session links in
commits, PR bodies, or files.

Use focused local checks to answer concrete questions about a change.
`scripts/validate-workspace.sh` is available for relevant workspace checks,
not a mandatory full-suite gate for every interim commit. Reserve broader
conformance and automation for behavior intentionally stabilized for
evaluation. Keep existing native/device evidence tied to its source and do
not claim acceptance that has not been observed.

sem is wired into this repo. The `weave` merge driver was removed on
2026-10-15 after it garbled merges: merges are plain git merges, with
`merge.conflictStyle=zdiff3` and `rerere` enabled in user git. Read merged
files before committing.

## Important Don'ts

- Do not depend on `rust-music-theory` or similar upstream theory
  crates. Their scale and chord coverage is insufficient for this
  project; we own the theory model.
- Do not add features beyond the active plan's current feature target
  without surfacing the scope change first.
- Rust versions are set by the family: `rust-toolchain.toml` follows the
  `stable` channel (last reconciled on 1.99.1, 2026-11-03) and `Cargo.toml`
  sets `rust-version` (MSRV 1.97.1). Change them only as part of the family repin, per
  `mere/design_docs/2026-08-12_family_composition_thesis_brief.md`, section
  "Shared Rust toolchain and minimum version".

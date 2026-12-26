# Hocket Port Guide

## Product

Hocket is a cross-platform loop recorder with asynchronous turn-taking. The
core musical gesture is adding a layer to a short loop, then handing a session
to another person when sharing is available. It is not an Ableton-shaped DAW
and it is not a real-time network jam tool.

The default looper-pedal profile starts with four tracks whose unmuted layers
sum. The named Deeler profile starts with ten tracks and selects one active
layer per track. Counts and capture settings are stored in the session so they
remain configurable.

`design_docs/PROJECT_DESCRIPTION.md` is maintainer-owned product authority.
Read `design_docs/DOC_README.md` before planning or changing subsystem scope.

## Workspace

```
crates/
  hocket-headless/  Explicit manual audio-device demonstration (`--run`)
  hocket-genet/     Genet/winit application host and recorder adapters
```

Run the desktop application with `cargo run -p hocket-genet`. The retired
Masonry application and `hocket-widgets` crate are not part of this workspace.

The root `../../crates/hocket-model`, `hocket-project`, `hocket-recorder` and
`hocket-views` libraries supply model, portable project operations, recorder
transitions and reusable Cambium views. The shared `../../crates/hocket-engine`
supplies the Firewheel graph and `EngineAudio` adapter. Standalone Hocket
owns the device. Embedded Hocket ticks on the host's stream.
The root `../../crates/audio-primitives` path dependency provides shared pure DSP helpers. Hocket remains its own nested workspace and release. Do not couple
it to a Woodshed application crate or another port.

`audio-stems` supplies model separation for `hocket-genet` only, off the audio thread.

## Boundaries

- Keep `hocket-model` independent of UI and audio frameworks. Session edits
  that must survive undo or synchronization belong in `Edit` and `History`.
- Keep `hocket-engine` as a runtime projection. It can own real-time graph and
  device concerns, but not authoritative session state.
- Keep portable media/project/export/handoff operations in `hocket-project`.
  It must not depend on Firewheel or CPAL; session and MediaRef identity remain
  in `hocket-model`, and hosts supply storage/identity capabilities.
- Keep `hocket-recorder` device-free: hosts provide fallible audio services;
  capture completion carries the admitted session generation, track and clock.
- Keep `hocket-views` mount-scoped and independent of desktop AppState/services.
  Full and compact presentations consume the same recorder state and actions.
- Keep `hocket-app` independent of windows and devices. Hosts drain commands
  and echo the original ticket with each reply, including cancellations.
- Keep `hocket-genet` thin. Host-local presentation state is acceptable;
  session, media, and collaboration semantics are not.
- Build local durability before peer synchronization: a peer cannot reliably
  import or share a session that the originating host cannot reopen.
- Do not add plugin hosting or an arrange view while the loop recorder, export,
  and hand-off flows are incomplete.

## Workspace tooling

sem is wired into this repo (`weave` was retired 2026-10-15). Workspace
conventions and sem are described once in `Code/AGENTS.md` (imported by
`Code/CLAUDE.md`), which loads for any session at or below `Code`.

## Documentation

Follow `design_docs/DOC_POLICY.md`. Non-trivial work gets a dated plan in
`design_docs/`, whose progress reflects the live code and verification state.
Do not edit `PROJECT_DESCRIPTION.md` without explicit maintainer direction.

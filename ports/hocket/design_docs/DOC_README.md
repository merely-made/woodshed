# design_docs Index

Canonical first-reference document for project documentation. Read this
before any other doc in this directory.

## Project Reference Docs

- [PROJECT_DESCRIPTION.md](PROJECT_DESCRIPTION.md) — Product goals,
  major features, scope. Maintainer-owned (passed by Mark 2026-05-18).
- [DOC_POLICY.md](DOC_POLICY.md) — Documentation governance.

## Active Plans

- [Importing a saved project](2027-01-01_project_import_plan.md) — Review
  an editable copy in Mere and write it through Hocket's music owner.

- [Project library location](2027-01-01_library_location_plan.md) — Select
  a music Mere and keep open recordings attached to their source.

- [Hocket current frontier](2026-11-03_hocket_frontier_plan.md) — Standalone loops, hosted Woodshed takes, stem separation and signed file exchange; remaining collaboration and device checks.
- [Embedded Hocket](../../../design_docs/archive_docs/2026-12-27/2026-12-24_embedded_hocket_plan.md)
  records the completed shared engine, app and panels in Woodshed and Turnstone.


- [Shared data-defined audio packs](../../../design_docs/archive_docs/2026-11-03/2026-09-09_audio_ports_rehome_plan.md#shared-data-defined-audio-packs-2026-10-19)
  — **AP3 bounded native/project acceptance (2026-10-20).** Shared kit/step controls,
  a retained local draft in project saves, MIDI export and worker-rendered drum
  layers use existing app/recorder paths. Handoff carries rendered media;
  Mere's quantized span operation serves hit moves.
  [AP3 receipt](https://github.com/merely-made/woodshed/blob/445b7deca620f598b9ff3141d65c5549ba544d22/validation/audio-packs-ap3_20261020/README.md) records
  actual controls, click-muted graph playback and installation-absent fresh
  reopen with identical MIDI/WAV. Cross-desktop and latency qualification
  remain open; richer composition and FunDSP stay planned.


- [2026-10-11_firewheel_adoption_plan.md](2026-10-11_firewheel_adoption_plan.md) —
  **Consumer/native regression accepted; physical audio open.** The original
  Firewheel 0.14 run at its recorded revision, with 166 CPU checks, twelve
  rendered graph capture/replay/lifecycle tests and 19 reviewed native captures.
  Physical devices and latency remain separate acceptance gates.

- [2026-05-18_initial_plan.md](archive_docs/2026-11-03/2026-05-18_initial_plan.md) **(historical record)** — Initial
  scaffold, workspace skeleton, and feature-target ladder from
  click-track engine through P2P session hand-off.
- [2026-07-08_genet_host_refactor_plan.md](archive_docs/2026-11-03/2026-07-08_genet_host_refactor_plan.md) **(historical record)**
  — **Original host rebuild landed; shared extraction and Woodshed surface adoption implemented.**
  Shared model/project, device-free recorder controller and scoped Cambium
  surface are root libraries. At that point Woodshed mounted the surface through borrowed
  accepted-backing observations and guarded controls over its existing single
  output runtime. The separate adoption receipt records 591 focused cases,
  seven inspected captures, compact reopening and exact media/WAV retention.
  The [hosted recorder](../../../design_docs/2026-12-08_hosted_hocket_plan.md) now owns the takes too. Physical audio remains open.
  UI rebuilt fresh on Cambium (then `xilem_serval`) (the one-screen loop-recorder
  design, not a Masonry port) with `chisel` leaf waveforms/meters and the
  `hocket_engine` spine wired in. The Masonry app + the `mark-ik/xilem` fork
  are deleted family-wide (hocket + woodshed). Deferred follow-ups listed in
  the plan's Progress log.
- [2026-07-10_signed-handoff-envelope_plan.md](2026-07-10_signed-handoff-envelope_plan.md)
  - **PARTIAL.** Signed, complete, recipient-addressed project hand-off bytes
  with durable-sender attestation; raw bytes are not encrypted.
  Durable Windows host identity and portable `hocket-project` branch acceptance
  are landed. The file carrier, recipient exchange and review/accept gestures
  are implemented; bounded native self-addressed acceptance is archived below.
  Branch merge, two-peer transport and physical audio remain separate work. Host sequencing is carried forward in the
  hand-off UI plan below.
- [2026-07-18_handoff-ui_plan.md](2026-07-18_handoff-ui_plan.md)
  - **IMPLEMENTED; BOUNDED LOCAL NATIVE ACCEPTANCE RECORDED.** The pass-the-mic gesture: a file carrier over the
  existing project worker, a copyable contact token with auto-addressed replies,
  incoming staging and review in the circle, and same-session or new-session
  acceptance. Cleartext carrier, stated honestly; encryption and a network
  carrier are later. Project-worker reply correlation is implemented and CPU-qualified on October 16;
  bounded native save/open/export/self-addressed handoff passed in the archived
  acceptance record. Two-peer/network transfer and physical audio remain open.
- [2026-08-08_persona_timeline_design.md](2026-08-08_persona_timeline_design.md)
  - **DESIGN SKETCH** (from Mark, no implementation planned). A persona as a
  lens over the session: click a participant, see their contributions laid out
  linearly with breaks where the turn passed, plus a combined loopline of
  everyone's turns in order. Grounds the concept in what the model records
  (authorship exists only in the signed hand-off envelope; `HistoryNode` and
  `Layer` carry no author). Its accept-time turn mark is superseded by ruling 5
  (2026-10-14): turn marks and per-node authorship enter `hocket-model` as
  per-turn signed operations. Names the owning layers (sceno
  timeline scene, platen/forme arrangement, sprigging regions; hocket supplies
  the musical reading), and draws the doctrine line: provenance reading yes,
  editing from the timeline is the arrange-view canary.
- [2026-07-24_auto-update_plan.md](archive_docs/2026-11-03/2026-07-24_auto-update_plan.md) **(historical record)**
  - **H1-H4 (Windows) LANDED**; its interim `HOCKET_UPDATE_POLICY` env setting
  retired 2026-08-06 by the update-settings plan above. Configurable auto-update: a platform-neutral
  policy/status layer (four real policies, a status variant per real state,
  no placebo spinner) over an `UpdateTransport` seam, driven by an armillary
  worker off the UI thread. Its Luggage and Velopack transports were deleted
  2026-12-04 (no update system of our own; see RELEASING.md); the seam stays.
  Proven end to end on Windows: an installed 0.1.0 updated itself to 0.2.0
  through a signed feed, and a tampered artifact was refused. macOS and
  Linux legs remain, plus the in-app action buttons and OS install-trust
  signing.
- [RELEASING.md](RELEASING.md)
  - How to cut a Hocket release with `cargo-packager` (no update mechanism): the
  signing key, per-host formats, and the two silent packaging traps that
  will otherwise ship a mislabelled binary.
- [2026-07-11_real_waveforms_meter_ballistics_plan.md](archive_docs/2026-11-03/2026-07-11_real_waveforms_meter_ballistics_plan.md) **(historical record)**
  - **LANDED.** Real cached summed/per-layer waveform projections through
  responsive Chisel leaves, plus shared configurable meter ballistics.
- **WavPack codec — founded as wavicle, wired into Hocket.** The pure-Rust
  WavPack codec was founded 2026-07-15 as **wavicle**, now
  [`crates/wavicle`](../../../crates/wavicle) in this repository. Its plan lives in that
  crate's `design_docs/`; the
  pre-founding copy is archived at
  [archive_docs/2026-07-15/](archive_docs/2026-07-15/2026-07-15_wavpack_codec_plan.md).
  M6 landed 2026-07-18: `project_store` media is now `.wv` via
  `wavicle::encode_float`/`decode_stream`, with `MediaRef` still BLAKE3 over the
  decoded f32 samples. WAV is retained only for the offline mix export.

## Appearance acceptance

- [Host acceptance receipt](https://github.com/merely-made/woodshed/blob/445b7deca620f598b9ff3141d65c5549ba544d22/ports/hocket/design_docs/receipts/host_acceptance_20261011/README.md) —
  Committed-source Tabard regression, fresh appearance reopening and recorder
  controls after close/readback hardening; 19 reviewed native captures.

- [Coherent-family appearance reopen](https://github.com/merely-made/woodshed/blob/445b7deca620f598b9ff3141d65c5549ba544d22/validation/port-reopen_20261011/README.md) — Later committed-source reopening restores HocketAcceptance/Dark and unchanged recorder state; two reviewed captures.
- [Tabard native receipt](https://github.com/merely-made/woodshed/blob/445b7deca620f598b9ff3141d65c5549ba544d22/ports/hocket/design_docs/receipts/tabard_20261011/README.md) — Shared application appearance, authoring, Save/Apply, four modes and fresh reopen; 102 CPU assertions and 17 native captures accepted.


## Audio consumer acceptance

- [Standalone Firewheel consumer receipt](https://github.com/merely-made/woodshed/blob/445b7deca620f598b9ff3141d65c5549ba544d22/ports/hocket/design_docs/receipts/firewheel_20261011/README.md)
  — Exact provider/consumer hashes, locked workspace and offline graph tests,
  gain correction reproduction, five native recorder/appearance processes and
  two fresh appearance reopens; physical audio qualification remains open.

## Archive

### Archived checkpoint: 2026-11-03

Completed bounded work and superseded prototypes are preserved whole.
Open product and qualification work retains its current owner; archival
adds no native, device or cross-platform acceptance.

- [Audio Device Selection Plan](archive_docs/2026-11-03/2026-07-09_audio-device-selection_plan.md)
- [Free-Loop Export Duration Plan](archive_docs/2026-11-03/2026-07-09_free-loop-export-duration_plan.md)
- [Honest Local Session Plan](archive_docs/2026-11-03/2026-07-09_honest-local-session_plan.md)
- [Loop Export Plan](archive_docs/2026-11-03/2026-07-09_loop-export_plan.md)
- [History Branch Retention Plan](archive_docs/2026-11-03/2026-07-10_history-branches_plan.md)
- [Open, Non-Lock-In Project Format](archive_docs/2026-11-03/2026-07-14_open-project-format_plan.md)
- [Hocket Update Settings Persistence](archive_docs/2026-11-03/2026-08-06_update_settings_persistence_plan.md)
- [Native project and handoff acceptance](archive_docs/2026-11-03/2026-10-16_native_project_handoff_plan.md)
- [Project-worker request and session correlation](archive_docs/2026-11-03/2026-10-16_project_worker_correlation_plan.md)
- [Muniment Project Store Plan](archive_docs/2026-11-03/2026-07-09_muniment-project-store_plan.md)
- [Project Controls Plan](archive_docs/2026-11-03/2026-07-09_project-controls_plan.md)
- [Hocket host acceptance and manual audio demonstration](archive_docs/2026-11-03/2026-10-11_host_acceptance_plan.md)

- [2026-10-11 Tabard adoption](archive_docs/2026-10-11/2026-10-11_tabard_adoption_plan.md) — Landed application appearance and qualification.
- `archive_docs/` — retired plans and superseded notes (created on
  first archive).

## Working Principles for AI Assistants

- **Appearance is presentation, separate from recorder truth.** Use Tabard, Tinct, the shared workshop/native binding and Cambium title bar. Save registers a definition; explicit Apply alone replaces the installed snapshot, including same-identity edits. Mesquite owns native scenario and capture behavior.
- **Accepted close preserves scenario evidence.** An unfinished Mesquite lane
  receives `request_close` and finishes its queued readback and interrupted
  receipt before the host exits. Dirty-close cancellation keeps the lane live.

These principles apply to AI-assisted work on this project. Update this
section whenever a durable working insight emerges from a session.

- **The model is framework-agnostic.** `hocket-model` does not depend
  on cpal, xilem, masonry, or any UI/audio framework. The audio
  engine, the UI, and the sync layer all consume it as a peer.
- **The UI rides Genet, not Masonry (from 2026-07-08; current host 2026-09-02).**
  The active host is `cambium-genet-winit-host`, with chisel leaves for waveform
  and meter drawing. Structure is native Cambium views plus tinct CSS. The
  Masonry application and fork were retired; the audio spine remains
  independent. See
  [2026-07-08_genet_host_refactor_plan.md](archive_docs/2026-11-03/2026-07-08_genet_host_refactor_plan.md) **(historical record)**.
- **Async-first collaboration**, never real-time multiplayer jamming.
  The product's identity is sequential turn-taking: one signed operation per
  turn on a coop over Stickleback, with Gemot write delegation (ruling 5, Mark
  2026-10-14, in the root
  [survey brief](../../../design_docs/2026-10-14_dsp_graphshell_hocket_survey_brief.md)).
  That shape must not erode into "everyone plays together over the net" as
  a primary mode.
- **Hand-on-instrument flow.** Borrowed from Deeler's design north
  star. UI decisions are evaluated against whether they let the
  musician keep their hands on the instrument. Big buttons, minimal
  modes, count-in countdowns, no clicking-around-to-arm-a-track
  ceremonies.
- **Defaults, not limits.** The looper-pedal default is four tracks with
  layered overdub. Deeler is a named ten-track, SelectOne profile. Track count,
  phrase length, capture settings, and playback mode remain session settings;
  use `Vec` and runtime-known counts in the model.
- **"Pass the mic" is the north-star metaphor.** The collaboration
  model is the digital equivalent of passing a mic around in a circle
  and building loops turn by turn. UI and protocol decisions should
  honor that — sequential, polite, asynchronous. Latency is not our
  friend; we don't fight it, we route around it.
- **Strict cap doctrine — loop-first, not DAW.** Every proposed
  feature must answer: *does this serve the passing-the-mic
  workflow?* If yes, consider taking it. If it serves traditional
  DAW workflows instead, defer it or skip it. The arrange view is
  the single feature that could turn Hocket into something a person
  uses *instead of* a DAW — add it deliberately and only after the
  loop-recorder identity is solid. The failure mode to avoid: "loop
  recorder that grew DAW features and now is worse than both."
- **Firewheel is the audio substrate.** Not Dropseed (back-burner),
  not a SequencerEngine wrap (placeholder from FT1). At FT3b-prime
  the engine moves to a Firewheel graph: loop tracks as sample-player
  nodes, mix bus, input capture node, optional click node. The independent
  workspace pins the standalone owned 0.14 fork by exact Git revision for
  bounded stream nodes; native consumption and physical audio acceptance
  remain separate from provider qualification.
- **hocket-model is the authority; Firewheel is the runtime.**
  Session truth lives in the model; the audio graph plays the
  *projected state*. Don't let runtime concerns leak back into the
  model (no transport-dominance, no graph topology bleed-through).
- **Reuse suppliers and admit data packs (2026-10-19).** Assess existing Rust
  components and reuse the Woodshed sequencer before adding DSP or authoring.
  Bundled and user-installed TOML/JSON definitions plus assets compose supported
  devices through Firewheel, with parameter-generated controls. The
  [shared plan](../../../design_docs/archive_docs/2026-11-03/2026-09-09_audio_ports_rehome_plan.md#shared-data-defined-audio-packs-2026-10-19)
  owns the assessment and admission contract. CLAP/VST3/LV2/AU and plugin GUI
  hosting remain outside v1; session/history remains Hocket's authority.
- **Layers are primary.** A track is an append-only stack of captured layers.
  Looper sessions sum unmuted layers; the Deeler profile selects one existing
  layer. Do not introduce a second variation-slot data structure.
- **Local-only transport for v1.** Each peer has its own playback
  head. Recording lock prevents two peers from capturing into the
  same track on the same turn; CRDTs apply to shared session structure
  (track existence, turn ownership, mute, locked BPM), never to audio
  data. Solo is local monitoring state.
- **No lock-in — the project file is a container, not a cage.** A `.hock`
  file must be openable, and the audio inside importable, without Hocket or a
  bespoke converter. The specialty-project-format norm (opaque, app-only) is a
  failure mode we reject as product identity, alongside plugin gravity and
  DAW scope creep. Long-term target is a zip container of standard-audio media
  plus documented structure. A `.hock` is a zip of `manifest.cbor`
  (self-describing CBOR), `media/<hash>.wv` (lossless WavPack via wavicle), and
  `meta.json` (provenance), over a Muniment `ZipBackend`. Offline rendered
  exports use WAV; project media preserve floating-point captures in WavPack.
  FLAC was evaluated and rejected for that storage requirement. See
  [2026-07-14_open-project-format_plan.md](archive_docs/2026-11-03/2026-07-14_open-project-format_plan.md).

## Reference reading

Hand-picked technical references that inform Hocket's architecture:

**Realtime audio engineering:**
- Bencina, ["Real-time audio programming 101: time waits for nothing"](http://www.rossbencina.com/code/real-time-audio-programming-101-time-waits-for-nothing)
- Bencina, ["Interfacing Real-Time Audio and File I/O"](http://www.rossbencina.com/code/interfacing-real-time-audio-and-file-io)
- Renn-Giles + Rowland, "Real-Time 101 Parts I & II" — ADC19 (YouTube)
- Doumler, "Using Locks in Real-Time Audio Processing, Safely" — ADC20
- Doumler, "What is Low Latency C++?" Parts 1 & 2 — CppNow 2023
- Doumler, "Thread synchronisation in real-time audio processing with RCU" — ADC
- Renn-Giles, "Real-Time Confessions in C++" — ADC23

**BillyDM blog (read in order for the Dropseed→Firewheel arc):**
- [DAW Frontend Development Struggles (2023-02)](https://billydm.github.io/blog/daw-frontend-development-struggles/)
- [Why I'm Taking a Break from Meadowlark (2023-04)](https://billydm.github.io/blog/why-im-taking-a-break-from-meadowlark/)
- [Clarifying Some Things (2023-05)](https://billydm.github.io/blog/clarifying-some-things/)
- [Rust vs C++ (2023-06)](https://billydm.github.io/blog/)
- [Accurate Timekeeping in a DAW (2022-11)](https://billydm.github.io/blog/) — directly relevant to optional-master-clock design

**Architecture references:**
- [Firewheel design doc](https://github.com/BillyDM/Firewheel/blob/main/DESIGN_DOC.md)
- [CLAP spec](https://github.com/free-audio/clap) — headers themselves are the spec
- **Share with Woodshed, don't fork.** Hocket consumes focused shared crates
  such as `audio-primitives` via path dependency. Keep application-level
  dependencies one-way and extract further only when both projects need them.
- **Merely family naming.** Crates use `hocket-*`. The bare `hocket` name is
  claimed on crates.io (0.0.1, 2026-07-14), so the umbrella name is ours to
  publish under when we want it.
- **The project was named Strophe until 2026-07-14.** A hocket splits one
  melodic line between voices, each sounding while the others rest — the
  pass-the-mic model in a word. The rename also freed us from the bare
  `strophe` crate name, squatted since 2016 by a dead redirect. Durable
  strings changed with it: the project extension is `.hock`, the bundle
  keys are `hocket/manifest` + `hocket/media/`, the hand-off salt is
  `hocket/handoff/v2/`, and the host identity lives under a `Hocket` data
  root. A one-time migration re-seals a pre-rename local identity so an
  existing fingerprint survives; no other legacy path is kept.

Custody client receiving (2026-11-04) is tracked in Woodshed's
[preservation plan](../../../design_docs/2026-11-03_preservation_input_admission_plan.md#custody-client-receiving-2026-11-04). Hocket keeps its independent lock and persona-consent behavior.

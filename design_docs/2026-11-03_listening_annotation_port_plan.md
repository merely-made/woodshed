# Redshank listening and annotation

Historical source: [Redshank: listening and annotation port plan](archive_docs/2026-11-03/2026-09-01_listening_annotation_port_plan.md).

**Status (2026-12-13):** desktop listening, annotation, representation comparison and explicit local realignment implemented. Real-episode drift, device and receiving-host checks remain open.

## Boundaries
Retain the original product ruling and host boundaries at original lines 35–81: Redshank owns listening/annotation semantics and independent storage; host-specific surfaces and custody remain with their owners. One audio authority coordinates playback. Turnstone and Woodshed integrations require their own receiving qualification.

## Open work and done conditions
Verify Phase 6 on real episodes with changed ads, shifted passages and
ambiguous matches. Preserve the original note, voice body and span across
restart; refuse stale or low-confidence results. Confirm native note editing,
offline reopen, physical microphone permissions, voice privacy and custody.
Exercise each receiving host with its own playback and storage services.

## Findings and progress, 2026-12-13

- Desktop: local files, range streaming, RSS/Atom, manual refresh, queue,
  resume, cache and explicit removal. Settings expose refresh, download and
  reclamation choices, but `desktop/src/session.rs` uses the eviction ranking
  to count bytes. Scheduling, automatic downloads and eviction need workers
  and restart/failure checks before those preferences can be relied upon.
- `desktop/src/main.rs` implements rate, volume, capture ducking, text and
  voice notes, transcript fetch, Web Annotation export and explicit
  realignment. `desktop/src/session.rs` retains the press and adjusts the
  anchor by the reaction offset. A voice note's timestamp and its audition
  are separate actions.
- `model/src/lib.rs` distinguishes Same, Different and Unproven. A known
  original time can be opened explicitly as approximate. Realign needs a
  fingerprint and a downloaded copy. `playback/src/alignment.rs` searches
  that copy; acceptance rechecks the target. The result is a separate point,
  not a rewritten original or a guessed span end. Regression coverage:
  `model/tests/representation_identity.rs` and `model/tests/alignment.rs`.
- The [browser host](../ports/redshank/web/README.md) is an in-memory
  presentation fixture. It does not perform desktop playback, downloading,
  saving or microphone capture. See the [GUI plan](2026-11-03_redshank_gui_implementation_plan.md)
  for presentation and accessibility acceptance.

## Specific ownership and representation contract

The original 2026-09-20 ruling assigns the general media-player contract to Genet and decoder/backend to Mere net-media; the port owns library, queue, progress, settings, notes and reusable product surfaces. Persona-held state goes through the device resident; local-only listening stays in the host. Standalone fetch uses netfetcher and the Mere ranged contract; standalone owns one audio runtime/device connection, while Turnstone supplies host services. Wavicle is a codec leaf. Source original 35–77. Verify current adoption before describing the 2026-09-20 design as shipped.

Phase 6 done conditions are byte-distinct responses with distinct identities; direct reopen only on proved identity; visible mismatch with original target retained; inserted-gap, shifted-content and low-confidence refusal fixtures; any remap creates a derived target and preserves the original. The approved three-way identity rule is same bytes, different bytes, unproven: complete digest has priority; equal strong ETags at the same final URL prove identity; unequal known lengths disprove it; weak/changed ETags and Last-Modified plus equal length remain unproven. Original 957–990.

## Sovereign and embeddable surface acceptance

Phase 4 remains governed by original lines 503–522: standalone subscribe/play/seek/resume/queue/cache; compact Player and Capture mount independently of Library; every transport/capture action has screen-reader naming and keyboard access; missing devices, offline sources and cache exhaustion have useful degraded states; headed playback/restart/resume and text annotation complete the flow. Recheck later implementation before claiming any item open or complete. The prior-art ruling (1331–1351) uses donors by seam, not as a whole-app fork, and requires provenance and licensing for borrowed work.

Current-source pointer: `ports/redshank/model/tests/representation_identity.rs` and `ports/redshank/desktop/src/session.rs`; source presence is not a fresh real-episode or host-acceptance run.

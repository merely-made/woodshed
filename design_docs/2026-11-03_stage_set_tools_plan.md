# Stage, Set, Tools and practice

Historical source: [Stage, Set, Tools, Rehearsal, and Looper Plan](archive_docs/2026-11-03/2026-07-11_stage_set_tools_plan.md).

**Status (2026-12-13):** in progress. Stage, working and retained Sets,
Rehearsal, the Looper and the browser Stage are implemented. The release
criterion is still a playable path from discovery through practice history
to a useful next choice that survives reopening.

## Practice and transition design, 2026-12-13

[Practice comparisons and playable transitions](2026-12-13_practice_transitions_plan.md)
refines connected practice and the transition drill. The catalog remains
the neck reference; Card and candidate overlays do not change that selection.
Choosing a position changes what is played and staged. The Set still derives
`Next` from order; a directed pair can additionally own named musical
instructions. Inspecting a change, editing it and practising it have
different effects. The Set stores versions; the practice clock resolves their
timing for full and pair playback. See D12–D15 for Manual cues and placement conflicts.

## Findings and progress, 2026-12-13

- `woodshed-views/src/stage/related.rs` offers the note clock by default
  and the graph by choice. Comparing pitch classes is not a voice-leading
  assignment. See [musical projections](2026-11-03_musical_projections_plan.md).
- The [suggestion tray](2026-12-04_practice_suggestions_plan.md) admits
  rules and optional model proposals through the same checks. Accept
  revalidates the working Set and records the choice. A suggestion or
  acceptance does not establish that a transition was played.
- [Hocket owns takes](2026-12-08_hosted_hocket_plan.md). Woodshed owns
  placement, timing and the active phrase per occurrence. [Guitar setup
  links](2026-12-12_card_setup_link_plan.md) are separate from recordings
  and from portable Cards. The two hosts share views, but the
  [browser](2026-11-03_genet_host_cross_platform_plan.md) does not save or record.

## Boundaries and standing decisions
One Set owns authored Card occurrences; the session Overview and tools project it. Exploration never silently edits the Set. Preserve catalog entry, configured material, playable realization and occurrence identities separately. Source: original Product model and connected exploration, lines 483–855. The 2026-10-11 release ruling says: “no GitHub workflows and no default pull-request review step.” Source: original lines 1089–1092. Explicit release instruction remains necessary.

**Overview naming (Mark, 2026-11-04).** The workspace view over `woodshed-core` `session_overview` (`WorkspacePanel::Overview`) is labelled **Overview**, formerly "Mere". Lowercase mere is the data domain, not a panel. **Reservoir** is the name this view earns once it can browse other domains' meres (the [DSP/Graphshell/Hocket survey](2026-10-14_dsp_graphshell_hocket_survey_brief.md#three-readings-of-graphshell-in-woodshed)'s reading (c)); today it shows one domain.

**stage_set_tools D1: search results open on focus only (Mark, 2026-11-24).** "Open on focus only (Recommended)." The corpus search results list opens when the search field takes focus. Applying a hit closes it, and so does restoring a query with a session or a catalog exploration. A restored query stays in the field, because search still travels with its exploration (original line 611). Options not taken: reordering the test to click the staging targets before setting the query (a restored query would still cover the Stage); laying the results out in the page flow at narrow widths (shifts the layout, list still always open); reverting or flagging genet `cbca38fe` (undoes a CSS 2.1 Appendix E fix genet had recorded as a defect). Evidence: "Search results over staging targets, 2026-11-24" below.
Links: area Stage search · draws on genet:cbca38fe · governs crates/woodshed-views/src/stage.rs search_view · summary search results open on focus, never on restore

### Related list and inspection, 2026-12-13

`merelyllc.com/assets/graph-panel.js` pairs a filterable project list
with the selected project's incoming and outgoing links. That host panel
is separate from the music app. In `woodshed-views/src/stage/related.rs`,
`panel` requests up to six suggestions (`RELATED_LIMIT`), with reasons,
comparison and a separate reading of assertions. The graph and clock are
alternative readings of the same material.

**Open design question:** keep the six rows alone, expand on demand into
a searchable list, or replace the rows with list/detail navigation? A
larger list would need the eligible set before truncation, retaining
musical ranking, direction and reasons. Filtering or inspecting a result
must not stage it. Any change belongs in the shared Stage, not site CSS.

## Open work and done conditions
- P1–P3: separate shell and section coordination, complete one-owner settings and explicit staging/tray interactions. Done when sections can change independently, host contains no product composition, settings and routes resolve to owned state and saved session reopening works (1393–1450).
- Connected practice: implement bounded cross-catalog relationships with explained reasons, explicit audition/stage/replace, shared realization for fretboard/audio/rehearsal, and durable event-time history. Done when chord→arpeggio→Set→rehearsal, chord/scale/progression, transition drill, exercise discovery, history-informed exploration and constrained passage paths meet original individual conditions (823–839), including duplicate material, tuning/capo, missing inputs, pause/edit, keyboard/list parity and reopen. Human musical usefulness, acoustic and native evidence are separate.
- P4: complete P4f explanations, keyed-instance relations, fretboard/catalog context and semantic zoom without changing Set authority. P5/P6 bounded accomplishments do not settle remaining full articulation, keyboard and listening acceptance. P7: verify saved backing and recorded takes together across restart, physical capture, drift, unavailable media and source changes. Exercise the exported project in standalone Hocket. P8: narrow and high-scale clipping, accessible names and targets, touch/reduced motion, cross-platform presentation and release acceptance (1451–2435).
- Release: named revision, clean locked graph, platform archive/checksum, extracted launch, isolated save/reopen and known limits. 1.0 requires a persisted material→playable route→honest history→intelligible next-step flow, recovered after reopening (1081–1170).
- Catalog expansion and musical syntax: previewed recipes lower to matching explicit Cards; support realizations before advertising audition; validated packs have stable identity and provenance. Musical syntax remains a design problem; Knot owns linguistic records (1114–1157).

## Deferred and unresolved
Sampler full scope remains deferred. From approved prototype carry: distinguish explicit Record from Play and editing selection from moving playhead; per-bar tempo/meter/subdivision and multi-bar copy need current-source review. Mark chose a one-bar click count-in and sampler scope A (waveform, gain/reverse/normalize, replace/overdub; trim deferred); older no-track, dry and no-song-MIDI scope rulings are dated, requiring reconciliation with later design, not blanket permanent bans. Prototype sources: `archive_docs/2026-11-03/2026-05-16_song_mode_integration.md`, `archive_docs/2026-11-03/2026-05-19_song_timeline_layers_plan.md`. Cross-platform native, physical microphone, audibility, latency and human musical review remain open.


## Findings and progress

The successor initially added no fresh gates. H8 adds the bounded software
finding below; headed, audio and hardware acceptance remains separate.
Recheck open work against current source before implementation.

## Closure carry-forward check (2026-11-03)

The completed Mere-take, arrangement-observation, passage-selection and relationship-source-return records do not qualify physical microphone, audibility, audio quality or latency; arrangement and relationship consolidations add no fresh native GUI acceptance. New-take fallback placement is bounded label clearance, not arbitrary authored-overlap solving. Source: original Closure carry-forward.

The older composable-surface Form B vision describes simultaneously resizable and persisted fretboard, tuner and metronome, tuner pausing other sound, shared exercise/progression clock, progression chord grid and custom exercises/progressions/tunings as 1.0 vision. Treat it as dated design intent requiring reconciliation against later Stage direction, not a new mandate or implementation claim. Source: `archive_docs/2026-11-03/2026-05-21_composable_instrument_surface_plan.md`.

## Specific Stage and responsive acceptance

P3 requires every catalog kind to stage valid Cards, previews exact multi-Card results before insertion, and tray selection/reorder/duplicate/remove/timing/touch/placement/clear/save/load without a separate Rehearsal or Looper material editor (original 1432–1449). P4 retains full theory-map catalog, keyed-instance relationships, fretboard Space and replacement of hand-rolled Related placement as checkable obligations (1451–1457). P8 retains the 420px toolbar overflow, 125% graph clipping, edge/text separation, recorded-loop glyph, compact filmstrip access and stale edit notice as named recheck candidates; verify current code before labeling each unresolved. Original 2390–2434.

## Additional prototype intent and review question

Retain recipe-derived Card provenance and individual edits without implicit resynchronization; spatial setting is independent of sequence time. The historical generic-resolver convergence was expressly declined; rich lens rendering and touch remain with their current owners. Original 2026-11-03 prototype carry. **Review question:** where the chosen Form B surface conflicts with the newer Stage direction, which concrete behavior should govern? Preserve the dated choice pending an explicit ruling. Sample slots/import were alternatives, not approved requirements.

## Acceptance boundary

The [hands-on checklist](2026-12-07_hands_on_checks.md) covers the shared
stream, guitar controls and exported takes. A project round trip in a test
does not establish audible playback or presented-frame behavior.

## Capture custody and discovery contracts

P7 verifies immutable content-addressed PCM companions before atomically replacing session references. A failure before reference publication preserves the previous saved state and the live take; a readback failure after publication is reported as unconfirmed, without rollback. Unavailable references remain visible with explicit Clear. Set and Card identities survive reorder; captured-clock changes are refused until Clear, and replacement while capture is busy is refused. Existing clocks and PCM remain unchanged. P7b has bounded Seconds qualification; full saved-song PCM/migration, unsupported Manual/Reps/eventless cases and hardware acceptance are separate. Original lines 2111–2185, 2240–2253.

Relationship queries disclose bounded search and truncation, unsupported constraints, competing readings and all applicable reasons. Hard constraints remain distinct from preferences; an exercise's teaching purpose is not inferred from its title. Practice observations retain event-time realization and context, rather than interpreting old events through current settings. Original lines 731–813. These are accepted contracts and done conditions; their inclusion does not by itself establish current implementation.

### Overview process-count assertion, 2026-11-04

H8 source-split qualification reproduces the existing root-workspace failure
`stage::overview::tests::navigation_and_graph_inspection_do_not_start_or_pause_live_processes`
in `crates/woodshed-views/src/stage/overview.rs`: actual process count 2,
expected 3. That source is unselected and its assertion remains unchanged.
Resolve the intended process-count contract and reconcile the projection or
fixture in this owning feature lane; done when the existing case passes
without weakening the navigation/process-ownership contract. The source-split
[receipt](archive_docs/receipts/2026-11-03_source_splits_plan_receipts.md) records
the untouched baseline and post comparison. This is not a new device or
headed acceptance claim.

**Resolved 2026-11-05.** The projection was right and the fixture stale.
Since `ce91af79` (2026-10-25) the Overview's tuner process projects
host-observed listening (`tuner_is_listening`: `tuner_active` with admitted
input), never the enabled control, per `AudioAvailability`'s contract. The
test enabled only the control, so the tuner node was absent. The fixture now
reports admitted input and an active tuner; the assertion and the
navigation/process-ownership checks are unchanged. Checks are in the
[receipt](archive_docs/receipts/2026-11-03_stage_set_tools_plan_receipts.md).

### Overview label, 2026-11-04

Progress: `WorkspacePanel::Overview` is labelled "Overview", formerly "Mere"
(`crates/woodshed-views/src/workspace.rs:51`); the `woodshed-genet` layout
selectors follow, as do the Overview title, its accessible graph name,
notices, the relationship editor's Back action, the Related graph arrangement
setting and the `scenarios/*.scn` panel clicks (scenario file names keep
their historical `mere_` prefixes). Saved workspace snapshots carry tile titles, and restore
requires the registered title, so a layout saved as "Mere" would have failed
closed and the desktop host would have refused writes for that session
(`crates/woodshed-genet/src/session.rs:66-69`). Restore now admits exactly
that former Overview title and rewrites it to the current label; any other
altered title still fails closed. The
[receipt](archive_docs/receipts/2026-11-03_stage_set_tools_plan_receipts.md)
records the checks. Native GUI and headed acceptance of the label are not
claimed.

### Related note clock, 2026-12-12

Ruling: the Related swatch draws the current material as a shape on the
circle of fifths, and this is the default; the node graph stays selectable.
`RelatedSettings::reading` (`NoteClock`, `Graph`) is this device's view and is
cycled from Settings, Stage, "Related reading". Geometry and the
shared/added classification are in `woodshed-core/src/note_clock.rs`, the view
in `woodshed-views/src/stage/note_clock.rs`, the paint in
`woodshed-views/src/leaf_sync/note_clock.rs`.

The current implementation compares a suggestion at the browsing root.
The new design requires independently rooted candidates through audition and Add.
Progressions and exercises have no fixed pitch-class set, so they show the
graph. A Tonnetz reading is not offered: the lattice in `tonnetz.rs` places
only major and minor triads, so most materials would have no position.

### Search results over staging targets, 2026-11-24

Finding:
`layout_tests::independent_instances_keep_background_rehearsal_and_explicit_staging_bound_to_their_owners`
(`crates/woodshed-genet/src/layout_tests.rs:181`) failed at 420 px. Its
exploration sets the query "Minor". The open results list is absolutely
positioned under the nav-row field with z-index auto
(`crates/woodshed-views/src/stage.rs:3820`), and at narrow widths it hangs
over the top of the Stage. A centre click on "Working Set 1 copy" (152, 194,
145, 32) landed on the "Minor Pentatonic" search label (30, 204, 278, 15).
At 1100 px the list sits clear of the targets. The cause is genet `cbca38fe`
("Paint auto z-index siblings in tree order", 2026-11-17). It moves
positioned boxes with z-index auto into the positioned phase for both paint
and hit testing. That follows CSS 2.1 Appendix E, and genet's 3D-transforms
plan had recorded the old order as a defect on 2026-09-15. The test had
passed only because the Stage, later in the document, painted over the list.
Bisect, with locks from the resolved notes: Woodshed `9d21b785` with genet
`d7cf480a` passes; the same lock with genet `cbca38fe` fails. Woodshed
`376d8941` (genet `6f058b9f`) passes, and `6873c0e7` (genet `41e70983`)
fails, before the Winit port. Graphshell plays no part. The same layout
means a restored exploration's query covers the Stage in the app, not only
in the test.

Progress: D1 landed. `UiState::search_open` (`stage.rs:1287`) is opened by
the field's focus handler in `search_view` (`stage.rs:3785`). It is closed by
`apply_search_hit` (`stage.rs:1946`), by session restore (`stage.rs:2714`)
and by `apply_exploration` (`stage/instances.rs:27`). The new
`search_results_open_on_focus_and_stay_closed_for_a_restored_query`
(`layout_tests.rs:1955`) is the positive control: a set query stays closed,
focus opens the list at both widths, and a hit closes it. The
[receipt](archive_docs/receipts/2026-11-03_stage_set_tools_plan_receipts.md)
records the checks. Native scenarios, including
`working_instances_narrow.scn`, and real-window focus were not run.

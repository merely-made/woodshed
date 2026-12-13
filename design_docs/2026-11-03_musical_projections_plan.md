# Musical projections

Historical source: [Musical Projections Plan](archive_docs/2026-11-03/2026-09-04_musical_projections_plan.md).

**Status (2026-12-13):** in progress. Related opens on the note clock;
the graph remains selectable. S1–S4 below concern the musical interpretation
and interaction beyond that comparison.

## Findings and progress, 2026-12-13

`woodshed-core/src/note_clock.rs` orders twelve pitch classes in fifths
from C and classifies shared and added notes. `woodshed-views/src/stage/note_clock.rs`
presents the comparison for pitched material in desktop and browser.
Progressions are named rather than drawn as a single pitch set. The
[Stage ruling](2026-11-03_stage_set_tools_plan.md#related-note-clock-2026-12-12)
makes this a device-local reading. A shared pitch class says nothing about
which string, finger or voice moved. The suggestions ledger records choices,
not exact performance of the corresponding transitions.

## Comparison design, 2026-12-13

[Practice transitions D1–D4](2026-12-13_practice_transitions_plan.md#decisions)
add the shared overlay and note/degree grid contract. Keep pitch-class
matching, registered voice movement, physical contact changes and authored
techniques distinct. A graph edge cannot establish a slide, tied note or
performed transition. The Set owns the instructions and its runner supplies
traversal evidence.

## Scope
This plan supports Stage P4e/P4f without making projections authoritative over the Set. Existing Circle, Tonnetz, selected-shape and anchored motion slices are bounded; S1, S2 and S4 are partial and S3 remains planned except for explicitly qualified slices. Source original lines 1–48.

## Work and done conditions
- S1: distinguish the catalog symmetric nearest-neighbor metric from one-to-one assignment and define unequal-cardinality/unmatched cases before changing interpretation. Verify C/Cmaj7 and the documented tritone counterexample (502–519).
- S2: per-focus complete cost table independent of visible edges, explicit unavailable values, radius scaling and repeated zero-cost overlap handling; filtered edges must not displace or hide reachable nodes (520–524). Multi-card selection and reading policy remain work.
- S3: distinguish catalog aggregate interest/practice from occurrence-level evidence; never imply exact pair traversal without event-time Set/Card provenance. Distinguish never practiced from stale (525–530).
- S4: maintain one resolved setup for audition and board comparison, including tuning, capo, concert pitch, bass/inversion, fret limits and invalid indexes. Test real enumerated voicings and consistent selected-card board; finger contacts, comfort, phrase search and shared geometry are separate (531–536, 709–718).

## Deferred and qualification
Broader catalog relationships, persisted anchor, Stage layout, keyboard, human listening and articulation acceptance remain separately gated. Every new bounded musical slice requires reviewed done conditions; research and browser proof do not implement S1–S4.

## Evidence and shape detail

S3's original done conditions (390–409) require distinct recorded-practice heat, least-practiced and longest-ago visibility filters including never-practiced, catalog-matched transition evidence with traversal count, and persisted filters. Avoid presenting catalog aggregate as occurrence proof. S4 (411–500) preserves explicit `None` all-tone state, shape fingerprint/profile guarding durable identity, typed unavailable outcomes, capo physical/relative fret distinction, re-entrant lowest-sounding-pitch bass, Solo/Mute semantics and exact setup equality. Fingering, barres, stretch and user preferences must precede an ergonomic score; event-to-Card realization precedes bounded multi-bar search, whose caps and modeled costs must be disclosed.

The core exposes shape movement and recency heat in `shape_movement.rs` and `stage_scene.rs`. This establishes source seams, not completion of S3 or human acceptance.

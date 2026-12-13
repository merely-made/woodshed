# Practice comparisons and playable transitions

**Status (2026-12-13):** implementation in progress. See Progress for the
current boundary and verification. The nineteen decisions below govern the work. Extends [Stage and Set](2026-11-03_stage_set_tools_plan.md)
and [musical projections](2026-11-03_musical_projections_plan.md).
The supplied `joinery-narrow-neck.png` and `card-degrees-zoom.png` are concepts,
not screenshots of current behavior.

## Decisions

Mark, 2026-12-13: “1a, 2a, 3a, 4c with the inspection and pair rehearsal
from 4a too.” The following keys preserve the selected options. The technical
proposals below are not additional rulings.

**practice_transitions D1 (refines):** “Catalog material, with the selected Card and candidate overlaid.”
Links: area Stage · governs Practice neck · summary Browsing stays independent of Card selection

**practice_transitions D2 (new):** “Note-aligned by default, switchable to degree-aligned.”
Links: area comparison · governs degree grid · summary Compare common notes or corresponding degrees

**practice_transitions D3 (refines):** “It changes the playable realization, including what gets staged.”
Links: area position · governs choosing a position · summary A position affects playing and staging

**practice_transitions D4 (new):** “Editable transitions that can themselves carry musical instructions, such as slides, connecting phrases and approach notes” with “Full musical transition inspection and pair rehearsal.”
Links: area Set · governs transition editor and rehearsal · summary Write and practise the change between two Cards

**practice_transitions D5 (new):** “Support both: fit inside the existing span or insert measured time.”
Links: area timing · draws on practice_transitions D4 · summary Fit or insert

**practice_transitions D6 (new):** “Keep it on that exact pair, inactive until adjacent again or explicitly reassigned.”
Links: area Set · draws on practice_transitions D4 · summary Bind to ordered Card occurrences

**practice_transitions D7 (new):** “Keep named variants with one selected; let rehearsal compare them.”
Links: area Set · draws on practice_transitions D4 · summary One active version per pair

**practice_transitions D8 (new):** “Offer a reset, counted rest or explicit return passage; count each direction separately.”
Links: area rehearsal · draws on practice_transitions D4 · summary Separate a reset from a played return

**practice_transitions D9 (refines):** “Allow a tail on A and a head on B, with the downbeat fixed.”
Links: area timing · refines practice_transitions D5 · summary Fit spans both sides of the change

**practice_transitions D10 (new):** “Edit individual voices or strings, with a whole-passage replacement option.”
Links: area performance · draws on practice_transitions D4 · summary Preserve unedited parts

**practice_transitions D11 (new):** “Let each line bind to degrees, sounding pitches or physical contacts; flag impossible moves.”
Links: area performance · draws on practice_transitions D10 · summary Preserve the player's chosen invariant for each line

**practice_transitions D12 (refines, 2026-12-13):** “Next starts the tail; land one second later. Show a separate immediate skip.” The second is for a two-beat Fit tail at 120 BPM. Insert also waits for the departure cue.
Links: area timing · refines practice_transitions D9 · summary Cue a Manual exit or skip immediately

**practice_transitions D13 (refines, 2026-12-13):** “Play every selected contact in pitch order, retaining unisons on different strings.”
Links: area position · refines practice_transitions D3 · summary Run a box by contact

**practice_transitions D14 (refines, 2026-12-13):** “Give each Manual Card an adjustable practice length in beats, without editing the Set.”
Links: area rehearsal · refines practice_transitions D8 · summary Independent practice holds

**practice_transitions D15 (refines, 2026-12-13):** “Keep the music; flag the incompatible arrangement or take until explicitly realigned.”
Links: area recording · refines practice_transitions D5 · summary Preserve placements and original takes

**practice_transitions D16 (refines, 2026-12-13):** “Give the transition a full workbench with a smaller neck and a Back button.”
Links: area Stage · refines practice_transitions D4 · summary A connector opens its own working surface

**practice_transitions D17 (refines, 2026-12-13):** “1 lends itself to understandable exports to tab sites, and i like it a bunch. 1” Option 1: “Show all strings as tab with both chord shapes at the edges. Tap an empty string to write; keep extra voice lanes.” This is a reading and editing decision, not a file format.
Links: area transition editor · refines practice_transitions D10 · summary String tab with extra voice lanes

**practice_transitions D18 (refines, 2026-12-13):** “Open on Inspect with one click into Write or Practise.”
Links: area transition editor · refines practice_transitions D4 · summary One pair and three tool choices

**practice_transitions D19 (new, 2026-12-13):** “consider tabard! and general theme configurability.” “2 i guess?” Option 2: “Make a new warm Woodshed theme the default for new profiles. Preserve saved choices.” Use the shared Tabard palette and workshop, including the primary, secondary and tertiary colors, for the new surfaces.
Links: area appearance · governs Practice · summary A warm built-in through Tabard

## Workbench layout checks

On a wide Practice screen keep the catalog, position strip, playable neck,
degree comparison, Set sequence and Try Next in view. Narrow screens must
retain the same controls without squeezing columns. Inspect a connector,
check the endpoint contacts and string order, enter a line and audition it,
compare versions in Practise and go Back. Editing an empty string should
add music only when an event is entered. Ensure the grid downbeat moves
for Fit and Insert and follows the selected time window. Check a fresh
profile and explicit existing themes separately.

## What the player edits

Between two Set Cards, the connector has a name even before anything is
written: “2 Am7 to 3 Dm7, direct”. Enter or click opens the workbench on Inspect. Back returns to the unchanged catalog selection.
The two endpoint diagrams show the actual saved shapes, including open and
muted strings. Inspecting, listening and practising do not move the Set
cursor or stamp an instruction into the Set.

**Inspect** compares the outgoing and incoming notes, degrees, actual
registers, contacts, timing and articulation. “Both chords contain C”,
“both sound C4”, “both use string 2 fret 1” and “let that string ring”
are four different statements. Only the last is an instruction. Show
uncertainty when contact, voicing, line or finger identity is unknown.

**Write** opens a beat ruler with a strong mark at the change, the end of
A on the left and the start of B on the right. Show inherited notes lightly,
authored events solidly and the displaced material on demand. Pick a string
or voice, choose what should stay fixed, then enter notes on the neck, tab
or grid. Set onset and duration, join contacts, rest, tie or reattack.
An attack, a slide and a tie must be distinguishable by ear and by text.
Play the line alone, hear it in context, or compare against Direct. Save
as a named version; choosing a version for the Set is explicit.

**Practise pair** opens both Cards in the owning runner. Play the whole
pair or a chosen lead-in and landing around the change, including the whole
authored window. Choose versions to compare, tempo, repetitions and return
behavior. Show the current pass, direction and version. A temporary choice
does not overwrite the Set's selection. Direct is always available as a
comparison, even before a version exists.

### Musical check: Am7 to Dm7

Use standard guitar tuning, no capo, low to high `x02010` to `xx0211`,
one 4/4 bar each at 120 BPM. This is an acceptance case, not a tuning,
meter or string-count restriction.

| Line | Last two beats of Am7 | Dm7 downbeat | Beat 2 of Dm7 |
| --- | --- | --- | --- |
| Bass | A2 B2 C3 C♯3, four eighths | D3, open fourth string | sustain |
| Common tone | C4 on B string fret 1 | tied C4, suppress the second attack | sustain |
| Top | G4 on high E fret 3 | hold G4 over the change | resolve to F4 at fret 1 |

In the Fit editor the played strings read like this (excerpt, eighth-note
columns; `~` continues sound, `.` leaves that string outside this edit).
The heavy divider marks the original downbeat, not an extra attack.

```text
             Am7 tail      ║ Dm7 head   landing
Beat          3  &  4  &   ║  1  &       2
1  E          3  ~  ~  ~   ║  ~  ~       1
2  B          ~  ~  ~  ~   ║  ~  ~       ~
3  G          .  .  .  .   ║  .  .       .
4  D          .  .  .  .   ║  0  ~       ~
5  A          0  2  3  4   ║  .  .       .
6  E          .  .  .  .   ║  .  .       .
```

The walk uses frets 0, 2, 3, 4 on the fifth string. The C3 on that line
must not consume the C4 tie. The B string is already sounding at fret 1.
The open fourth string at the boundary is Dm7's own bass attack. The high
G replaces the original high E for the lead-in and delays Dm7's F. Hearing
the destination chord attack F under the held G would expose an incorrect
additive overlay.

With **Fit**, reserve the final two beats of A and first beat of B.
B begins at 2.0 s, F4 attacks at 2.5 s and the pair ends at 4.0 s.
With **Insert**, put just the two-beat walk between the unchanged bars:
B begins at 3.0 s and the pair ends at 5.0 s. Show these consequences
before Save. A two-beat insertion is not a whole extra 4/4 bar.

## Shared comparison and positions

Keep separate identities for the browsed subject, selected Set owner and
Card, and temporary candidate. Focus or hover temporarily replaces only
the candidate. Leaving restores a pinned comparison, not whatever happens
to occupy the same list index. The playhead is a separate observation.
Selecting a connector explicitly labels the pair being compared; it does
not change the catalog root. Show each layer by shape, label and emphasis
as well as color. If setups differ, compare sounding pitches and use
separate neck diagrams rather than pretending frets coincide.

- Carry `KeyedCatalogRef` through search, preview, clock, staging and
  dismissal for keyed results. A formula identity is still useful to the
  catalog, but cannot distinguish two roots. Keep graph assertions, computed
  reasons, personal links and practice observations separate on the same
  result. Rank after gathering applicable reasons; disclose truncation.
- Derive the grid, clock, neck and list from one comparison snapshot.
  In note alignment, use the union of pitch classes ordered from the
  reference root. In degree alignment use spelled functions, retaining
  alterations, compound intervals and multiple notes per degree. Preserve
  row spellings even when two rows share a pitch. Focus on a pitch class
  highlights all its contacts; selecting a contact or sounding event also
  identifies its register and string. A progression needs a realized key
  and chord span; a path needs its actual visits. Never invent a tonic
  for a note lacking one.
- A position is a playable selection, not the viewport. Persist the chosen
  setup, contact set, traversal where ordered, and the originating pattern
  and version. A fret window alone cannot describe a sparse box. Reuse
  exact voicing fingerprints, ordered paths and saved windows when they
  express the choice. Distinguish a position's allowed notes from a player's
  temporary solo/mute marks. A generator change cannot silently renumber a
  saved position. Preview, Run, Add, rehearsal, the Set thumbnail and reopen
  must resolve the same contacts. Browsing another box never edits a staged
  occurrence. Do not assume six strings, five boxes or increasing string pitch.

## Proposed data and ownership

The following is a schema sketch, not a second document or a frozen Rust API.

| Record | Stored fields and constraints |
| --- | --- |
| Set transition | Directed pair of assigned Card IDs scoped to this Set; named versions with stable IDs; explicit selected version or Direct. Unique pair per owner. Missing field means an ordinary Set with direct changes. |
| Version | ID, name, timing, replacement scope, ordered lines, endpoint dependencies used during authoring. Renaming does not change identity. |
| Timing | Fit with tail and head extents, or Insert with positive measured length and explicit clock basis. Keep musical fractions exact; retain absolute time for seconds. |
| Line | Stable line ID, target voice or string, binding, ordered events. Identify a voice by an explicit part and note occurrence, not by “third-lowest current pitch”. |
| Event | Local start, duration, note or rest, attack/release, optional connection to another event or endpoint note. Connections can carry tie, slide, hammer-on or pull-off; they are not inferred from neighboring frets. |
| Resolved passage | Disposable event stream, exact time map, consumed source attacks, pitches, contacts, articulation envelopes and validation diagnostics. Key by owner, ordered pair, version, endpoint revisions, settings and clock. |
| Pair run | Immutable source snapshot, ordered version choices, practice bounds, return choice and progress. Independent of the saved Set cursor, selection and loop mode. |

Inside a Set the pair key is `(from_card, to_card)`; any external
lookup adds the Set owner. An absent record means Direct, not a missing
asset. The Set stores the music once. Its sequence graph still derives `Next`
from order; never write user music into a generated edge, catalog relation,
`PracticeTransition` or Hocket media. A direct change needs no stored object.
Distinguish the selected version, the version being edited and the version
being heard. Cancel discards the draft. Commit checks both endpoints and
the version for intervening edits and updates the Set as one undoable change.

### Binding a line

| Keep fixed | Store | On change |
| --- | --- | --- |
| Degree | Named harmonic reference (A, B or explicit key), spelled degree, alteration and register | Resolve against that reference, including a borrowed or chromatic approach. A boundary alone never changes the reference. |
| Sounding pitch | Registered concert pitch and spelling | Retain the sound. Re-evaluate playable contacts under the new tuning, capo and range. |
| Physical contact | Instrument/string identity, open or nut-relative fret, ordered visits | Retain the physical instruction. Show changed pitches and flag absent strings, frets below the capo or an incompatible instrument. |

Preview the recomputed result before changing a saved realization. A scale
degree needs a defined reference, especially across a modulation. Preserve
repeated notes, rests, held voices and unisons on different strings.
A continuous fretted slide requires a viable path on one string. A tie
requires pitch continuity and a source that can still sound. A muted or
missing endpoint is not a substitute. Distinguish physical impossibility
from a difficult stretch and from a renderer that lacks the technique.
Show the offending line and offer an explicit edit; never silently turn a
slide into two picked notes.

### Edits, copying and persistence

- Resolve ordered occurrences inside their Set, never labels or array
  positions. Reordering A–B into A–X–B parks A→B. Restoring adjacency
  rechecks the saved version. Reversing order never reverses a gesture.
  Missing endpoints remain identifiable for repair; reassignment previews
  the new bindings. Distinguish inactive, unresolved and invalid records.
- Duplicating one Card must not hijack the original transition. When copying
  a Set, remap both ends using the occurrence map already used for arrangement
  alignment. Retained snapshots with the same Card IDs remain independent.
  Explicit export/import carries the music and remapped IDs, not device
  routes, live playback state, Hocket blobs or machine-local setup links.
- Validate bounds, IDs, references, durations and event ordering in the
  portable model and both music-domain admissions. A well-formed inactive
  passage must survive reopen without blocking unrelated Cards. Recheck
  endpoint-dependent constraints after edits and before playing.
  A failed save or rejected import must leave the prior Set intact.
- Use the authored portion of the [Woodshed session](2026-11-05_woodshed_mere_plan.md)
  for portable transitions. Paired-device sync carries the Card's setup
  reference and requires explicit local matching on a new machine. Keep
  overlay focus and inspection state local.
  Preserve distinct versions across copies and future concurrent editing;
  a conflict must not combine incompatible event lists by array position.

## Proposed timing and performance contract

1. Resolve the actual outgoing and incoming Card events, including their
   selected positions, markings, tuning, capo, clock and strum offsets.
   Bind a transition to the performed boundary, not the cursor. Browsing,
   seeking or skipping to a Card does not traverse a passage.
2. **Fit:** place the tail in A's final span and the head in B's initial
   span. Convert each side using its own tempo and meter. The boundary is
   fixed. **Insert:** allocate an independent interval after A and shift B
   and later events by its exact duration. Show the chosen tempo and meter
   for this interval. Never rewrite the Cards' stored holds.
3. Split at timing changes and use half-open spans. At a shared boundary,
   apply continuations and releases before new attacks. An event landing
   at the right edge belongs to the next span, exactly once. Clip or
   suppress only the displaced part of a line; retain untouched voices.
   A landing on the right edge must resolve to the destination event
   or explicitly replace it, not double it. Whole-window replacement
   explicitly replaces all voices there. Incoming ties consume matching
   attacks, including individual tones inside a strum.
4. Resolve neighboring transitions together. A→B's head and B→C's tail
   can overlap in short B. Compatible independent parts can coexist; two
   incompatible commands on one voice or string require a visible conflict,
   not last-write-wins. Show excess duration and conflicting beats. Never
   shorten a passage or move a downbeat without a player edit.
5. Preserve manual advance and repetition semantics. A tail needs a known
   departure; a manual departure needs an explicit cue or bounded practice
   interpretation. A repeated Card exits only on its final pass. Report a
   missing time basis before playback. Seconds remain absolute; changing
   tempo may make a formerly valid fit impossible. Keep Looper admission
   for Manual and Reps distinct from the more capable practice clock.
6. Lower the resolved events once for comparison audition, full rehearsal,
   pair practice, highlights and compatible Looper backing. Quantize absolute
   event boundaries to samples rather than accumulating rounded durations.
   Carry gates and pitch trajectories to the audio backend; the current
   block frequency list cannot render a continuous slide or a held string
   through a second strum. A stop or seek releases outstanding voices; pause
   and resume must neither replay an attack nor skip the landing.
7. A fixed [saved arrangement](../crates/woodshedding/src/rehearsal/arrangement.rs)
   has its own placements. Show conflicts when Insert would displace them;
   do not silently stretch a rest, rewrite a score or move a saved bar.
   Explicit conversion to notation must preserve ties, tuplets, string
   choices and durations or identify what cannot be represented. The
   MusicXML score remains independent until an explicit conversion.

## Pair rehearsal, history and recordings

For a run, resolve A→B from the exact occurrences and named version.
**Reset** jumps back without claiming B→A. **Counted rest** releases the
played parts and counts the chosen interval before restarting. **Play return**
requires an explicit B→A passage, separately validated, timed and credited.
A drill can request this return without making it a normal Set successor.
A full-Set wrap is relevant only when the runner actually wraps; repeating
one Card does not imply an inter-Card change.

Compare versions at matched practice settings. Keep separate playhead
markers for departure, destination onset and completed landing. A Fit that
continues into B is incomplete if stopped at B's downbeat. Record observed
runner traversal with owner, source and destination occurrences, direction,
version and realization at event time. Separate attempts, completed passes,
auditions, resets and authored reasons. Never infer human accuracy or even
that the player sounded a note from the fact that backing playback ran.

[Hosted Hocket](2026-12-08_hosted_hocket_plan.md) owns recorded samples.
Woodshed owns musical placement. Keep original Card take clocks and media
immutable; an inserted passage is not extra audio recorded on A. A Fit
cannot selectively mute one string in an already mixed recording. Show
separate backing and take compatibility and preserve originals if alignment
changes. A continuous pair recording needs its own placement covering the
pair, version and timing map before it can be claimed as supported. Do not
fabricate a Card ID to fit the existing `LoopSegmentId` contract.

## Source map at design review, 2026-12-13

Paths below are relative to `crates/`. The left column names existing
contracts at design review. The right column describes the implementation brief.

| Existing source | Change required |
| --- | --- |
| `woodshed-core/src/harmony.rs`, `woodshedding/src/pitch_class_set.rs` | Reuse `KeyedCatalogRef`, exact shared and differing tones and minimum equal-cardinality pitch-class motion. Add spelled roles and registered voice continuity separately. |
| `woodshed-core/src/{stage_neighbors,related_types,note_clock}.rs` | Related currently carries catalog indices and supplies the browsing root. Preserve the candidate's own root and retain formula-level evidence without conflating rooted choices. |
| `woodshed-core/src/{scale_realization,card_shapes,shape_movement,comparison_disclosure}.rs` | Share setup resolution and owner-qualified occurrence evidence. The current ascending scale traversal is not a box generator, and contact movement does not assign fingers. |
| `woodshedding/src/rehearsal.rs` and `rehearsal/sequence.rs`; `music-domain/src/lib.rs` | Add the Set-owned transition collection, identities, portable editing, remapping, admission and round trips. Preserve ordinary Sets without transitions. |
| `woodshedding/src/notation.rs` and `timing.rs` | Reuse musical time and score validation where applicable. The current score vocabulary and 960 ticks per quarter are not an arbitrary articulation or duration format. |
| `woodshed-core/src/practice_clock/program.rs` and `loop_plan.rs` | Replace independent Card-only lowering at performed boundaries with the shared passage resolver. Keep distinct transport admission. |
| `woodshed-playback`, `woodshed-audio`, `woodshed-genet` | Schedule voice continuity and expression, expose exact render support, and keep recording and custody in the desktop host. |
| `woodshed-views/src/stage`, `leaf_sync`, `woodshed-web` | One editor and comparison model for desktop and browser. Include keyboard and touch selection, focus return, named controls, responsive layout and text descriptions. The deployed browser lacks saving, MIDI and microphone input. |
| `woodshed-core/src/history.rs` | Keep existing engagement and traversal evidence. An aggregate from/to count cannot identify a particular version, reset or completed landing. |

## Done conditions by feature

- **Comparison:** while browsing A minor pentatonic, select Am7 and preview
  C major pentatonic. All five notes survive with different degrees.
  Preview and Add use C, not A. Leaving the row restores the prior focus.
  Check an altered or extended chord, non-C spellings, changed capo, a
  re-entrant tuning and an unavailable shape. Focus works without a mouse.
- **Positions:** choose two boxes of the same formula and root. The saved
  Cards, previews, marks, traversal and reopened thumbnails remain distinct
  after the catalog and viewport change. Check a non-six-string tuning.
- **Writing:** verify the two-bar case above and compare Direct, Fit and
  Insert. Change tuning and transpose independently for all three bindings.
  Invalid slides, stale endpoints, conflicting tails and heads, and a lost
  tie source must be diagnosed rather than played as a different phrase.
- **Ownership:** repeat identical chord names in the same and different
  Sets. Test reorder, deletion, undo, explicit reassignment, duplicate,
  snapshot restore, portable import and sealed reopen with independent
  versions. Reject a foreign owner and a stale draft without changing music.
- **Time and sound:** prove exact onset, release, note continuity and final
  length in rendered audio across tempo and meter changes, strums, absolute
  seconds, repeats, manual cues, loop wrap, pause and stop. Listen separately
  for a doubled attack or click on the tie and a stepped rather than sliding
  pitch. Check existing backing and recorded media after timing edits.
- **Practice:** run a pair with every return choice. Stop mid-landing,
  compare two versions and switch the inspected Set during playback. Verify
  direction-specific counts, owner isolation, untouched selected version and
  a stopped transport after reopen. Inspect native and browser frames at
  wide and narrow widths separately from audio and physical-device checks.

## Progress

- 2026-12-13: captured the eleven decisions and checked the Set, clock,
  comparison, notation, capture and history boundaries. The original design preceded the implementation below.

- 2026-12-13: D12–D15 added. `woodshedding::passage` holds named versions,
  directed occurrence pairs, grid-relative events, line bindings and ordered
  position contacts. Both music-domain admissions check the structure.
  The Stage comparison panel and connector editor live in
  `woodshed-views/src/stage/{comparison,passages}.rs`. The
  [player guide](../README.md#comparing-music-and-writing-a-change) describes
  the controls.
- `woodshed-core/src/practice_clock/resolve.rs` resolves the two clocks,
  strum offsets, line replacement and conflicts. The renderer and Looper
  backing share oscillator envelopes. The separate Manual preview and
  departure cue keep the player's wait out of the measured walk. Pair
  bounds and Manual lengths affect the temporary run. Pair observations
  preserve the direction, version, pass, tempo and contacts. The
  inspection and comparison state stays out of the authored Set.
- `Next` in a Set remains generated. A version is never attached to an
  inferred catalog edge. Saving an Insert preserves the Set, take and
  fixed alignment independently. Affected clocks and missing score space
  are diagnosed. Adjust the stored placement or take timing explicitly.
- Scope of the evidence: the scenario uses an isolated profile. When its
  identity service is unavailable the UI says **Not saving**. Capturing an
  edited Set in that state demonstrates in-window behavior only. Test
  serialization separately from a real sealed session and browser storage.
  Continuous pair recording and conversion of authored lines to MusicXML
  do not follow automatically from backing playback.
- Verification, 2026-12-13: 1,191 library tests passed across woodshedding,
  music-domain, woodshed-core, woodshed-audio, woodshed-playback and
  woodshed-views. Includes directed copy/reorder, rejected edits, tied C4
  and delayed F4, phase-continuous audio and the Manual tail cue. Native
  scenario: compared the wide and narrow layouts, opened the connector
  and used Insert and Save & use (57 frames, five captures, identity offline).
  The browser target passed a wasm32 check, not a browser interaction test.
- Workbench verification, 2026-12-13: D16–D19 implemented in the shared
  views. Practice shows playable position thumbnails, a Card sequence,
  a role-colored degree grid and a separate connector workbench. Inspect,
  Write and Practise share the neck, tab and draft. The practice and
  rehearsal board leaves now take their note and root ink from the
  [resolved palette](../docs/appearance.md). The desktop scenario selected
  a position and candidate, opened Inspect, wrote an Insert on two strings,
  chose Save & use, started and stopped pair practice, resized, auditioned
  the draft and returned to the Set. Eight captures, 125 presented frames.
  Identity was offline. Both library suites passed (372 core, 335 views),
  including legacy Slate restoration, new Walnut profiles and empty-string
  selection. The desktop build and wasm32 check passed. Browser interaction,
  sealed reopening and physical listening remain separate checks.

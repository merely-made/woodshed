# Arrangement authoring

**Status: landed, 2026-12-30.** The working Set owns the saved
progression. Its open Card alignment has a draft and its own undo history.
An editing tool proposes placements; it does not own that draft.

## Decisions

Applies `eidetic:authoring D1`, D2, D4 and D7
(`eidetic/design_docs/eidetic_docs/implementation_strategy/2026-12-29_authoring_plan.md`)
and `graphshell:common-authoring D2`, D4 and D6
(`graphshell/design_docs/graphshell_docs/implementation_strategy/2026-12-29_common_authoring_plan.md`).
These decisions govern the request, authorization, portable interval
representation and distinction between proposal, application and save.

## Phases and done-conditions

### Capture a private timing grant

From Arrangement → Open existing Card alignment, choose a placed Card
or rest. The native host lets the player pick a local arrangement tool.
The view owner records the current working Set, draft and saved base.
It binds the review to the full BLAKE3 digest of the admitted component.
The worker executes the captured bytes, never a second read by file
name. A different version cannot submit a proposal under this grant.
Picking the file authorizes one comparison. There is no installation or
persistent auto-apply setting on this surface.
Only the placement within the granted tick window goes to the component.
In a multi-occurrence grant the order of that list defines the local slots.
Neither the slot nor the coordinate origin is reusable in a second call.
User labels, file paths, Card IDs, role expectations, pitches, history,
grouping and unselected occurrences stay on the host.

Done when a real component can receive the selected timing, propose a
change and return without mutating either the draft or the saved Set.
An absent, unplaced or repeated occurrence, an empty window, a span cut
by a window boundary, and a time outside the alignment must be refused.
The native host uses the Graphshell component runtime and its pure
execution budget. A rejected or cancelled component cannot leave an
earlier review armed.

### Review against the live editor

A proposal contains only new half-open timing intervals. The owner
checks every slot and converts relative ticks back to the granted time
window using checked arithmetic. Apply the replacements together to a
candidate Set and validate that candidate through the existing saved
arrangement and scene checks. A swap concerns the resulting alignment;
tools do not add their own placement or overlap rules to the editor.
Neither undo state nor raw field strings change on refusal.

Done when a user can compare old and proposed timings, cancel the
comparison or explicitly apply it. Recheck the grant, the open Set,
the draft, the saved base, current presentation and grouping at that
moment. Reopening the same bytes is a different authority. A live
drag preview or a grouping preview is not a valid input. A tool may
not silently change role spans, metre, the authored extent or a Card
that has not been placed.

### Report an edit, not a save

The editor records the accepted replacements as a single history item.
Its own Save arrangement command still decides when to publish the
working Set. An applied receipt means the draft changed. A rejection,
stale reply, cancelled comparison or empty change must not create a
history item. A consumed or revoked grant cannot be replayed.

Done when native and owner checks cover successful application, undo,
redo, explicit save and reload alongside stale, malformed and
out-of-grant cases. Keep the web view independent of desktop dialogs
and Wasmtime. Browser compilation and host loading are qualified in
Graphshell; this plan does not change the notation or audio contracts.

### Run the native controls

Build Graphshell's `authoring-shift` tool for `wasm32-wasip2`. Set
`WOODSHED_ARRANGEMENT_GUEST` to the resulting `authoring_shift.wasm`
and run `cargo test -p woodshed-genet arrangement_tool:: -- --include-ignored`.
The component moves a placement one tick earlier. Give it just the
second bar and a placement starting at the first tick of that bar:
the tool must see the relative start as zero and offer no change.

For the desktop scenario, use `scenarios/native_arrangement_authoring.scn`
as `WOODSHED_SCENARIO` with an isolated `WOODSHED_DATA_DIR` and a fresh
`WOODSHED_CAPTURE_DIR`. This lets the same worker use the supplied file
instead of the interactive file chooser. The desktop displays the
fingerprint and timing comparison before Apply. Undo and Redo remain
available through the alignment controls.

## Findings

- 2026-12-30. `crates/woodshed-views/src/stage/music_editor/render.rs`
  selects the Card alignment editor separately from a musical score and
  audio phrases. Only the former exposes editable placements in ticks.
  `arrangement_editor.rs` stores numeric text, placement membership,
  grouping, saved base and Set identity. Its candidate check and the
  scene validator are both required before changing those fields.
- 2026-12-30. `crates/woodshed-views/src/stage/arrangement_editor/timing.rs`
  uses the editor's live observation and selection revision. It rejects
  unreviewed requests during preflight as well as submission. The host
  holds immutable component bytes; a cancelled or replaced comparison
  cannot be restored by a late worker reply.
- 2026-12-30. The desktop exercise in
  `scenarios/native_arrangement_authoring.scn` confirms the Card's
  timing before Apply, then changes it in the draft, undoes, redoes
  and saves to the working Set. The isolated session was not bound to
  a persistence identity. Save arrangement updates the Set even in that
  case; it does not claim the practice profile was written to disk.

## Progress

- 2026-12-30. Traced the active editor, existing alignment observation,
  host dispatch, portable operation and separate save boundary.
- 2026-12-30. Wired private grants, owner checks, undo, native tool calls
  and review controls into the open Card alignment.
- 2026-12-30. Checked the real timing tool against both a full window
  and selected bars. Checked refusal after replacement, cancellation,
  selection or draft change and during grouping and pointer previews.
- 2026-12-30. Exercised native review and explicit Save, reopened the
  serialized Set in a fresh editor and checked that the web app builds
  with the owner and without the native tool runtime.

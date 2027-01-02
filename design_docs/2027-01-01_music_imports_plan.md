# Copying practice and listening items between libraries

**Status: landed, 2027-01-02.** The trusted Mere window compares
two admitted libraries. Woodshed and Redshank describe and save their own
copies. This is separate from [opening a library](2027-01-01_personal_meres_plan.md).
[Hocket](../ports/hocket/design_docs/2027-01-01_project_import_plan.md)
owns independent recordings, including those made from practice.

## Decisions

Apply `graphshell/design_docs/graphshell_docs/implementation_strategy/2027-01-01_personal_meres_plan.md`
D14, D15, D18, D21, D23, D27–D29, D38–D41, D43 and D47. A combined view keeps the sources
separate. A reviewed copy keeps the source intact and starts a new
history. The trusted reviewer establishes the audience and sync effects,
requires explicit approval for any widening, and blocks an unknown
audience. Only confirmed copies get link options. A private receipt
recognizes the reviewed source version, including selected dependencies.
Offer another copy for a later version without changing earlier imports.

- **D1. Owner review (Mark, 2027-01-01).** Applies personal-meres D27.
  “Keep one import review in the trusted Mere window. Ask each installed
  owner for its copy plan and let that owner write. Show what’s unavailable.”

  Links: area Music · draws on graphshell:personal-meres D27 · plans music-imports · summary Each native product admits the copy it can sustain.

- **D2. Dependencies (Mark, 2027-01-01).** Applies personal-meres D23.
  “Show required dependencies and their audience together. Leave optional
  material out unless selected, and refuse an item the owner cannot copy
  safely.”

  Links: area Music · draws on graphshell:personal-meres D23 · plans music-imports · summary A missing required body blocks the item.

- **D3. Recording scope (Mark, 2027-01-02).** Refines D2.
  “Verify and copy only the required passage. Offer linked takes individually. Leave sibling takes and device setups behind. (Recommended)”

  Links: area Music · draws on graphshell:personal-meres D38 · plans music-imports · summary Verify and extract just the marked recording.

- **D4. Set kind (Mark, 2027-01-02).** Applies D1.
  “Keep its kind. Add a working Set as inactive and a saved Set as a new saved entry. (Recommended)”

  Links: area Music · draws on graphshell:personal-meres D39 · plans music-imports · summary A new working copy must not disturb the active Set.

- **D5. Private notes (Mark, 2027-01-02).** Refines personal-meres D15.
  “Only when explicitly selected and the destination audience is provably the same or narrower. Otherwise require changing it in Redshank first. (Recommended)”

  Links: area Music · draws on graphshell:personal-meres D40 · plans music-imports · summary A widening approval cannot carry private notes.

- **D6. Playable recordings (Mark, 2027-01-02).** Applies D2.
  “Require explicit transfer and verification of playable bytes. Copy URLs without subscribing or fetching. Offer transcripts and notes separately. (Recommended)”

  Links: area Music · draws on graphshell:personal-meres D41 · plans music-imports · summary Device paths and private host IDs do not travel.

- **D7. Local bodies (Mark, 2027-01-02).** Applies personal-meres D43.
  “Keep the files sealed locally now. On explicit sync, transfer the referenced bodies under the destination’s rules, preserving item identities. Block incomplete histories and explain why. (Recommended)”

  Links: area Music · draws on graphshell:personal-meres D43 · plans music-imports · summary Bind imported audio to the destination history.

- **D8. Recorder links (Mark, 2027-01-02).** Refines D3.
  “On the actual working Set. Copy selected takes as inactive versions linked to the copied Cards, without changing active tracks. (Recommended)”

  Links: area Music · draws on music-imports D3 · plans music-imports · summary Match both working Set and Card before offering individual takes.

- **D9. Passage details (Mark, 2027-01-02).** Applies D3.
  “Keep timing and title. Leave device paths behind and make the note and web address opt-in. (Recommended)”

  Links: area Music · draws on music-imports D3 · plans music-imports · summary Offer a note and a checked web address independently of the marked audio.

- **D10. Device recordings (Mark, 2027-01-02).** Applies personal-meres D47.
  “Keep that history local and identify the missing recordings. Offer to make reviewed portable copies of the selected passages through Woodshed, preserving the originals. (Recommended)”

  Links: area Music · draws on graphshell:personal-meres D47 · plans music-imports · summary Name missing media only inside the authorized source review.

## Phases and done-conditions

### Admit an exact pair

Serve the product's own vocabulary on a worker. Open the two reviewed
addresses without switching libraries or restoring device files. The
review compares one saved item, optional choices and the destination
version. Check the source and approval on each write, including each
attempt after a concurrent change. Require a settled destination and
confirm it again after saving. Never settle a conflict as part of an
import.

Done when refusal, withdrawal and stale source and destination tests
protect previous work. Exercise the native product paths and verify the
admitted result after reopening. Local and browser modes stay outside
the native service.

### Practice

Compare the selected working or saved Set with its Cards, transitions, saved arrangement
and notation. Confirm the references before minting identities, then
validate the remapped references inside the new practice. Preserve the
destination's active work, settings and history. Keep Ringdown's device
setup and profile where they are.

Done when a copied arrangement opens as editable practice with fresh
identities and intact timing. An orphaned alignment or transition cannot
be silently repaired by the copy. Test both a new practice library and
a library holding an existing practice. Preserve its kind, reopen only
the checked region, and keep unchosen takes and device settings at home.

In the Mere viewer, **Import copies** lists each admitted Set. Identify
the marked recording by title and times and device takes by Card. Preserve
the title and timing of a passage, offer its note and web address separately
and omit filesystem locations. A saved snapshot has no take links. Only the
working Set can bring selected takes to the fresh Cards as inactive versions.
Include those versions in Hocket export and the count for the existing
explicit **Purge unused takes** action. Check both without switching tracks.

### Listening

A listening item can point at an enclosure without requiring a feed
subscription. Preserve the reviewed episode, give it an independent
identity and show its source without fetching it. Treat additional
material as a separate choice and verify each dependency. Leave cached
paths, queue, selection and progress where they are.

Done when a copied URL can be read again with its metadata, without
subscribing, contacting the network or disturbing the listener. Refuse
mismatched targets and unreviewed extras. Refuse private notes for a
wider audience. Check local and hosted recording content before approval,
read back the new body, and test playback without the source device.

## Findings

- 2027-01-01. `music-records/src/practice.rs` and Redshank's
  `records/src/lib.rs` each group a whole library in one record set.
  Hocket addresses one session per recording. An import into practice
  or listening must preserve the existing grouped state instead of
  creating another active session.
- 2027-01-01. `woodshedding/src/rehearsal/sequence.rs` preserves
  detached arrangement references on ordinary copies. Imports need the
  stronger resolved check in `music-domain/src/arrangement.rs`.

## Progress

- 2027-01-01. Mapped group writes, authored item dependencies and the
  native registration points.
- 2027-01-01. `music-imports` now opens the reviewed addresses independently
  of each product's active workspace, binds each proposal to the
  destination records and checks for changes inside the write closure.
  Practice remaps the Card graph and its passage alternatives. Listening
  keeps feed metadata separate from subscription, queue and device state.
- 2027-01-02. The signed music authority admitted a copy from a sealed
  device recording into a fresh local Mere. Reopen found just the marked
  passage under its own digest. Long passages use a checked index and
  separate verified bodies in the normal practice format.
- 2027-01-02. Redshank checks playable content under its host limit and
  resolves a copied recording only through the chosen listening library.
  The listening authority keeps imported item and body together. Voice
  notes and transcripts require separate review. A wider destination
  cannot select a private note even with general widening approval.
- 2027-01-02. The reviewed working Set copied one of two linked takes.
  Reopen and Hocket export found that inactive version and the previous
  destination audio, and explicit purge left active tracks alone. Tests
  also rejected a missing selected take and foreign options on a saved
  Set. Woodshed's Meres panel points to the trusted review. The authorized
  catalog identifies device recordings before any choice to transfer.
- 2027-01-02. A separate device-only Mere held an older sealed loop.
  The resident-backed test identified its Card, initially proposed the
  Set alone, and copied the selected take after review. Reopen found a
  fresh inactive Set and Card with the take linked and inactive. The
  original device recording and saved Set were unchanged.
- 2027-01-02. Both release authority components built with the published
  Graphshell. The resident accepted the reviewed marked range and selected
  take from one local library without promoting its original history. The
  listening validator accepted its signed pack. Redshank's product tests
  reopened verified audio without the original file and refused corrupted
  media, repeated choices and private notes for a wider audience.

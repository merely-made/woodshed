# Opening music and listening libraries

**Status: landed, 2027-01-01.** Woodshed and Redshank put a location
choice next to the practice and listening work it affects. Their owners
keep the active editor, session and media controls. The shared graph view
starts from the admitted item and is bounded by the application grant.

## Decisions

Apply Graphshell personal-meres D1 and D2 in
[Personal Meres in applications](../../../graphshell/design_docs/graphshell_docs/implementation_strategy/2027-01-01_personal_meres_plan.md).
The durable unit here is a practice workspace or listening library. The
per-persona, per-device application default is separate from a remembered
workspace. A change to that default does not retarget an open session.

- **D1. Graph view (Mark, 2027-01-01).** Applies personal-meres D3.
  “Start at the current item and let people expand into the whole graph
  that app may read, using a shared viewer. Keep permissions and sync in
  owner controls.”

  Links: area Music · draws on graphshell:personal-meres D3 · plans personal-meres · summary A graph reference locates an item; it does not authorize another owner.

- **D2. Joint edits (Mark, 2027-01-01).** Applies common authoring.
  “Also support handoff to other running apps for joint edits, with each
  receiving owner confirming its part and reporting back.”

  Links: area Music · draws on graphshell:personal-meres D5 · plans personal-meres · summary Each owner confirms and reports its own operation.

- **D3. Bounded timing (Mark, 2027-01-01).** Refines D2. “Have the
  receiving app offer a bounded view of its current draft, confirm the
  exact proposed edits there and use normal undo. Save stays explicit.”

  Links: area Music · draws on graphshell:personal-meres D8 · plans personal-meres · summary Only Woodshed can change the offered alignment.

- **D4. Discovery (Mark, 2027-01-01).** Applies D2. “Offer explicitly
  shared live targets on this device. Use Co-op for remote material; don’t
  enumerate other devices’ unsaved drafts.”

  Links: area Music · draws on graphshell:personal-meres D13 · plans personal-meres · summary Reveal an offer, not a list of open projects.

- **D5. Local addresses (Mark, 2027-01-01).** Applies personal-meres D2
  and D11. “Offer a choice when opening or creating, remember it with
  the item or workspace, and let users set a per-app default for that
  persona and device.” “Remember its exact persona and Mere locally, and
  allow that owner’s already-authorized offline data there. Recheck before
  reconnecting or uploading; never fall back to another home.”

  Links: area Music · draws on graphshell:personal-meres D2, graphshell:personal-meres D11 · plans personal-meres · summary An address is not a grant.

## Phases and done-conditions

### Remember a workspace, not a process

The host resolves its admitted persona and location. Each app may declare
its own additional partition routes. A missing grant, validator, route or
store is a failed open and cannot result in a different library, even a
new empty one. Only a successfully admitted model can change the saved
location. Local profile overrides and explicit file workflows keep their
current scope. The browser shells do not acquire desktop authority.

Done when loading and swapping practice and listening workspaces select
their exact music or listening domain. Test an invalid choice, distinct
device state, admission failure and remembered reopening. A personal
location keeps its legacy files. Another location cannot read or write a
previous cache, upload queue, watcher, media fetch or pending save.

### Preserve the product before changing its address

The outgoing Woodshed state passes the same checks as a persona change.
Finish capture and export, preserve a hosted recording and resolve dirty
drafts before replacing it. Replacing the alignment invalidates its open
tool reviews. The mounted Hocket library inherits the host music address.
Ringdown's machine-level settings retain their ordinary ownership.
Standalone project selection is governed by
[Hocket's plan](../ports/hocket/design_docs/2027-01-01_library_location_plan.md).

Redshank must finish or refuse outstanding listening, voice, cache,
recovery and save work before committing a switch. Move the playback
session, cache paths, pending requests, local positions and voice bodies
as one installation. A refused switch leaves the source library open.
Never apply a late reply to the new library even when two records have
identical content.

Done when owner-level tests cover successful switch and rejection during
outstanding work. Check explicit local storage separately from a real
resident when qualifying an executable. Reopening a test fixture in
memory does not establish that an installed service accepted a grant.

### Browse and review through the existing controls

Mount the common chooser and viewer in the actual product surfaces.
Retain the owner's selection, scoped reference and version between
preparation and any acceptance. Route a handoff to the receiving owner,
show what it proposes, and return that owner's typed result. A stale or
declined operation cannot be retried as if it succeeded. The draft
remains distinct from Save and from durable profile storage.

Done when the shared controls are reachable, legitimate references and
missing references have separate behavior, edits require live approval,
and owner tests and builds cover both ordinary and rejected operations.

## Findings

- 2027-01-01. Woodshed's `storage.rs` already separated isolated v1
  profiles from v2 device files. A bound recorder opened music using only
  a persona. Redshank's `desktop/src/shared.rs` used a persona directory
  for device records, but supplied a single root for media.

## Progress

- 2027-01-01. Mapped admission, preservation and owner-specific media
  flows. Coordinated the shared location and graph UI with Graphshell.
- 2027-01-01. Woodshed uses the practice workspace with its existing
  preservation checks. Standalone Hocket selects a recording library;
  its mounted version shares the exact practice address. Redshank opens
  a listening library on a worker, gates replacement on local completion,
  replaces its playback and save workers, and uses the admitted library's
  device directory for voice bodies and caches. Personal data migrates by
  verified copy, retaining the originals. Local file overrides stay local.
- 2027-01-01. The native Card alignment inspector offers one selected
  occurrence as an interval within relative ticks. A local caller first
  asks to read it, then asks for approval of a specific change. Woodshed
  pins caller, tool and proposal, checks freshness and caller presence,
  changes only the draft once and returns the decision. The Save control
  remains separate. An embedded resident test used two connections for
  this exchange, then undid the edit and checked a separate Mere.
- 2027-01-01. Against Graphshell `5c2675e41`, the native test hosts
  rendered a real practice record in the viewer and opened the listening
  chooser at 420 and 1180 pixels. Tests covered the compiled timing guest,
  invalid addresses, a busy listening library and isolation of device
  media. The four existing macOS font, narrow-settings, wide-stage and
  search layout failures reproduced at `bcb300fb`. The focused checks
  exclude those failures. `woodshed-web` checked for
  `wasm32-unknown-unknown` with the shared views, without a native
  resident. These checks do not qualify a physical device or a remote
  session.

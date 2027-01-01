# Hocket library location

**Status: landed, 2027-01-01.** The project library is a view of
the recordings in one selected music Mere. Changing its address is not
permission to move the recording now open.

## Decisions

Applies Graphshell personal-meres D1 and D2 and Woodshed personal-meres
D1 and D2. A saved project belongs to its admitted location. The device
default for new work cannot retarget an existing source. Embedded Hocket
uses Woodshed's choice rather than a second, conflicting default.
[The owner plan](../../../design_docs/2027-01-01_personal_meres_plan.md)
covers the host switch and common graph and handoff rules.

- **D1. Recording source (Mark, 2027-01-01).** Applies Graphshell
  personal-meres D10. “Switch the library, keep the project bound to
  its original Mere and label where it saves. Prompt about unsaved work
  only when replacing the project.”

  Links: area Music · draws on graphshell:personal-meres D10 · plans library-location · summary The open recording and the browser can be in different libraries.

## Phases and done-conditions

### Open the project library

Keep file dialogs, storage and the resident on the host. Hocket's portable
state issues ticketed requests. A project worker opens the remembered
workspace or an explicit selection and checks that the exact music
partition admits audio as well as project records. Listing an invalid
library must fail before it becomes active or is remembered. Never redirect
a failed open to the default library or a different device.

Done when a missing grant or media capability leaves the prior project and
library unmodified, the picker can be retried and an authorized change is
remembered. Confirm that project enumeration and audio fetch, save and
removal all use the admitted address. A file copy remains an explicit
option independent of library availability.

### Keep project authority

The project worker holds the current and staged project connections and
their bases separately. A selected session identifier is not sufficient
proof of its source. Keep the ticket and source relationship through
requests and replies, including a changed library, a failed operation and
a cancelled load. Do not let a late audio fetch end up in a different
recording. The current recording continues to be owned by Hocket's history
and playback state. Embedded operation must not open a second resident or
run a second device stream.

Done when source and address checks refuse stale replies, the existing
preservation gate still applies to replacement, and the mounted recorder
uses the host's admitted location. Verify that another library cannot
erase, replace or rename the current source merely by returning a project
with the same identifier. Test both standalone and embedded paths.

### View and review

The host supplies the shared viewer's exact reference to the current
recording where one exists. The view is bounded by the current app and
persona. Additional authority and synchronization remain explicit owner
options. Use the existing command and ticket flow for owner confirmation;
pending work is not a completed write. Do not infer permission to reveal
media from a graph reference.

Done when the common controls are reachable in the running app and owner
checks exercise cancellation and mismatched sources alongside acceptance.
Keep the native dependency out of the portable recorder and model. Verify
the nested workspace as well as the root workspace; neither result stands
in for live audio-device or multi-device qualification.

## Findings

- 2027-01-01. The existing worker in `crates/hocket-host/src/shared`
  cached one library. The old media check used an unqualified route even
  though the receiving domain has address-specific sessions.

## Progress

- 2027-01-01. Located the shared project worker, portable project controls
  and both host entry points.
- 2027-01-01. Standalone Hocket opens a chosen or remembered location
  through the project worker. The same address must offer media, accept
  project listing and allow the choice to be remembered before replacement.
  The current project retains its own connection, audio watcher and merge
  base. A second library may contain the same session ID without adopting
  the original or removing it. An automated test saved a second layer to
  the original while browsing the other library and reopened both versions.
- 2027-01-01. The recorder host, portable controls and standalone desktop
  tests passed against Graphshell `5c2675e41`. In a mounted capture the
  recorder showed “Saves in Practice · Library: Rehearsal” beside the
  Meres control. This checks the label and library action without opening
  an audio device.

# Importing a saved project

**Status: landed, 2027-01-02.** The trusted Mere window presents the
comparison. Standalone Hocket offers the saved projects it can read, checks
the selected version and writes a new project into the approved library.
[Library location](2027-01-01_library_location_plan.md) still determines
where the recorder itself saves. A copy never changes that binding.

## Decisions

Apply `graphshell/design_docs/graphshell_docs/implementation_strategy/2027-01-01_personal_meres_plan.md`
D10, D14, D15, D18, D21, D23 and D27–D29. A receipt belongs to the trusted review,
not to the copied recording. The trusted owner proves the audience and
sync effects of the library and audio destination, requires separate
approval to widen access and blocks an unknown audience. Reuse evidence
for a confirmed source version. A later version needs an explicit new
copy. Link decisions use only confirmed endpoints.

- **D1. Review (Mark, 2027-01-01).** Applies personal-meres D27.
  “Keep one import review in the trusted Mere window. Ask each installed
  owner for its copy plan and let that owner write. Show what’s unavailable.”

  Links: area Music · draws on graphshell:personal-meres D27 · plans project-import · summary The Hocket owner supplies the comparison and the write.

- **D2. Current recording (Mark, 2027-01-01).** Applies personal-meres D29. “Start a new
  history at the reviewed version. Preserve the content and required
  dependencies, with a private source-version receipt.”

  Links: area Music · draws on project-import D1, graphshell:personal-meres D29 · plans project-import · summary The new project has an independent undo root.

- **D3. Device media (Mark, 2027-01-02).** Applies personal-meres D43.
  “Keep the files sealed locally now. On explicit sync, transfer the referenced bodies under the destination’s rules, preserving item identities. Block incomplete histories and explain why. (Recommended)”

  Links: area Music · draws on graphshell:personal-meres D43 · plans project-import · summary Hocket can import a recording without enabling replication.

## Phases and done-conditions

### Compare a project

Read the addressed Hocket project, not the open draft or the practice
vocabulary in the same music domain. Enumerate current layers, including
muted and inactive layers, and verify every required audio body against
its media identity. An editable drum kit with its samples and inactive
patterns is an optional group. Omit history-only audio.

Done when the comparison is repeatable, distinguishes changed content or
options, and rejects missing, ambiguous or unreadable material. File-only
and device-free modes do not offer a resident import service.

### Keep the independent recording

Mint new project, track, phrase and undo identities. Preserve repeated
uses of a phrase. Check source freshness and approval before storing each
required body and inside every write attempt. Use Hocket's own music
vocabulary, require a vacant target, and verify the project and media
again at the destination. Report uncertain completion rather than retrying.

Done when reopening finds one new editable project with its own history,
previous projects and the source remain intact, stale or refused reviews
cannot publish it, and approval and admission checks cover the same bytes.

## Findings

- 2027-01-01. Undo removes a layer but retains its phrase in
  `crates/hocket-model/src/history/edit.rs`. Traversing the full lookup
  would expose discarded takes. `crates/hocket-host/src/shared.rs` also
  permits a normal open with audio still arriving. An import must verify
  the complete reviewed recording before offering success.

## Progress

- 2027-01-01. Traced the separate Hocket vocabulary, owner-side media
  checks, library selection and standalone startup path.
- 2027-01-01. Standalone Hocket registers a library service at startup.
  Its owner checks a single settled project, decodes the required bodies,
  rechecks permission at each write and publishes only at a vacant
  recording address. Tests reopened the independent copy through the
  project library using synthetic stores. These checks do not establish
  that a second device has the recording.
- 2027-01-02. The admitted recorder owner copied one saved project
  between a personal history and a local Mere through a live resident.
  Reopening that library found the fresh session, the one new undo root
  and all layer media. The practice in the same library remained separate.
- 2027-01-02. The standalone tests and the resident-backed copy passed
  with the published media support. Choosing a kit, missing samples and
  withdrawn consent are checked independently. A mixed music library keeps
  the copied project separate from the inactive takes attached to Woodshed
  Cards.

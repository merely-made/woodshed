# Card setup links leave the Card

**Date:** 2026-12-12
**Status (2026-12-13):** implementation and setup-link qualification complete. An unrelated Windows desktop font assertion remains failing.
**Parent:** [Ringdown GUI plan](../ports/ringdown/design_docs/2026-12-08_gui_plan.md), R7 "Setup links", and the second review's item 13 (`/mnt/project-files/reviews/2026-12-09_ringdown_gui_review.md`).
**Baseline:** woodshed `4dd51c7`.
**Repo rules:** commit to `main`, no PRs, no AI attribution in commit messages. Source files stay under the 600-line ceiling.

## Goal

`woodshedding::Card` is a publishable theory crate type. R7 put a Ringdown field on it (`guitar_setup: Option<String>`, `crates/woodshedding/src/rehearsal.rs`). Move the link into Woodshed's own session, the way Card-to-take links already live there (`recorder_links`), and leave `Card` with no host data.

## Decisions

**card_setup_link D1:** A Woodshed-owned table beside `recorder_links` in the authored session, not a generic links slot on `Card`. After inspecting the shared Card IDs in working and retained Sets, Mark ruled: “Key links by Set owner and Card ID. Keep existing IDs and independent snapshot setups.”
Links: area persistence · governs `crates/woodshed-core/src/guitar_links.rs` · summary Owner-qualified Card setup links

**card_setup_link D2:** “Keep working Sets and retained snapshots distinct, including when synced.” See [Woodshed's practice data in a Woodshed mere](2026-11-05_woodshed_mere_plan.md#set-ownership-across-sync).
Links: area persistence · draws on card_setup_link D1 · plans Woodshed mere · summary Working Sets and retained snapshots own separate records

For paired devices, [Woodshed mere D2](2026-11-05_woodshed_mere_plan.md#decisions)
governs explicit matching on a new machine. Local setup-link qualification
does not qualify cross-device matching.

Made here, cheap to reverse:

- Setups are per machine, so a link does not travel in Set exports or shared Set files. A Set opened elsewhere simply has no links.
- Duplicating a Card or a working Set copies the links onto the new Card ids, because a setup is part of how the Card is played, like its Timing.
- Removing a Card does not drop its entry in memory, so restoring the same occurrence brings the link back. Saving writes only entries whose `CardId` is in a loaded Set bank (`set`, `working_sets`, `retained_sets`).
- Stored Cards that carry `guitar_setup` keep their link through a one-time import on open. Links are user data (DOC_POLICY 3 allows the import; no shim stays in `woodshedding`).

## What the code says today

1. `crates/woodshedding/src/rehearsal.rs`: `Card.guitar_setup`, `#[serde(default, skip_serializing_if = "Option::is_none")]`. `Card` has no `deny_unknown_fields`, so after the field goes, old JSON with `guitar_setup` decodes and the value is silently dropped. The import below must read it first.
2. About 30 constructors write `guitar_setup: None` (woodshed-core modules, tests and examples, `woodshedding/src/notation/draft.rs`, `rehearsal/tests.rs`). `rg 'guitar_setup' crates ports` lists them.
3. Readers and writers: `crates/woodshed-views/src/stage/guitar.rs` (`card_setup` and its tests), `crates/woodshed-genet/src/guitar_tests.rs:67`, test `a_guitar_setup_link_round_trips_and_older_cards_load_without_one` in `woodshedding/src/rehearsal/tests.rs`.
4. `recorder_links` is the model: field on `PersistedSession` (`woodshed-core/src/storage/session.rs`), in the authored partition (`storage/partition.rs`), mirrored on `UiState` (`woodshed-views/src/stage.rs`, copied in and out where `recorder_links` is).
5. Copies with fresh ids: `Set::duplicate` (`woodshedding/src/rehearsal/sequence.rs`) and `WorkingSets::duplicate` (`woodshed-core`), called from woodshed-views (`stage/instances.rs` `duplicate_working_set`, and the Card duplicate action).

## Steps

### 1. The table: `woodshed-core/src/guitar_links.rs`

`GuitarLinks` maps `(SessionSet, CardId)` to setup ID text without depending on Ringdown. It gets, sets or removes a link; copies links to new destinations; and filters the save snapshot by owner and Card.

Owner keys use the existing `SessionSet` variants `Working(WorkingSetId)` and `Retained(SavedSetId)`. The map orders `(SessionSet, CardId)` keys; its wire is an array of key/value pairs so numeric legacy IDs and UUIDs retain their distinct JSON encodings.

### 2. Persistence

- Add `guitar_links: GuitarLinks` to `PersistedSession` and the authored partition, `#[serde(default, skip_serializing_if = "GuitarLinks::is_empty")]`, beside `recorder_links`.
- On save, write `guitar_links.retained(...)` against every loaded Set bank.
- One-time import in `storage/legacy_card_links.rs`, before typed decoding in both the flat session and the sealed checkpoint's authored object. Walk Cards in `set`, `working_sets` and `retained_sets`; import a string `guitar_setup` under its owner and Card ID unless the table already has that key. Remove all old inline fields. Cards without an assigned ID are skipped.

### 3. Remove the field

- Delete `Card.guitar_setup` and every `guitar_setup: None`.
- Replace the woodshedding round-trip test with one in woodshed-core: old session JSON with `guitar_setup` on a Card in each of the three Set banks imports into `guitar_links`, the decoded Cards carry no such field, and a re-save does not write it back.

### 4. Views and host

- `UiState.guitar_links`, copied in and out of the session exactly where `recorder_links` is.
- `stage/guitar.rs` `card_setup`: read and write `ui.guitar_links` by working Set ID and `card.id` instead of the Card field. Behavior and markup unchanged (`card-guitar-load`, `card-guitar-link`, `card-guitar-unlink`, missing text).
- Card duplicate, working Set duplicate, retaining a Set, and opening a retained Set copy links from the source owner and Card to the destination owner and Card. Pair Set entries by position. Retaining a Set preserves ID values and freezes its links independently.
- Link edits stay outside undo. There is no Set Card-removal undo in the current UI. Remove leaves the entry in memory, and a same-ID restore retrieves it. Saving a snapshot filters missing owner/Card pairs without touching the live table.
- `woodshed-genet/src/guitar_tests.rs`: set the link through `ui.guitar_links`.

### 5. Docs

- Ringdown GUI plan, R7 Implementation notes: one line that the link moved to `GuitarLinks` per this plan.
- `design_docs/DOC_README.md`: add this plan under Active Plans.
- Root `CLAUDE.md` needs no change.

## Tests

- `GuitarLinks`: set, remove, copy, `retained` filter, serde round trip, empty skipped on the wire.
- Import: three banks share a Card ID with different setups; flat and sealed loads keep all three. An owner/Card key already in the new table wins; non-string and unassigned old values are ignored and removed.
- Views: the existing `a_linked_card_loads_its_setup_and_a_dangling_link_shows_as_missing` passes after reading from the table; duplicate Cards and Sets keep per-occurrence links; removing then restoring the same Card ID keeps the link; retained snapshots keep their links independent.
- Save: a link whose Card is in no Set bank is not written.
- woodshed-genet: the Card setup-link load test passes unchanged in intent.

## Done when

- `rg 'guitar_setup' crates ports` finds only the import module, its test fixture and this plan's references.
- `cargo test` passes for `woodshedding`, `woodshed-core`, `woodshed-views`, `woodshed-genet`; `cargo check -p woodshed-web`.
- `scripts/check-instrument-boundary.py --suite` still passes.
- `woodshedding` has no field, doc comment or dependency that names Ringdown or setups.

## Not here

Any change to setups themselves, Ringdown settings, or the app. Putting links in Set exports.

## Findings

- 2026-12-12: `RetainedSets::save_snapshot` clones instruction Cards without
  renumbering them; `restore_into` mints new working occurrences. Owner-qualified
  links preserve snapshot isolation and the existing card/arrangement references.
  This follows the [independent working instances](archive_docs/2026-11-03/2026-07-11_stage_set_tools_plan.md#independent-working-instances)
  and [portable arrangement](archive_docs/2026-11-03/2026-07-11_stage_set_tools_plan.md#saved-progression-arrangements-and-portable-export-2026-10-16)
  decisions: switching keeps IDs and copying remaps musical references as before.
- 2026-12-12: [Hosted Hocket](2026-12-08_hosted_hocket_plan.md#the-split) keeps
  take ownership and its existing links. Setup links are separate authored
  metadata; they are not take pointers or part of the arrangement export.
- 2026-12-12: `SessionStore` can unfold a sealed checkpoint before handing it to
  `decode_session`; that sealed path imports within `partition::local_session`.

## Progress

- 2026-12-12: owner-qualified table, flat/sealed migration, save filtering,
  and setup controls landed in the implementation; link edits stay outside history.
- 2026-12-13: the link-specific desktop test, theory, core, views, web check,
  and instrument dependency boundary passed. The desktop suite's fixed-size
  graph-label font assertion also fails in a build that predates the setup-link
  work; the font test and implementation were not changed here.

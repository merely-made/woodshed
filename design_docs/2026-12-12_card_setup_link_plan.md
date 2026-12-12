# Card setup links leave the Card

**Date:** 2026-12-12
**Status:** ready for implementation pending one confirmation (where the link lives, below). No other open decisions.
**Parent:** [Ringdown GUI plan](../ports/ringdown/design_docs/2026-12-08_gui_plan.md), R7 "Setup links", and the second review's item 13 (`/mnt/project-files/reviews/2026-12-09_ringdown_gui_review.md`).
**Implementer:** Codex. Claude reviews the result against this plan.
**Baseline:** woodshed `4dd51c7`.
**Repo rules:** commit to `main`, no PRs, no AI attribution in commit messages. Source files stay under the 600-line ceiling.

## Goal

`woodshedding::Card` is a publishable theory crate type. R7 put a Ringdown field on it (`guitar_setup: Option<String>`, `crates/woodshedding/src/rehearsal.rs`). Move the link into Woodshed's own session, the way Card-to-take links already live there (`recorder_links`), and leave `Card` with no host data.

## Decision

- **Where the link lives:** a Woodshed-owned table from `CardId` to setup id, saved in the authored session beside `recorder_links`. (Recommended on the decision card of 2026-12-12; if markik picks the generic slot on Card instead, this plan is rewritten before Codex starts.)

Made here, cheap to reverse:

- Setups are per machine, so a link does not travel in Set exports or shared Set files. A Set opened elsewhere simply has no links.
- Duplicating a Card or a working Set copies the links onto the new Card ids, because a setup is part of how the Card is played, like its Timing.
- Removing a Card does not drop its entry in memory, so undo brings the link back. Saving writes only entries whose `CardId` is in a loaded Set bank (`set`, `working_sets`, `retained_sets`).
- Stored Cards that carry `guitar_setup` keep their link through a one-time import on open. Links are user data (DOC_POLICY 3 allows the import; no shim stays in `woodshedding`).

## What the code says today

1. `crates/woodshedding/src/rehearsal.rs`: `Card.guitar_setup`, `#[serde(default, skip_serializing_if = "Option::is_none")]`. `Card` has no `deny_unknown_fields`, so after the field goes, old JSON with `guitar_setup` decodes and the value is silently dropped. The import below must read it first.
2. About 30 constructors write `guitar_setup: None` (woodshed-core modules, tests and examples, `woodshedding/src/notation/draft.rs`, `rehearsal/tests.rs`). `rg 'guitar_setup' crates ports` lists them.
3. Readers and writers: `crates/woodshed-views/src/stage/guitar.rs` (`card_setup` and its tests), `crates/woodshed-genet/src/guitar_tests.rs:67`, test `a_guitar_setup_link_round_trips_and_older_cards_load_without_one` in `woodshedding/src/rehearsal/tests.rs`.
4. `recorder_links` is the model: field on `PersistedSession` (`woodshed-core/src/storage/session.rs`), in the authored partition (`storage/partition.rs`), mirrored on `UiState` (`woodshed-views/src/stage.rs`, copied in and out where `recorder_links` is).
5. Copies with fresh ids: `Set::duplicate` (`woodshedding/src/rehearsal/sequence.rs`) and `WorkingSets::duplicate` (`woodshed-core`), called from woodshed-views (`stage/instances.rs` `duplicate_working_set`, and the Card duplicate action).

## Steps

### 1. The table: `woodshed-core/src/guitar_links.rs`

```rust
/// Card -> Ringdown setup id (`ringdown_model::SetupId` wire form, kept as
/// text so woodshed-core names no Ringdown type). Per persona, authored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GuitarLinks(BTreeMap<CardId, String>);

impl GuitarLinks {
    pub fn get(&self, card: CardId) -> Option<&str>;
    pub fn set(&mut self, card: CardId, setup: Option<String>); // None removes
    pub fn copy(&mut self, from: CardId, to: CardId);
    /// Entries whose card is in `live`; used only when saving.
    pub fn retained(&self, live: impl Fn(CardId) -> bool) -> GuitarLinks;
    pub fn is_empty(&self) -> bool;
}
```

`CardId` must serialize as a map key. If it does not today, use `Vec<(CardId, String)>` on the wire with the same API.

### 2. Persistence

- Add `guitar_links: GuitarLinks` to `PersistedSession` and the authored partition, `#[serde(default, skip_serializing_if = "GuitarLinks::is_empty")]`, beside `recorder_links`.
- On save, write `guitar_links.retained(...)` against every loaded Set bank.
- One-time import in `decode_session` (`storage/session.rs`): before typed decoding, walk the raw JSON for Cards in `set`, `working_sets` and `retained_sets`; for each Card object with a string `guitar_setup`, add `(id, value)` to `guitar_links` unless the table already has that id, and remove the key from the object. Then decode as usual. Cards with `CardId::UNASSIGNED` are skipped. Keep the walker in its own module (`storage/legacy_card_links.rs`) with a short note naming this plan, so it can be retired later.

### 3. Remove the field

- Delete `Card.guitar_setup` and every `guitar_setup: None`.
- Replace the woodshedding round-trip test with one in woodshed-core: old session JSON with `guitar_setup` on a Card in each of the three Set banks imports into `guitar_links`, the decoded Cards carry no such field, and a re-save does not write it back.

### 4. Views and host

- `UiState.guitar_links`, copied in and out of the session exactly where `recorder_links` is.
- `stage/guitar.rs` `card_setup`: read and write `ui.guitar_links` by `card.id` instead of the Card field. Behavior and markup unchanged (`card-guitar-load`, `card-guitar-link`, `card-guitar-unlink`, missing text).
- Card duplicate and `duplicate_working_set`: after the copy, `guitar_links.copy(old, new)` for each new Card. For the working Set copy, pair old and new ids by position.
- Card edits that go through Set undo still work: the link edit itself is not part of Set history today (it was a Card field edit through `ui.set`); keep it outside history and say so in the commit message. If Set history snapshots whole Cards, check that undoing a Card removal now restores the link through the retained in-memory entry.
- `woodshed-genet/src/guitar_tests.rs`: set the link through `ui.guitar_links`.

### 5. Docs

- Ringdown GUI plan, R7 Implementation notes: one line that the link moved to `GuitarLinks` per this plan.
- `design_docs/DOC_README.md`: add this plan under Active Plans.
- Root `CLAUDE.md` needs no change.

## Tests

- `GuitarLinks`: set, remove, copy, `retained` filter, serde round trip, empty skipped on the wire.
- Import: the three-bank fixture above; a Card id already in `guitar_links` keeps the table's value; a non-string `guitar_setup` is ignored and removed.
- Views: the existing `a_linked_card_loads_its_setup_and_a_dangling_link_shows_as_missing` passes after reading from the table; new test that duplicating a linked Card gives the copy the same link and that removing then undoing a linked Card keeps the link.
- Save: a link whose Card is in no Set bank is not written.
- woodshed-genet: the Card setup-link load test passes unchanged in intent.

## Done when

- `rg 'guitar_setup' crates ports` finds only the import module, its test fixture and this plan's references.
- `cargo test` passes for `woodshedding`, `woodshed-core`, `woodshed-views`, `woodshed-genet`; `cargo check -p woodshed-web`.
- `scripts/check-instrument-boundary.py --suite` still passes.
- `woodshedding` has no field, doc comment or dependency that names Ringdown or setups.

## Not here

Any change to setups themselves, Ringdown settings, or the app. Putting links in Set exports.

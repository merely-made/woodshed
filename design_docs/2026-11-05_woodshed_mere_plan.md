# Woodshed's practice data in a Woodshed mere

**Status (2026-12-30):** W1–W5 are implemented. The desktop opens the
persona's `music` mere, attached to the resident or embedding it, and starts
empty. W6 is implemented and tested against synthetic devices; its check on two
real paired devices is open. Native restart with an isolated local profile
and resident-backed storage restart were verified separately. A packaged
desktop with an approved release validator remains to be checked.

**For:** Mark's re-ruling of ruling 6 in the
[survey brief](2026-10-14_dsp_graphshell_hocket_survey_brief.md#rulings-mark-2026-10-14):
Woodshed's whole domain moves into a Woodshed mere in the reservoir and
follows every device of the persona by default. Mark: "I would, by default,
like for even my working state to be replicated to my phone ... the chords and
whatnot that I'm working with, the progression I'm working with."

**Not here:** Hocket's and Redshank's own moves (their rows are in Mere's
adoption plan; [the last section](#hocket-and-redshank-2026-12-23) says what
landed here); Ringdown's per-machine settings; the mobile shell, which follows the web host.

## Local profiles and device state

An isolated desktop profile keeps two sealed muniment slots under
`<root>/personas/v1/<owner>/` (`crates/woodshed-genet/src/storage.rs`):
`session` and `settings` each hold a local checkpoint with distinct authored and device records.
[Hosted Hocket](2026-12-08_hosted_hocket_plan.md) stores takes under
`hocket/<session>/` as a manifest and content-addressed WavPack media.
Woodshed holds placement, timing and active selections in `TakeLinks`.
Older PCM companions are migration inputs. The budget is 16,777,216
unique frames across the hosted media, not per recording. The key comes from custody. Export is explicit; this isolated store does not replicate.
Window geometry (`desktop.json`) and authored themes (`themes.json`) are
outside the persona store.

## Authored and device state

| Moves into the mere | Stays on the device |
|---|---|
| Working Set and working Sets, retained Sets, catalog explorations, musical context | Window geometry |
| Song and looper configuration | Audio and MIDI device choices |
| Practice history | Workspace layout, scope navigation, Overview presentation |
| Personal relations | Catalog cursor indices (`root_idx`, `scale_idx` and the rest) |
| Loop takes, as blobs fetched on demand | Cached take bodies past the device budget |
| Theme choice, accessibility, tuning and the meaning of Host actions | Physical pedal bindings, device ports and Ringdown setup definitions |
| Owner-qualified Card setup references | Explicit matches to this machine's setups |

## Decisions

**woodshed_mere D1 (2026-12-13, refines):** “Keep physical bindings per machine; sync Woodshed’s action meanings.” This refines the earlier pedal-binding reading of Mere adoption D7. The local input-to-action profile belongs to Ringdown. The Host action-to-Looper command table belongs to the person's Woodshed settings.
Links: area persistence · draws on Ringdown GUI G5 · governs Woodshed W6 · summary Sync action meanings separately from physical controls

**woodshed_mere D2 (2026-12-13, new):** “Carry the reference, require explicit local matching on a new machine.” A Card carries a reference, not a setup definition. A matching text ID alone is insufficient. This applies to paired-device sync; ordinary Set exports still omit the link.
Links: area persistence · draws on card_setup_link D1 and D2 · governs Woodshed W6 · summary Match synced setup references explicitly on each new machine

## Findings and progress

### 2026-12-13

`woodshed-core/src/storage/partition.rs` keeps `guitar_links` and
`recorder_links` in authored session state. `ringdown-session/src/file.rs`
owns the machine settings. The current local table maps Set owner and
Card ID to an ID string. It does not implement remote matching.

### 2026-12-30. Arrangement persistence

- In the [native scenario](../scenarios/native_arrangement_authoring.scn),
  Save kept the entire Set after the timing edit, undo and redo. A fresh
  desktop process and a restarted Djinn both reopened the saved arrangement.
  A second persona saw an empty Set. An isolated application root exercises
  sealed files, as [storage selection](../crates/woodshed-genet/src/storage.rs)
  only attaches the standard root to the music store.
- Separately, an isolated client using that module's `try_open_store`
  with a resident and an approved [music validator](../authority-guest/src/lib.rs)
  recovered the full Set and working Set UUID after restarting both processes
  and again with an empty device directory. A separate persona remained
  empty. This tests the stored arrangement, not two-device reconciliation.
- [Fixture numbering](../crates/woodshed-genet/src/scenario.rs) assigns
  working Set 1. That legacy number survives local storage but
  [ranked records](../crates/music-records/src/practice.rs) require a string
  ID. The resident check used a normal new working Set from
  [WorkingSets::default](../crates/music-domain/src/working_sets.rs)
  with the saved Cards and alignment intact. This is not a legacy import.

## Phases

### W0. Domain id: `music` (ruled 2026-11-05)

Mark: "music, i guess". Woodshed and Hocket share one `music` domain, since
both record phrases through `hocket-model` (Mere adoption plan D5). A music
library, if one is ever built (Mark floated Redshank), joins it. The validator
therefore covers Hocket's records too: W1's crate composes with
`hocket-model`'s `ProjectBundle::validate`.
- Done: ruled.

### W1. A pure domain crate

`woodshedding` is already pure (serde and roxmltree). The record types and
checks the validator needs are spread through `woodshed-core`, which depends
on muniment, personae and chartulary: Set and Card ownership,
`saved_arrangements::validate_alignment`, loop-capture header and bound
checks, and `admit_card_ids`. Move them into a pure crate and write one
complete-candidate validator. Mere's resident will depend on it the way it
depends on `cleromancy-core`.
- Done when: the validator accepts every current fixture and refuses each
  known invalid case, with no I/O dependency.

### W2. Ids and revisions that survive two devices

- `CardId`, `SavedSetId` and `WorkingSetId` are per-device counters. Two
  devices minting at once collide. Move to globally unique ids. Nothing is
  imported (W5), so the old values need no mapping.
- Song bars are positional (`RecorderTarget::SavedBar(usize)`), and so are the
  catalog cursors. Bars need stable ids. The cursors stay local.
- The Overview stamps `Revision(0)` and positional `InstanceId`s
  (`crates/woodshed-core/src/session_overview/scene.rs`). It needs real
  revisions.
- Practice history serializes `HashSet` and `HashMap` fields in varying order
  (`fold_receipt.rs`). Make it canonical so two devices produce the same bytes.
- Done when: the same edits on two simulated devices produce merge-ready
  records with no id collision and byte-identical history.

### W3. Split the session

Separate `PersistedSession` and `AppSettings` into the authored part, which
becomes mere records, and the device part, which stays in a device-local
store. Follow the table above.
- Done when: the authored part round-trips through the validator, and the
  device part never enters a mere.

### Local implementation

- `crates/music-domain` owns candidate validation over Woodshed and Hocket
  records. Its capture and arrangement checks can run without a store or audio device.
- New Card, working Set, saved Set and saved song bar identities are generated
  independently. A retained Overview projection assigns scene slots for an
  epoch and advances its revision on change. Practice history orders membership
  and owner bindings before serialization.
- `woodshed_core::storage::partition` splits live session and settings models.
  The sealed local checkpoint holds both halves together for atomic saves.
  The authored value can be handled separately from device presentation.
  The desktop continues to read existing standalone checkpoints.

### W4. Register, attach and embed

Register the domain through Mere's registry (M1), with the validator required
(M2). Woodshed attaches to the resident when one runs and embeds it otherwise,
as Cleromancy does. Declare the `mere/<domain>` route in
`crates/woodshed-genet/src/storage/declaration.rs`; its tests now assert that
no mere route is declared, so they change with it.
- Done when: the reservoir's V5 checks hold for Woodshed: it opens its mere
  with Djinn absent, attaches as a client when Djinn runs, and fails clearly
  if both try to own it.
- Needs: Mere M1, M2 and M3 (sealing, so nothing is downgraded).

Built 2026-12-22:

- `crates/music-records` is the record form. Each working Set, saved Set,
  history event, passage and suggestion is one record at
  `mere://music/woodshed/<key>`, and so is each remaining session or settings
  field. It reads, writes and validates them without I/O, and merges three ways.
- `crates/woodshed-genet/src/storage/attached.rs` attaches to a running
  resident and otherwise embeds one, on the same endpoint. Custody connects
  the same way in both cases.
- `crates/woodshed-genet/src/storage/practice.rs` writes the authored half to
  the mere and the device half to a sealed local store. A save merges with
  what another window wrote. Two edits to the same record are refused and
  reported.
- `authority-guest/` is the validator, a signed component the resident runs
  once the owner approves it. A fresh Djinn reserves `music`: without a
  registration, opening it returns `domain-not-registered` rather than
  generic access. See `graphshell/host/ports/mere-resident/src/domain_registry.rs`
  (`mere_defaults`) and `resident_mere.rs` (`serve`).
- Only the standard application directory uses the mere. `WOODSHED_DATA_DIR`
  and explicit roots keep the sealed local store, so scenarios and tests
  never reach a person's mere.
- Recorded takes stayed on the device until W6.
- A reservoir belongs to one persona, so Woodshed can open only the persona
  the running resident keeps. Another is refused with that reason.

### W5. Migration: a fresh start (ruled 2026-11-05)

Mark chose a fresh start over a one-time import. The mere begins empty. The
sealed `session` and `settings` slots and the loop-take blobs stay on disk
untouched; Woodshed stops opening them once W4 lands, and nothing carries
them over. Retiring them from disk is Mark's call, later.
- Done when: a persona with an existing store opens an empty mere, and the
  old slots are byte-identical before and after.
- The device half and takes use `<root>/personas/v2/<owner>/`. The `v1`
  directory is neither opened nor changed.

### W6. On a second device

- Done when: a Set and a progression edited on one paired device appear on a
  second; concurrent edits merge or surface as a branch; a take recorded on
  one opens on the other after a fetch.
- Carry the Host action meanings without changing either device's physical
  bindings. Check with two different controllers mapped to the same action.
- For each incoming setup reference, keep the original owner and Card
  identity. Show the unmatched state and prevent loading until the player
  explicitly associates a local setup. Test two different setups with the
  same ID, independent retained snapshots, restart after matching and
  deletion of the local target. A missing target must not silently rebind.
- Needs: Mere M4 and M5; device pairing.

Implemented 2026-12-23:

- **Combining.** Woodshed keeps the practice it last saw and merges what other
  devices wrote against it, record by record. A Set, a progression and settings
  changed on different devices are all kept. When both changed the same thing,
  the player chooses which device's version to keep.
- **Arrivals.** The window looks every few seconds. It takes a change while
  nobody is playing or typing, and otherwise waits. The page, scroll and window
  stay where they were.
- **Takes.** A take's record and its audio go to the mere. Another device
  fetches the audio in the background and keeps a local copy.
- **Setup references.** An incoming reference keeps its original owner and Card
  id. It shows as unmatched, and does not load, until the player picks a local
  setup. Deleting that setup leaves the reference unmatched.
- **Actions.** Host action meanings travel; controller bindings stay on each
  device. A test maps two controllers to one action.

The shared code is `domain-store` in Graphshell and `mere-records` in Mere.
Graphshell's paired-device test covers two devices over live sync, with a test
domain in place of `music`. Nothing here has run on two real machines.

**Sync needs an approved validator.** `authority-guest` builds the validator for
`music`, and for Redshank's `listening` with `--features listening`. Both claim
causal history, which is what lets Djinn sync a domain. Until personal sync is
set up, Djinn keeps the domain on this device. When sync becomes available it
copies what is there into the synced store and leaves the first store on disk.
Woodshed's test saves a practice before sync is on and opens the same practice
after. No signed validator ships yet: the author signs one with Graphshell's
`sign_domain_pack` example, and `djinn --approve-domain` installs it.

## Set ownership across sync

Mark ruled on 2026-12-12: “Keep working Sets and retained snapshots distinct,
including when synced.” They keep their separate owners even when the same
Card ID occurs in both. The [Card setup link plan](2026-12-12_card_setup_link_plan.md)
applies this distinction to local authored setup links without changing the
working or retained IDs. This does not implement W6.

## Hocket and Redshank (2026-12-23)

Both open their domain through `domain-store`, start empty and leave their old
files on disk.

- **Hocket** keeps its projects in `music`, one line of history per project
  (`music_records::projects`). Layers added on two devices are both kept. `.hock`
  files remain for file copies and handoff. `HOCKET_PROJECTS=files` keeps
  projects in files, as do scenario runs and a machine where the store cannot
  open.
- **Redshank** keeps its library, notes and voice audio in `listening`
  (`ports/redshank/records`). Its place in each episode is written at most once a
  minute. If the store cannot open, Redshank says so and does not save.

## Open questions

- Who signs the release validators, and which installer runs
  `djinn --approve-domain`. The packaging scripts carry no validator yet.
- Whether authored themes (`themes.json`, application-wide today) should
  follow the person too.

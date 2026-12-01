# Portable scenes

Moved from `README.md` on 2026-11-30. The text is unchanged apart from link paths.

## Portable fretboard recipes

`woodshed_core::fretboard_scene::stage_fretboard_scene(&stage, reading_id)`
exports the current resolved Scale or Chord lens as the shared `SceneInput`.
It reads the real tuning and `StageState::dots()` without changing the Stage,
audio transport or retained material. Displayed strings are reversed into the
shared highest-first convention while occurrence keys retain the original
string/fret identity. Pitch-class resources remain shared across octaves;
third/fifth roles preserve the source's degree spelling, including altered
fifths. Unresolved transport/exercise lenses are refused.

An explicit command-line Stage uses the same model and catalog:

```sh
cargo run --features portable-scenes -p woodshed-core --bin woodshed-fretboard-scene -- \
  C Major 0 5 fretboard.scene.json
```

The arguments are root name, exact chord catalog name, tuning catalog index,
highest fret and a new output path. The output imports into Graphshell's
Portable scenes or another shared-recipe host. This adds the model adapter and
file exporter; existing native fretboard controls keep their current renderer.

## Portable progression templates

With `portable-scenes`, `progression_scene::progression_scene(&stage, &song,
reading_id)` presents the selected progression's relative roles and a supplied
`SongDoc` arrangement separately. Each role aligns by ordinal to one song
block; blocks retain their beats, bar lengths, tempo disclosure and rests.
Relative roles survive transposition while concrete chord identities change.
The function borrows both sources and performs no playback or harmonic analysis.

```sh
cargo run --features portable-scenes -p woodshed-core --bin woodshed-progression-scene -- \
  C 'ii-V-I (Jazz)' 100 1,1,2 progression.scene.json
```

The block lengths above give ii and V one bar each, and I two bars. Graphshell's
Portable scenes includes exports of this arrangement in C and G alongside
metre. The shared template owns lanes, nested groups, tick spans, expected
slots and supplied occurrence alignments. Woodshed owns the chord meaning.
The SongDoc convenience adapter keeps one block per role. The explicit Set
adapter below supports independent alignment; native progression panels remain
separate work. The committed canonical scene cohort supports this optional exporter.

The explicit `arrangement_scene::arrangement_scene(&stage, &set, &arrangement,
reading_id)` uses the Set's persistent `CardId`s. `ProgressionArrangement`
keeps expected role spans independent from card spans and explicit rests.
Several cards can align to one role; absent alignment remains unplaced. Saved
selected card shapes become occurrence-linked fretboard readings. Unselected
shapes stay absent; stale fingerprints or setup mismatches are refused.
Physical fret positions retain capo-aware concert pitches. The adapter borrows
its sources and performs no playback, source edits or conformity inference.

```sh
cargo run -p woodshed-core --features portable-scenes --bin woodshed-arrangement-scene -- \
  regular regular.scene.json
cargo run -p woodshed-core --features portable-scenes --bin woodshed-arrangement-scene -- \
  varied varied.scene.json
```

These reproducible studies use the real Set and shape-selection APIs. Both
carry the same ii–V–I expectations. The varied study shortens V, inserts a rest,
and gives two tonic occurrences different saved voicings. Graphshell imports
the versioned scene document and shows the supplied voicing for the selected
occurrence, without a Woodshed dependency or a host-side chord resolver.

### Saved Set arrangements

Musical arrangements now travel with the ordinary Set in session persistence,
inactive working Sets, and retained snapshots. They store independent role
spans, Card-ID alignments, and authored rests, together with the named
progression's exact roles, key, tuning pitches, and inherited neck window.
Navigating to another Stage lens does not retarget a saved arrangement.
Deleted Cards and changed templates remain authored data; export reports the
unresolved reference rather than guessing a replacement. Opening a retained
copy or duplicating a Set remaps its alignment to the new Card IDs, including
reserved IDs for references whose Cards are missing.

The native **Arrangement** workspace authors that attachment with a live shared
scene preview. Choose a progression in Practice, open Arrangement, then start
a template. Edit expected role spans, placed/unplaced Card spans and role
assignments, or add authored rests. “Place cards in Set order” is an explicit
starting layout. Inspect a Card in the form or scene reading to reveal its
saved voicing on the linked fretboard. Edits stay in a draft for each working
Set until **Save arrangement**; Reload discards that draft. Closing with unsaved
drafts asks whether to keep editing or explicitly discard them. Validation
errors clear the preview and block Save. Compact panels scroll the primary
scene horizontally to preserve readable labels. Arrangement editing preserves Card
instructions, rehearsal timing, and audio transport.

`woodshed-saved-arrangement` operates on an explicit JSON session exchange
copy (`PersistedSession`) and its settings (`AppSettings`). The desktop's
persona store continues through its existing sealed storage path. An alignment
file is the JSON form of `ProgressionArrangement`
(`crates/woodshedding/src/rehearsal/arrangement.rs`).

```sh
cargo run -p woodshed-core --features portable-scenes --bin woodshed-saved-arrangement -- \
  attach session.json settings.json working 1 alignment.json arranged-session.json
cargo run -p woodshed-core --features portable-scenes --bin woodshed-saved-arrangement -- \
  export arranged-session.json working 1 my-practice/session-1/set-1 arrangement.scene.json
```

Choose a persistent working Set ID, including an inactive Set, or use
`export SESSION.json retained SAVED_SET_ID READING_ID OUTPUT.json` for a
retained snapshot. The reading ID is an explicit stable namespace chosen by
the caller; keep it fixed across exports of the same source. Retained snapshots
are read-only; open a working copy before authoring changes. Attach changes
only the chosen Set's attachment in the new exchange copy, preserving unknown
source fields. All inputs remain unchanged and every output path must be new.
The resulting scene document imports through Graphshell's existing recipe
control, including its occurrence-linked saved fretboard readings.

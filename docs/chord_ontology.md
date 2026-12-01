# Chord ontology

Moved from `README.md` on 2026-11-30. The text is unchanged apart from link paths.

The Progressions board reads the Roman Chord vocabulary bundled in
`crates/woodshed-views/ontology`. Each role card identifies its Roman chord.
Select a chord quality to compare its positions in that progression. Counts
include every occurrence, including repeated chords. **All positions** restores
the full sequence. Selecting a visible chord shows that position on the
fretboard. The active vocabulary supplies the filter label.

Set `WOODSHED_ONTOLOGY_DIR` before launch to use a local lens. Start by
copying the bundled `lens.toml` into that directory. Its `select` list can
select additional vocabulary packs stored beside it or drop the Roman Chord
pack. An empty `[lens]` keeps the ordinary progression board.

# Woodshed

Woodshed is an offline-first practice toolkit for guitar and other fretted
instruments. Its catalogs stage chords, scales, arpeggios, progressions, and
exercises into an ordered practice Set; Rehearsal streams that Set as guided
practice, and the Looper repeats it for live-input recording. A fretboard,
tuner, metronome, MIDI clock, and latency calibration round out the practice
environment. The theory model supports arbitrary string counts and tunings.

<p align="center">
  <img src="assets/screenshots/stage.png" alt="Woodshed Stage showing the A minor pentatonic scale across the fretboard, the scale catalog, related material to stage next, and an empty Set" width="880"><br>
  <sub>Stage: a scale across the neck, with related material to stage next.</sub>
</p>

<p align="center">
  <img src="assets/screenshots/related.png" alt="Woodshed Related view: a map of material connected to the minor pentatonic scale beside a list of chords and scales to stage" width="880"><br>
  <sub>Related: what connects to the current material, as a map and a list.</sub>
</p>

## Status (2026-12-13)

Desktop alpha. Source builds are the supported way to try it. Local packaging
scripts produce checksummed macOS app, Linux portable, and Windows ZIP archives.
A downloadable candidate needs packaging and extracted-app validation at its
exact revision. Signing,
notarization where applicable, third-party notices, and installer work remain
part of broader release preparation.

- The desktop app runs on the shared Cambium desktop host (`cambium-desktop`,
  in [Graphshell](https://github.com/merely-made/graphshell)). Woodshed was
  the donor of that host and is its first consumer.
- [Try Woodshed in a browser](https://mer3ly.net/woodshed/) with WebGPU.
  Stage and playback use the same Rust views and audio backend as desktop.
  The [deployed build](https://github.com/merely-made/mer3ly.net/blob/main/apps.toml)
  can lag main. The December 12 sound release predates the note clock. Sound starts after a gesture. Each
  visit starts fresh. Use desktop for saving, microphone input and MIDI.
- On desktop, choose a persona at startup or switch in Settings. Its practice
  session and recordings are sealed locally. Paired-device sync and creating
  a persona inside Woodshed remain open.
- On current main, pick a catalog item. In **Related**, compare the notes it shares with
  a suggestion and the notes it adds. Choose **Settings → Stage → Related
  reading** to switch between the clock and graph. Stage material into a Set,
  then rehearse it or loop it. **Suggest** offers material to preview, accept
  or decline. Rules work locally; the optional model is not needed.
- The Looper records takes as Hocket layers. **Clear** deselects a take but
  keeps its audio. **Purge unused takes** frees the space after confirmation.
  **Export to Hocket…** writes an independent project, not a live link back
  to the Set. The current shared budget for stored audio is about 6 min 20 s
  at 44.1 kHz, including cleared and replaced takes.
- **Guitar** mounts Ringdown's controls. A Card can refer to a local setup;
  exporting a Set omits that link. A Host-targeted press can control the
  Looper, and a guitar loop imported over USB gets its own Hocket track.
  Woodshed does not open Ringdown's private app link. See the
  [hands-on checks](design_docs/2026-12-07_hands_on_checks.md) for device
  and standalone playback checks still owed.

Current plans and completed records are indexed in
[design_docs/](design_docs/DOC_README.md). The release baseline is a clean
checkout with the recorded resolution, passing local CPU and intended-platform host checks, and a
checksummed package validated after extraction.
That baseline is not the 1.0 product proof. The 1.0 claim requires one
persisted practice flow that connects musical material, a playable instrument
route, honest practice history, and an intelligible next step.

## Workspace

The root workspace has 28 packages in [crates/](crates/). The three
[ports](ports/) are separate Cargo workspaces in this checkout. Run their
commands from their own directories.

| Responsibility | Root crates |
| --- | --- |
| Theory, notation and practice | `woodshedding`, `woodshed-notation`, `music-domain`, `woodshed-core`, `woodshed-graph`, `woodshed-suggest-model` |
| Practice hosts | `woodshed-views`, `woodshed-genet`, `woodshed-web`, `woodshed-audio`, `woodshed-playback` |
| Device, DSP and packs | `audio-runtime`, `audio-primitives`, `audio-pattern`, `audio-packs`, `audio-pack-views`, `audio-stems` |
| [Hocket](ports/hocket/README.md): recording and project exchange | `hocket-model`, `hocket-project`, `hocket-recorder`, `hocket-views` |
| [Ringdown](ports/ringdown/README.md): instrument control | `woodshed-instrument`, `midi-runtime`, `ringdown-model`, `ringdown-session`, `ringdown-views` |
| Media | [`wavicle`](crates/wavicle/README.md) for WavPack; `timed-text` for WebVTT |

[Redshank](ports/redshank/README.md) owns listening, annotations and its
library in its own workspace. Sharing the audio runtime does not put its
library inside Woodshed.

## Use

Run from the Woodshed root:

```sh
cargo run -p woodshed-genet       # the desktop app
cargo test -p woodshed-core -p woodshed-views
```

The manifest takes Graphshell, Genet and the other family repositories from
git on their `main` branches, with no sibling checkouts needed. `Cargo.lock`
is not tracked. What cargo resolved for each commit is kept as a git note
under `refs/notes/resolved`, holding the root, port and fixture lockfiles.
`house resolved show <commit> --write` (from `house` in
[Eidetic](https://github.com/merely-made/eidetic)) fetches the note if it is
missing and writes those lockfiles. The validation script expects existing locks; restore the recorded set when reproducing a specific build.
Without them, a build resolves every family repository at its current `main`.
A gitignored `.cargo/config.toml` may redirect those sources to sibling paths
for local development.

Toolchain: `rust-toolchain.toml` follows the `stable` channel, so the
compiler is whatever stable rustup installs (1.100.1 on 2026-12-04). The
family last reconciled the workspace on 1.99.1 (2026-11-03). The minimum
supported version is 1.97.1, set as `rust-version` in `Cargo.toml`.

Linux builds need ALSA, Fontconfig, D-Bus development headers, and `pkg-config`
(`libasound2-dev libfontconfig1-dev libdbus-1-dev pkg-config` on Ubuntu).
These commands run the suites with their default ignored-test policy; they do not
open audio/Bluetooth devices or qualify native capture, fresh-process reopen,
or hardware behavior. Those acceptance lanes retain their explicit fixtures
and device requirements.

## Guides

- [Practice comparisons, positions and playable transitions](#comparing-music-and-writing-a-change)

- [Appearance](docs/appearance.md): themes, the Tabard workshop, and where the
  theme library lives.
- [Building, testing and packaging](docs/build_and_release.md): per-workspace
  checks, platform archives and release tags.
- [Portable scenes](docs/portable_scenes.md): exporting fretboards,
  progressions and saved Set arrangements as shared scene documents.
- [Chord ontology](docs/chord_ontology.md): the Roman Chord vocabulary and
  local lenses.

### Comparing music and writing a change

On **Practice**, choose a scale, chord or arpeggio. The neck keeps the
catalog selection when you select a Card. Compare it with the selected
Card or point to a suggestion. A square outline marks a Card contact and
a round outline marks a candidate. Select a suggestion to keep comparing
it, then use **Hear** or **Add candidate**. The candidate carries its own
root: try C major pentatonic over A minor pentatonic. You can also type
a root followed by a space in search, for example `Bb Minor 7`.

- **Align: note** puts the same sounding pitch classes in the same columns.
  Switch to degree to line up functions relative to each root. Select a
  cell to locate the note on the neck.
- **Width** changes the fret span of the positions offered. Pick a range
  for a playable scale traversal. **Whole neck** clears that choice.
  Add the position to save its contacts with the Card. Browsing a different
  position afterward leaves the saved one alone.
- Choose **1 → 2 · Direct** between two Cards in the Set rail (below
  the neck on smaller screens). **Inspect** opens the workbench. The small
  neck shows A, B and shared contacts. Tab reads from string 1 at the top,
  with the original contacts at the edges. A cross means unused, a dot
  means empty or unknown, and an ellipsis means multiple contacts.
  Choose **Write** or select a tab cell. **Fit** uses cells at the end of
  the first Card and the beginning of the second. **Insert** adds cells
  between them. At two cells per beat, four cells are two beats.
- Name the version. Select the line, target string or event and tone,
  and what to preserve: fret contact, MIDI pitch or degree. A and B in
  **Degree A** and **Degree B** mean the outgoing and incoming Cards.
  **Key** uses the browsed root. Choose the attack and duration, then
  enter a fret from the tab row, use **Write on neck**, or enter the
  displayed value. **+ Voice** adds an event/tone lane below the strings.
  **Rest** reserves silence; **Erase** removes an event.
  Unwritten cells in a replaced line are silent. Use whole replacement
  to displace all voices in the window.
- **Hear draft** previews the edit. **New version** gives a variation
  its own identity. Save edits before leaving with **← Back**. **Save** retains it; **Save & use** also chooses it
  for the Set. **Use Direct** bypasses the saved music. Undo is available
  while that Set still contains the exact edited transitions.
- For **Practise pair**, choose the versions to compare in order and set
  the pass count and tempo. A lead or landing of zero uses the whole Card.
  Reset restarts directly. A rest adds silent beats. To hear a composed
  return, use **Reverse** to write and select that direction too.
  Adjust **Manual A beats** and **Manual B beats** independently for the
  drill. In normal rehearsal, **Next** cues the Manual tail and **Skip**
  goes straight to the next Card.
  Practice counts reflect playback, not an assessment of your playing.
  Moving another Card between the pair parks the saved change. Restore
  adjacency or explicitly move the passage and save it.

The editor does not edit audio in recorded takes. If an inserted span
conflicts with a captured loop's length, the original clock and audio
remain intact. Score placements are not automatically rewritten.

## History

- 2026-08-09: migrated onto the shared Cambium desktop host. The app binary
  shrank from 1728 to 211 lines of host code, and both semantic scenario
  receipts passed unchanged.
- Custody clients use Ostiary admission and Dramatis's Castellan clients
  (2026-11-04); see the
  [preservation plan](design_docs/2026-11-03_preservation_input_admission_plan.md#custody-client-receiving-2026-11-04).
- Window frame moved onto the host seam 2026-08-10; window-chrome controls
  are named for screen readers.

## License

MPL-2.0. See [LICENSE](LICENSE).

## Local checks

Enable the commit checks with `prek install --allow-missing-config`; run
`prek run --all-files` alongside the existing local gates. Check definitions
live in `.pre-commit-config.yaml`, with source-size exclusions and exceptions
in `line-ceiling.toml`. Shared house style and rollout: `mere/design_docs/mere_docs/implementation_strategy/2026-10-30_house_style_plan.md`.

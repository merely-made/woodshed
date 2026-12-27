# Woodshed

Woodshed is an experimental offline-first practice toolkit for guitar and other
fretted instruments. Its catalogs stage chords, scales, arpeggios,
progressions, and exercises into an ordered practice Set; Rehearsal steps
through that Set, and the Looper repeats it for layered recording. A fretboard,
tuner, metronome, MIDI clock, and latency calibration sit beside it, and the
theory model generalizes across string counts and tunings.

<p align="center">
  <img src="assets/screenshots/stage.png" alt="Woodshed Stage showing the A minor pentatonic scale across the fretboard, the scale catalog, related material to stage next, and an empty Set" width="880"><br>
  <sub>Stage: a scale across the neck, with related material to stage next.</sub>
</p>

<p align="center">
  <img src="assets/screenshots/related.png" alt="Woodshed Related view: a map of material connected to the minor pentatonic scale beside a list of chords and scales to stage" width="880"><br>
  <sub>Related: what connects to the current material, as a map and a list.</sub>
</p>

## Status

Desktop alpha, tried from source builds. Active plans and open checks live in
[`design_docs/DOC_README.md`](design_docs/DOC_README.md) and
[`design_docs/2026-12-07_hands_on_checks.md`](design_docs/2026-12-07_hands_on_checks.md).

- **Desktop and web:** native desktop runs on `cambium-desktop` from
  [Cambium](https://github.com/merely-made/cambium). A WebGPU browser build of
  the same views and playback engine runs at
  [mer3ly.net/woodshed/](https://mer3ly.net/woodshed/) (fresh session per
  visit; saving, microphone capture, and MIDI require the desktop build).
- **Practice and music mere:** **Related** compares shared and added notes on a
  note clock or graph; **Suggest** proposes ranked material locally (with an
  optional Distillery model worker). Practice data persists in the persona's
  music mere (`music-records` and `authority-guest`).
- **Looper and Guitar:** Looper takes record as Hocket layers (~6 min 20 s
  shared audio budget at 44.1 kHz) and can export one-way to standalone `.hock`
  projects. **Guitar** docks Ringdown's shared controls for MIDI/BLE-MIDI
  setups, host-targeted Looper pedals, and USB loop imports into Hocket.
- **Hocket** opens independent recording projects from the desktop workspace
  strip. Save to your persona’s library or a `.hock` file, load a drum kit
  and export a WAV mix. An empty project can copy the practice tempo and
  meter. Enable **Keep playing when hidden** to hear loops in other panels.

## Workspace

The root workspace holds 32 crates under [`crates/`](crates/) (plus the
standalone `authority-guest/` Wasm authority guest). Three independent product
workspaces live under [`ports/`](ports/) and build from their own directories:

| Area | Root crates |
| --- | --- |
| Theory, notation, and domain | `woodshedding`, `woodshed-notation`, `music-domain`, `music-records`, `woodshed-core`, `woodshed-graph`, `woodshed-suggest-model` |
| Practice views and hosts | `woodshed-views`, `woodshed-genet`, `woodshed-web`, `woodshed-audio`, `woodshed-playback` |
| Shared audio, DSP, and kits | `audio-runtime`, `audio-primitives`, `audio-pattern`, `audio-packs`, `audio-pack-views`, `audio-stems` |
| [Hocket](ports/hocket/README.md) shared crates | `hocket-model`, `hocket-project`, `hocket-recorder`, `hocket-engine`, `hocket-views`, [`hocket-app`](crates/hocket-app/), [`hocket-host`](crates/hocket-host/) |
| [Ringdown](ports/ringdown/README.md) shared crates | `woodshed-instrument`, `midi-runtime`, `ringdown-model`, `ringdown-session`, `ringdown-views` |
| Codecs and captions | [`wavicle`](crates/wavicle/README.md) (WavPack v5), `timed-text` (WebVTT) |

[Redshank](ports/redshank/README.md) (`ports/redshank`) is the standalone
listening and timed-annotation workspace sharing `audio-primitives`.

## Build and run

Builds on stable Rust (`rust-toolchain.toml`, MSRV 1.97.1), resolving family
repositories (`mere`, `cambium`, `graphshell`, `scenograph`, `genet`,
`eidetic`, `dramatis`, `distillery`) from git on `main`. `Cargo.lock` is
untracked; restore recorded lockfiles across root and ports from git notes with
`house resolved show <commit> --write`.

```sh
cargo run -p woodshed-genet                     # desktop app
cargo test -p woodshed-core -p woodshed-views   # core and view tests
```

Linux builds need ALSA, Fontconfig, D-Bus headers, and `pkg-config`
(`libasound2-dev libfontconfig1-dev libdbus-1-dev pkg-config` on Ubuntu).
Enable commit hooks with `prek install` and run `prek run --all-files`.

## Guides

- [Comparing music and writing a change](docs/transitions_and_comparisons.md):
  note/degree alignment, neck position widths, and the transition workbench.
- [Building, testing, and packaging](docs/build_and_release.md): per-workspace
  validation (`scripts/validate-workspace.sh`), platform archives, and tags.
- [Appearance](docs/appearance.md), [Portable scenes](docs/portable_scenes.md),
  and [Chord ontology](docs/chord_ontology.md).

## License

MPL-2.0 ([`LICENSE`](LICENSE)).

---

*This readme is periodically refreshed with an automated workflow. I edit as needed but take it with a grain of salt!*

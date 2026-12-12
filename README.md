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

## Status (2026-11-04)

Desktop alpha. Source builds are the supported way to try it. Local packaging
scripts produce checksummed macOS app, Linux portable, and Windows ZIP archives.
A downloadable candidate needs packaging and extracted-app validation at its
exact revision. Signing,
notarization where applicable, third-party notices, and installer work remain
part of broader release preparation.

- The desktop app runs on the shared Cambium desktop host (`cambium-desktop`,
  in [Graphshell](https://github.com/merely-made/graphshell)). Woodshed was
  the donor of that host and is its first consumer.
- Practice sessions are sealed at rest under a persona-derived key
  (2026-08-08). Since the 2026-10-22 persona-store cutover, Cards, settings
  and captured PCM live in owner-specific persona stores, with no migration
  from the earlier singleton files; window geometry is a device-local
  `desktop.json`. Startup choice and live persona switching are landed;
  creating a persona inside Woodshed remains open.
- Root desktop audio uses one Firewheel graph and CPAL output stream for click,
  preview, saved backing and Set loops. Prepared commands, bounded voices and
  exclusive capture buffers replace the previous callback mixer locks. The
  shared tuner/onset/capture input remains lazy; capture currently requires
  equal nominal input/output rates. The
  [runtime implementation record](design_docs/archive_docs/2026-11-03/2026-07-11_stage_set_tools_plan.md#october-11-follow-up-single-output-runtime)
  keeps the source-specific checks; remaining capture work is P7 in the
  [Stage plan](design_docs/2026-11-03_stage_set_tools_plan.md#open-work-and-done-conditions).

Current plans and completed records are indexed in
[design_docs/](design_docs/DOC_README.md). The release baseline is a clean
locked checkout, passing local CPU and intended-platform host checks, and a
checksummed package validated after extraction.
That baseline is not the 1.0 product proof. The 1.0 claim requires one
persisted practice flow that connects musical material, a playable instrument
route, honest practice history, and an intelligible next step.

## Workspace

- Twenty-two root workspace crates. Woodshed: `woodshedding` (pure theory and
  practice model), `woodshed-notation` (chart, tab and staff leaves),
  `woodshed-core` (portable state and host seams), `music-domain` (admission
  of a complete practice candidate before it is saved), `woodshed-graph` (theory
  catalog as a content graph), `woodshed-audio` (Firewheel output, tuner and
  capture input), `woodshed-playback` (the audio backend the desktop and
  browser share), `woodshed-views` (Cambium product views), `woodshed-genet`
  (desktop application), `woodshed-web` (browser host, live at
  [mer3ly.net/woodshed](https://mer3ly.net/woodshed/) without microphone, MIDI
  or saving yet) and
  `woodshed-instrument` (standard MIDI I/O and clock). Shared audio:
  `audio-stems` (CPU stem separation using a supplied checkpoint),
  `audio-runtime` (the one Firewheel context and device stream per process),
  `audio-primitives` (pure-std DSP), `audio-pattern` (step patterns, sounds
  and MIDI-file export), `audio-packs` (kit admission and immutable
  snapshots) and `audio-pack-views` (Cambium kit controls). Shared recorder:
  `hocket-model` (session and history model), `hocket-project` (media,
  project storage, export and signed handoff), `hocket-recorder` (device-free
  recorder controller) and `hocket-views` (embeddable recorder surface).
  Also `timed-text` (bounded WebVTT transcript cues) and `wavicle` (a pure-Rust WavPack v5 codec). Smart-instrument control
  is not yet connected to the product views.
- `ports/` holds the Hocket, Redshank, and Ringdown products. Each is an
  embeddable nested Cargo workspace with its own lockfile, package versions,
  release tags, and validation commands. Hocket and Redshank take the shared
  root crates by path, and those crates are unpublished, so both ports build
  only inside this checkout. Shared audio code stays in the root `crates/`
  directory.

## Use

```sh
house resolved show HEAD --write  # restore the recorded lockfiles
cargo run -p woodshed-genet       # the desktop app
scripts/validate-workspace.sh lockfile woodshed
scripts/validate-workspace.sh test woodshed
```

The manifest takes Graphshell, Genet and the other family repositories from
git on their `main` branches, with no sibling checkouts needed. `Cargo.lock`
is not tracked. What cargo resolved for each commit is kept as a git note
under `refs/notes/resolved`, holding the root, port and fixture lockfiles.
`house resolved show <commit> --write` (from `house` in
[Eidetic](https://github.com/merely-made/eidetic)) fetches the note if it is
missing and writes those lockfiles. The validation and packaging scripts run
`--locked`, so restore the lockfiles before running them on a fresh clone.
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

- [Appearance](docs/appearance.md): themes, the Tabard workshop, and where the
  theme library lives.
- [Building, testing and packaging](docs/build_and_release.md): per-workspace
  checks, platform archives and release tags.
- [Portable scenes](docs/portable_scenes.md): exporting fretboards,
  progressions and saved Set arrangements as shared scene documents.
- [Chord ontology](docs/chord_ontology.md): the Roman Chord vocabulary and
  local lenses.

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

---

*This README was generated by AI and will be edited by the author upon
release.*

# Longer patterns and export mods

**Status (2027-01-01):** in progress. Patterns longer than one bar and the
first export mod are implemented and tested in software. Listening, screen and
guitar checks are open, and no app loads the mod yet.

## Aim

Drum patterns with fills and real forms, and a way to write them that any app
in the stack can load. HyVibe's guitar is one destination; a DAW is another.
Capabilities are WebAssembly components behind a WIT interface, so the work is
not tied to the app it was made in.

## Decisions

- **D1. A pattern's length is read from its steps.** Each track holds a whole
  number of bars, the same for every track. There is no stored bar count to
  disagree with the steps, and saved one-bar patterns keep their bytes and
  revisions. Limits: 64 bars and 4096 steps.
- **D2. A pack that ships longer patterns requires `step.bars.v1`** in place
  of `step.one_bar.v1`. An older reader refuses it by name. A player's longer
  edit of a one-bar pack needs no change to the pack.
- **D3. A long rhythm runs on across Cards.** Each Card starts on a barline, as
  before, and the rhythm continues with its next bar, through Set and Card
  loops too. Play from the top, rewind, step and seek restart it at bar 1.
- **D4. The guitar repeats a whole number of patterns.** The chosen bar count
  stands when the pattern fits it. Otherwise the export uses the shortest count
  the pattern fills, and the screen offers only counts that fit. Past 16 bars
  Send is refused.
- **D5. `mere:music` is the interface, and Woodshed owns it.** The world
  `pattern-exporter` takes one pattern and returns one file or a refusal in
  words. It names its own format, so a mod for another file type needs no
  interface change. It imports no host function.

## Phases

### M1. Longer patterns

Done when a twelve-bar pattern with a fill edits, saves, reopens, renders and
exports with the fill in its own bar only. **Landed.**

### M2. MIDI export mod

Done when a component built from `midi-export-guest` loads through
`pattern-export` and returns the same bytes as the built-in export.
**Landed.**

### M3. An app loads the mod

An app offers installed export mods beside its own export. Done when a player
adds the component and saves a file through it without a rebuild. Open: where
mods are installed and how they are signed. Graphshell's `mod-host` has pack
kinds for parsers and viewers, none for exporters.

### M4. Checks by hand

See the Ringdown section of the [hands-on checks](2026-12-07_hands_on_checks.md).

## Findings

- 2027-01-01: the live engine restarted the drum pattern at step 0 on every
  Card (`output_runtime/processor`). One-bar patterns hid it. Under a longer
  pattern, short Cards would only ever have played its first bar.
- 2027-01-01: prepared playback kept one sound buffer per step. Steps that
  strike the same voices now share one, so repeating a bar costs no memory.
- 2027-01-01: Hocket adds a drum loop only when the pattern fits the
  project's loop length a whole number of times. Otherwise it says so.
- 2027-01-01: Graphshell's `guest-sandbox` runs the mod unchanged from outside
  that repository. Woodshed needed no Graphshell change.

## Progress

- 2027-01-01: M1 in `audio-pattern`, `audio-packs`, `audio-pack-views`,
  `woodshed-audio`, `hocket-app` and the Ringdown crates.
- 2027-01-01: M2 in `crates/pattern-export` and `midi-export-guest`.

## Follow-ons

- A MIDI file with one named track per drum, which is easier to mix in a DAW.
- Exporter mods for other formats, and an interface for rendered audio.

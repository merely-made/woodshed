# Ringdown

Ringdown is an experimental desktop and CLI controller for a HyVibe smart
guitar, hosted as an independent Cargo workspace under Woodshed's
`ports/ringdown`. Trigger actions from a screen pad, keyboard key, or MIDI
controller, prepare setups, and write drum patterns (one lead-in bar, then 2 to 16
looping bars) to the mounted `HYVIBE` USB volume.

A *ringdown* is how a resonating body decays once it stops being driven, such
as a struck string or a guitar top excited by an internal actuator.

Ringdown is not affiliated with or endorsed by HyVibe; "HyVibe" is their
trademark, used here only to identify what this software interoperates with.

## Packages and boundary

Shared portable crates (`woodshed-instrument`, `midi-runtime`,
`ringdown-model`, `ringdown-session`, `ringdown-views`) live in Woodshed's root
`crates/` so Woodshed's **Guitar** section and `ringdown-desktop` mount the
same screens and per-machine settings (`<config dir>/merely/ringdown/settings.json`).

| Path | Package | Role |
| --- | --- | --- |
| `apps/ringdown` | `ringdown-desktop` | Standalone guitar-remote window (Play, Patterns, Inputs, Connection; optional Tones) |
| `apps/probe` | `ringdown-probe` | CLI for kit/MIDI export, OS MIDI sends, BLE-MIDI pedal console, and opt-in diagnostics |
| `crates/ringdown`, `ringdown-ble`, `ringdown-client`, `ringdown-app-link` | Research libraries | Sans-I/O RPC codec, btleplug BLE transport, and private app-link session (excluded from default builds) |

## Status

Implemented across `ringdown-desktop`, `ringdown-probe`, and Woodshed's Guitar
section (`Load on guitar` setup links, `Fetch latest guitar loop` into Hocket,
and Host-targeted Looper pedal mappings). Default builds carry only standard
MIDI, BLE-MIDI, and USB file export; the opt-in `hyvibe-rpc` feature enables
the private Bluetooth app link. Live instrument and multi-link checks owed on
the December desktop build are listed in
[`../../design_docs/2026-12-07_hands_on_checks.md`](../../design_docs/2026-12-07_hands_on_checks.md)
and [`design_docs/DOC_README.md`](design_docs/DOC_README.md).

## Build and run

Run from `ports/ringdown`:

```sh
cargo run --release -p ringdown-desktop
cargo run --release -p ringdown-desktop -- --settings ./ringdown-settings.json
cargo build --release -p ringdown-probe
```

From the Woodshed repository root, verify that default builds exclude private
RPC crates with `python3 scripts/check-instrument-boundary.py --suite`.

## Guides

- [Probe CLI, BLE-MIDI, and research builds](docs/probe_and_ble_midi.md):
  `ringdown-probe` commands, BLE-MIDI platform encryption rules, JSONL stdio
  scripting, and the opt-in `hyvibe-rpc` boundary.
- [Design document index](design_docs/DOC_README.md) and
  [GUI plan](design_docs/2026-12-08_gui_plan.md).

## License

MPL-2.0.

---

*This readme is periodically refreshed with an automated workflow. I edit as needed but take it with a grain of salt!*

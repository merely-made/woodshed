# Ringdown Probe CLI, BLE-MIDI, and Research Builds

## Standards-based CLI (`ringdown-probe`)

`ringdown-probe` is one of Ringdown's two default workspace binaries alongside
`ringdown-desktop`. Its default configuration builds only standards-based MIDI,
BLE-MIDI peripheral output, and kit/SMF file export, excluding private HyVibe
RPC crates (`python3 scripts/check-instrument-boundary.py --suite` from the
Woodshed root checks this boundary).

```sh
cargo build --release -p ringdown-probe

ringdown-probe --audio-pack bundled backbeat new-beat.mid new-rhythm.json
ringdown-probe --midi-ports
ringdown-probe --midi-send 'Exact OS output name' 1 cc 67 127
ringdown-probe --midi-send 'Exact OS output name' 1 cc 67 0
```

`--no-default-features` compiles file export only; `--features midi` enables OS
MIDI ports without the BLE peripheral driver.

## Persistent BLE-MIDI software pedal

```sh
ringdown-probe --ble-midi Ringdown
# Explicit opt-in for receivers that do not negotiate BLE notification encryption:
ringdown-probe --ble-midi Ringdown --unencrypted-compatibility
```

Interactive console commands: `status`, `send 1 cc 67 127`, `send 1 cc 67 0`,
`reopen`, and `quit`. Startup, listing, and reopen transmit nothing; sending
requires an active subscriber, and failed or uncertain sends are reported
without automatic retry.

- **Platform requirements:** macOS uses CoreBluetooth (Bluetooth permission);
  Linux uses BlueZ over D-Bus with an advertising adapter and notification
  encryption flag support; Windows checks peripheral-role support and currently
  refuses encrypted mode because WinRT notification-encryption enforcement is
  unverified (requiring explicit `--unencrypted-compatibility` rather than
  silently downgrading).
- **JSONL stdio scripting:** both `ringdown-desktop --midi-pedal-stdio` and
  `woodshed-genet --midi-pedal-stdio` accept JSON-line `status` and `trigger`
  commands against current action IDs and output generations. Disarming live
  keys/controllers in the UI does not disable `--midi-pedal-stdio` triggers.

## Opt-in `hyvibe-rpc` research builds

Private protocol and capture diagnostics require explicit features (`--workspace`
and `--all-features` also pull them in and are not standards-only release
builds):

```sh
cargo build --release -p ringdown-desktop --features hyvibe-rpc
cargo run -p ringdown-probe --no-default-features --features hyvibe-rpc -- --rpc --help
cargo run -p ringdown-probe --no-default-features --features packetlogger -- --decode-pklg capture.pklg
```

In `ringdown-desktop`, `hyvibe-rpc` adds the **Tones** tab (nine preset slots,
thirteen-effect chain editor, Apply, Snapshot, Restore, Import from USB), app
pads (`tone-slot-1` through `tone-slot-9`, `metronome-start`, `metronome-stop`),
and setup slot/metronome switching over Bluetooth. Requests that time out mark
state unknown without resending, the vendor mobile app overwrites presets when
it connects, and the driver permanently refuses `ReadConfig` because observed
firmware hung until power-cycled.

Provenance, interoperability boundaries, and open publication questions are
recorded in [`../design_docs/2026-09-02_client_surface_plan.md`](../design_docs/2026-09-02_client_surface_plan.md).

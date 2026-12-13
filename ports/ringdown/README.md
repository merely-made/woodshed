# Ringdown

Ringdown controls a HyVibe guitar from a desktop app or Woodshed's Guitar
section. Play from a pad, key or MIDI controller, prepare setups and send
drum patterns over USB. The standard build includes MIDI and BLE-MIDI.
The separate `hyvibe-rpc` research build adds the private Bluetooth app
link. The `ringdown-probe` CLI remains available for file export and MIDI.

A *ringdown* is how a resonating system decays once it stops being driven — the
tail of a struck string, or of a guitar body rung by the actuator inside it.
Controlling how long the instrument keeps sounding is much of what this thing
is for.

## Status (2026-12-13)

The shared controls, desktop app and Woodshed integration are implemented.
Earlier hardware sessions confirmed individual pedal triggers and playback
of a custom five-bar file (one intro, four repeating). They did not exercise
the December desktop app. The [hands-on checks](../../design_docs/2026-12-07_hands_on_checks.md)
cover the window, independent MIDI capture, audition, USB, app link and
Woodshed controls. Other meters, firmware combinations and simultaneous
links still need instrument evidence.

## Desktop app

The `ringdown` app hosts the shared guitar-remote screens (the
[GUI plan](design_docs/2026-12-08_gui_plan.md)) in its own window: Play
(with setups), Patterns, Inputs and Connection over one Ringdown session and
the process's one MIDI owner, the screens Woodshed docks as its Guitar
section. Run from `ports/ringdown`:

```sh
cargo build --release -p ringdown-desktop
cargo run --release -p ringdown-desktop
cargo run --release -p ringdown-desktop -- --settings ./ringdown-settings.json
cargo run --release -p ringdown-desktop -- --midi-pedal-stdio
```

Choose a MIDI output (an OS port or the BLE peripheral) and an input under
Connection, MIDI ports; nothing opens a port at startup and choosing one sends
nothing. Bindings, mappings and evidence live in the per-machine settings file
Woodshed also reads (`<config dir>/merely/ringdown/settings.json`), unless
`--settings` names another. `--midi-pedal-stdio` accepts the same JSON-line
`status` and `trigger` commands as `woodshed-genet --midi-pedal-stdio`. The
default build carries no private crate; check it with
`python3 scripts/check-instrument-boundary.py --suite` from the repository root.
The command-line flag opts into scripting. Disarming keys and controllers
does **not** disable script triggers in this implementation.

The research build adds the private app link:

```sh
cargo build --release -p ringdown-desktop --features hyvibe-rpc
```

It adds a Tones tab (nine slots, the effect chain, Apply, Snapshot, Restore
and Import from USB), app pads (`tone-slot-1` to `tone-slot-9`,
`metronome-start`, `metronome-stop`) and setups that switch a slot and set the
metronome over the vendor app's Bluetooth link. A request that times out is
shown as unknown and never resent. The vendor app overwrites the guitar's
tones when it connects. This build is not a standards-only configuration: the
boundary suite's negative control requires it to select the private crates.

Patterns edits a kit pattern (Basic drums or a kit folder), auditions it on
the computer (the audio device opens on the first Audition) and writes the
guitar's file: one lead-in bar (the first bar, a count-in or silence) and four
repeating bars, as `NN-Name.mid` in the mounted `HYVIBE` volume's `Drums`
folder, only when you click Send to guitar. Files Ringdown did not write are
locked; replacing one it did write asks first. Each write is read back and
checked before it is recorded. Without the volume, Export to file writes the
same bytes anywhere. The volume is found by label on macOS and Linux; on
Windows choose its folder under Patterns. Starting the pattern happens on the
guitar.

In Woodshed's Guitar section the same session also serves Woodshed (GUI plan
R7): a Card can link a setup and load it from the Card editor (`Load on
guitar`); `Fetch latest guitar loop` copies the guitar's newest `/Loops`
recording off the mounted volume (or over the app link, where a build has
one) and hands it to Hocket on a `Guitar loop` track at its own tempo, meter
and bar count; and an action whose mapping Target is Host drives the Looper
action chosen in Woodshed's Settings, Looper. Woodshed's builds carry no app
link, so there a setup's parts report skipped and loops come over USB.

## Independent MIDI and Beats build

Run from `ports/ringdown`:

```sh
cargo build --release -p ringdown-probe
```

The CLI is one of two default members alongside the desktop app. The default CLI supports shared pack/MIDI-file
export, the existing OS MIDI ports and optional standard BLE peripheral output.
It excludes private HyVibe RPC libraries, their btleplug central driver and the
PacketLogger diagnostic.

```sh
ringdown-probe --audio-pack bundled backbeat new-beat.mid new-rhythm.json
ringdown-probe --midi-ports
ringdown-probe --midi-send 'Exact OS output name' 1 cc 67 127
ringdown-probe --midi-send 'Exact OS output name' 1 cc 67 0
```

Replace the output name with a listed MIDI port and configure the corresponding
binding on the instrument. These sends use the existing MIDI driver and do not
confirm an instrument action. For a persistent software pedal:

```sh
ringdown-probe --ble-midi Ringdown
# Explicit compatibility for receivers that do not negotiate encryption:
ringdown-probe --ble-midi Ringdown --unencrypted-compatibility
```

In that console use `status`, `send 1 cc 67 127`, `send 1 cc 67 0`, `reopen`,
and `quit`. Configure the instrument's binding before sending. Startup, listing
and reopen send no MIDI. Sending requires exactly one current subscriber and
uses the same `MidiOut::send_raw` path as OS ports. Refused/expired/uncertain
messages are reported and never retried automatically. Keep the console open
while pairing; one-shot `--midi-send` does not wait for a BLE subscription.

Mac uses CoreBluetooth with Bluetooth permission; Linux needs BlueZ/D-Bus and
an advertising-capable adapter. Windows checks peripheral-role support and
uses its system advertised name. Its encrypted choice currently refuses to
open because notification-encryption enforcement is not established through
WinRT; compatibility is an explicit choice. Linux encryption additionally
requires BlueZ to accept notification encryption flags. No silent downgrade.
See the [platform assessment and bounded qualification](design_docs/2026-09-02_client_surface_plan.md#ble-midi-peripheral-transport-2026-10-20).

File export creates new local files; guitar delivery remains explicit.
`--no-default-features` builds file-only; add `--features midi` for OS ports
without the peripheral supplier. The shared Woodshed desktop MIDI output
picker exposes both BLE choices and its existing status line reports state.
In Woodshed, use **Guitar → Inputs** to configure the pedal actions.
The former Effect Next/Previous controls have moved out of Audio and MIDI.
The [October scripting record](design_docs/2026-09-02_client_surface_plan.md#software-pedal-controls-and-scripting-2026-10-20)
covers the earlier two-action interface. Current JSONL status lists
`actions`; triggers name an action ID and the observed output revision and
generation. Refresh status after changing the output.

[Bounded acceptance](https://github.com/merely-made/woodshed/blob/445b7deca620f598b9ff3141d65c5549ba544d22/ports/ringdown/validation/pedal-acceptance_20261020/README.md) adds 57
focused software cases, actual macOS controls and fresh-process saved bindings,
independent scripted byte capture and an incomplete press/release outcome.
The owner confirms Next once and Previous once through the desktop writer;
MIDI OFF/ON reconnects without replay. The UI retains uncertain pedal outcomes
and their accepted-message counts. Native Windows/Linux, physical radio faults
and performance timing remain unqualified.

The same panel also provides saved keyboard and incoming MIDI Note/CC mappings
with Learn/Clear and explicit live arming. They feed the existing dispatcher;
learning sends nothing. Ordinary key autorepeat and repeated controller press
values are suppressed. The [input contract and focused evidence](design_docs/2026-09-02_client_surface_plan.md#keyboard-and-incoming-controller-mappings-2026-10-20)
record the shared-host synthesized-focus-press correction and the native/controller
qualification boundary.

Private research commands require explicit build features:

```sh
cargo run -p ringdown-probe --no-default-features --features hyvibe-rpc -- --rpc --help
cargo run -p ringdown-probe --no-default-features --features packetlogger -- --decode-pklg capture.pklg
```

`--workspace` or `--all-features` also selects research code and is not a
standards-only release configuration. The source repository still contains
private research modules; this is an independent binary boundary. See the
[build profiles, ownership and evidence](design_docs/2026-09-02_client_surface_plan.md#standards-based-midi-and-beats-build-isolation-2026-10-20).

## Split acceptance

The [2026-10-20 bounded acceptance](design_docs/2026-09-02_client_surface_plan.md#split-acceptance-2026-10-20)
passes 284 test executions across the selected feature/library/release cases.
Native virtual-port capture verifies the CLI's MIDI bytes; installed-pack
removal/reopen preserves MIDI; default/file-only builds exclude private code.
A read-only live RPC status check succeeds on H2S DSP V2.4.0 / ESP V1.3.0.
That earlier receipt covers dependency selection for Windows/Linux, not native
execution. The subsequent BLE slice adds target compilation and a Mac guitar
trigger; native Windows/Linux execution and broader guitar Beats profiles
remain open.

## Desktop reconnect acceptance

The [bounded desktop/reconnect qualification](design_docs/2026-09-02_client_surface_plan.md#desktop-path-and-reconnect-qualification-2026-10-20)
passes 36 focused cases and three native macOS cohorts. Actual desktop MIDI
clock controls produce exact independent receiver parity (293 messages); an
endpoint-removal/recreation trial pauses output, preserves its failure report,
and waits for explicit rearming (131 messages, exact receiver parity). The
actual BLE picker detects and reconnects to the owner's guitar without another
desktop click; that lifecycle check keeps clock off and sends zero messages.
A desktop BLE service reopen needed one guitar MIDI OFF/ON toggle to resubscribe.
Native Windows/Linux, physical BLE congestion, timing and runtime acceptance of
the subsequently implemented pedal controls remain separately scoped. Older receipts are retained unchanged.

## Existing capabilities

The following have historical device evidence; current firmware needs a fresh
qualification run. The typed driver/profile path also has scripted-link
coverage, which is distinct from those hardware sessions.

- Read identity, battery, storage and both firmware versions.
- Read and drive the instrument's metronome.
- Read the guitar's own measured body resonances — the plate modes it derives
  by calibration and notches to prevent feedback.
- Edit a preset's effect chain and hear it: add, remove, reorder and bypass
  any of the thirteen effects, with every knob the vendor app exposes. Rename
  presets and switch between them. Read the recordings stored on the device.
  Create a playable preset with the bank shape established by H47; save a
  local shadow profile for restoration. The vendor app was observed to
  overwrite the guitar's profile when it connects.
- Reach methods the vendor's app did not call in the original investigation,
  five of which were confirmed to exist on that firmware.

The driver refuses `ReadConfig`: it hung the observed firmware's RPC handler
until power-cycled. Working calls reach portions of that information. The
performance path retains this guard unless a firmware fix is established.

The [2026-10-18 USB inspection](https://github.com/merely-made/woodshed/blob/445b7deca620f598b9ff3141d65c5549ba544d22/ports/ringdown/validation/usb_20261018/README.md) read
stored user/device configuration with nine tone banks, listed 44 recording
files, and inspected ten drum MIDI-file headers. This supplies a file-based
snapshot source and stored Beats selection keys. Later [AP3 trials](https://github.com/merely-made/woodshed/blob/445b7deca620f598b9ff3141d65c5549ba544d22/validation/audio-packs-ap3_20261020/README.md)
confirmed original custom MIDI playback, reboot persistence and a scoped
five-bar 4/4 intro/loop rule. Broader firmware and live Beats RPC control remain
unqualified.

## Design

The private protocol was researched for interoperability using Android static
inspection and owned-device observations. Its provenance and terms questions
are recorded in the audit below. Architecture follows the retinue template — a sans-io protocol
core, a thin Bluetooth I/O shell, and receipt-driven validation.
[Woodshed](https://github.com/merely-made/woodshed) is the first consumer and
repository host. Ringdown remains a separately versioned and released nested
workspace under `ports/ringdown`.

Ringdown is not affiliated with or endorsed by HyVibe; "HyVibe" is their
trademark, used here only to say what this interoperates with.

Start with [`design_docs/DOC_README.md`](design_docs/DOC_README.md).

## Provenance and publication scope

The [2026-10-20 bounded audit](design_docs/2026-09-02_client_surface_plan.md#provenance-terms-and-standards-audit-2026-10-20)
separates public MIDI/SMF/JSON-RPC conventions from HyVibe-specific GATT,
framing, codec and command semantics. It records unresolved research-artifact,
terms, implementation-derivation, diagnostic-reference and release-packaging
questions; it is not legal clearance. A vendor outreach draft is saved in the
same plan and has not been sent.

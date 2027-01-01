# Hands-on checks: model suggestions, native audio and Ringdown

**Date:** 2026-12-07
**Status:** waiting on hardware runs.
**For:** open items in [Typed practice suggestions](2026-12-04_practice_suggestions_plan.md#qualification) (RTX receipt) and [Hosted audio](2026-12-04_audio_host_mounts_plan.md#evidence) (native shared stream and unplug, parent item 3), and the [Ringdown GUI plan](../ports/ringdown/design_docs/2026-12-08_gui_plan.md#qualification) (section 5).

Windows and Linux come first. The Mac section can wait. Record each result
under its check with the date, machine and commit (`git rev-parse --short HEAD`).

## Before any check

- `git pull` on `main`. The pinned toolchain is 1.97.1 or newer.
- Linux needs the ALSA, D-Bus and udev headers to build audio
  (`libasound2-dev libdbus-1-dev libudev-dev` on Debian and Ubuntu).

## 1. Windows: real model on O-PC (RTX 4060)

By default the model loads only on a confirmed discrete GPU. O-PC is the only
machine here that has one. The Mac needs the integrated-GPU setting (section 4).

**Model folder.** Download `Qwen/Qwen3-0.6B` from Hugging Face into a folder
named `Qwen3-0.6B`, anywhere on disk, for example `C:\models\Qwen3-0.6B`. It
needs `config.json`, `tokenizer.json`, `tokenizer_config.json` and
`model.safetensors`. The folder name becomes the model's label in the app.

```powershell
hf download Qwen/Qwen3-0.6B --local-dir C:\models\Qwen3-0.6B
```

### 1a. Model crate test

```powershell
$env:WOODSHED_SUGGEST_MODEL_DIR = "C:\models\Qwen3-0.6B"
cargo test -p woodshed-suggest-model --features gpu --release -- --ignored local_qwen3_practice_turn_replays --nocapture
```

**Done when:** the test passes and prints a line starting `provider=` that
names the RTX 4060. Paste that line into the record.

### 1b. In the app

```powershell
cargo run -p woodshed-genet --release --features model-suggestions
```

1. Settings, Suggestions: set **Source: Model**, then **Choose model folder…** and pick `C:\models\Qwen3-0.6B`. Leave placement at `ResidentQ8` and **Integrated GPU when there is no discrete one** off.
2. Stage: press **Suggest**.

Model output and the Rules fallback look different:

| | Badge on the suggestion | Notice |
|---|---|---|
| Model | `Qwen3-0.6B` (the folder name) | none |
| Rules fallback | `Rules` | `Model unavailable: … Using Rules.` |

3. Accept the suggestion, then in Settings, Suggestions press **Verify latest replay**.

**Done when:** the badge reads `Qwen3-0.6B`, no "Using Rules" notice shows,
Accept adds one Card, and Verify succeeds. A "Using Rules" notice is a fail.
Copy its full text into the record.

## 2. Windows and Linux: two audible surfaces on one stream

### Embedded Hocket

- In Woodshed, leave **Keep playing when hidden** off. Start the practice
  click and play a drum loop in Hocket. Close the panel. Listen for the
  click to continue in time and the drum loop to stop.
- Reopen the panel. Check that the microphone prompt waits for Record.
  Try denying access, then permitting it. Record a take and play it back.
- In Turnstone with `audio` enabled, start an episode and choose
  **Open Hocket**. Open a `.hock` file through the system dialog or add a drum
  loop to an armed track. Save and reopen it. Listen to both sources,
  then close Hocket and check that the episode continues uninterrupted.
  Check the system mixer for one output stream per running host.
- For device loss, repeat with a removable output as in section 3. Verify
  that the app reports the interruption and can play both sources again.
- With live services, check that another device receives a saved project
  with its audio. Check standalone update delivery against a live release.

### Shared stream harness

Woodshed's practice graph plays a 100 BPM click and a second mount plays
a quiet 220 Hz tone. Both run on one `AudioHost`.

```sh
cargo run -p woodshed-audio --example shared_host_native -- --no-unplug
```

Expected, phase by phase:

1. Click and tone together for 6 s.
2. Click stops and the tone keeps going without a gap, for 4 s.
3. Click comes back over the tone, for 4 s.

It prints `Mounts on the one stream: ["tone", "Woodshed"]` and then `PASS (shared stream only).`

**Done when:** you hear all three phases as described, with no dropout or
click in the tone when Woodshed leaves or returns, and the run prints `PASS`.
Run it on both Windows and Linux.

## 3. Windows and Linux: unplug the output mid-play

Use an output you can remove: USB or Bluetooth headphones or interface, or
disable the device in the system sound settings. On a laptop, the headphone
jack often shares the speakers' device and won't count as removing a device.
Make that output the default before starting.

```sh
cargo run -p woodshed-audio --example shared_host_native
```

After phase 3 it says `Phase 4: unplug or disable the output device now`.
Remove the device within 60 s.

Expected:

- It prints `stream stopped`, then within 30 s `Reopened … on "<new default>"`.
- Click and tone play on the new device for 5 s, then `PASS.`
- No crash or hang at any point.

**Done when:** the run prints `PASS.` and you hear both surfaces on the new
device.

Another result, also to record: on Linux with PipeWire or PulseAudio, the
system may move the stream to another output itself. The run then ends with
"no device loss reported within 60 s". If the sound moved and kept playing,
the system did the recovery, and that counts as a pass. If the sound went
silent, the host missed a dead stream. That is a fail.

### 3b. Same, in the Woodshed app

```sh
cargo run -p woodshed-genet --release
```

Start the metronome, then remove the output device.

**Done when:** the app doesn't freeze or crash, and pressing Play again
restores the click on the new default device.

## 4. Mac, later

- **Model on the M4:** run check 1b with the model folder copied over and
  **Integrated GPU when there is no discrete one: on**. With the setting off,
  the expected result is the recorded fallback ("Using Rules"). With it on,
  the badge should read `Qwen3-0.6B`. If the M4 can't use `ResidentQ8`, the
  notice names the weight format. Try `ResidentF32` next.
  **Done when:** the setting off falls back to Rules and the setting on gives
  a `Qwen3-0.6B` suggestion that accepts and verifies.

- **Shared stream:** check 2 on the Mac. Same expectations and done-condition.
- **Unplug:** check 3 and 3b on the Mac, with AirPods or a USB interface as
  the default output. Same expectations, including the "sound moved or went
  silent" reading if no loss is reported.

## 5. Ringdown app, Patterns and the app link (any OS)

For [the Ringdown GUI plan](../ports/ringdown/design_docs/2026-12-08_gui_plan.md#qualification)
R4 to R7. Build from `ports/ringdown`: `cargo build --release -p ringdown-desktop`.

- **Window:** `target/release/ringdown --settings /tmp/rd.json`. **Done when:**
  the window shows the route strip and the Play, Patterns, Inputs and
  Connection tabs, and Connection lists the machine's MIDI ports.
- **Pad bytes:** pick a virtual MIDI output (IAC on the Mac, a `snd-virmidi`
  or loopback port on Linux) under Connection, MIDI ports; bind Effect Next to
  CC 67 with release 0 on Inputs; click its pad. **Done when:** an
  independent receiver records `B0 43 7F` then `B0 43 00`, and nothing at
  startup or on choosing the port.
- **Audition:** Patterns, Basic drums, Audition. **Done when:** the pattern
  plays once on the default output, four bars long.
- **Pattern on the guitar:** mount the guitar's USB disk, Patterns, Send to
  guitar. **Done when:** the new `NN-backbeat.mid` is listed as written by
  Ringdown, the factory files are unchanged and locked, and the pattern plays
  from the guitar's Beats menu (first bar once, then four repeating). The
  Patterns screen asks you to eject the volume before unplugging; eject it
  from the system afterwards.
- **A fill on the guitar:** in Patterns choose Repeat to 4, show bar 4, add
  snare hits near its end, then Send. **Done when:** the kit panel shows one
  bar at a time and fits the window, and the guitar plays the fill in every
  fourth bar only, looping without a gap.
- **The MIDI mod in a DAW:** write a file with `pattern-export`'s
  `export_pattern` example and open it. **Done when:** the DAW shows the right
  tempo, meter and bar count, and the drums land on their General MIDI notes.
- **Hidden files on the volume:** after a Send, list `/Drums` with hidden
  files shown (`ls -la`, or Explorer with hidden items on). Look for `._*`
  files (macOS writes them on FAT volumes) and `.ringdown-*.tmp` files (left
  only by a failed send; Ringdown never deletes anything there). **Done
  when:** the guitar's Beats list shows none of them; otherwise note which it
  shows. Ringdown's own file list never shows them.

The app link is a research build (R6). Build it separately from
`ports/ringdown`: `cargo build --release -p ringdown-desktop --features
hyvibe-rpc`. Close the vendor app first: it serves one client at a time and
replaces the whole tone profile when it connects. Snapshot (Tones) before
anything else, and keep the file.

- **Tabs:** start the research build. **Done when:** a Tones tab sits between
  Play and Patterns, Play shows nine Tone Slot pads and Metronome Start and
  Stop beside the eleven pedal pads, and the default build (above) still shows
  neither.
- **Status read:** Connection, App, Connect. **Done when:** the App lamp goes
  Connecting then Ready, the strip shows the battery, and Connection shows
  `Guitar:` with the model, serial and both firmware versions matching the
  guitar's own settings screen. Note the line in the result.
- **One slot switch:** with the guitar on a slot other than 3, click the Tone
  Slot 3 pad. **Done when:** the guitar's panel moves to slot 3 and the pad
  reads `Parsed by guitar`. Mark it confirmed under Evidence; the evidence row
  names this guitar, not `unknown`.
- **One metronome change:** Play, Setups…, add a setup with tempo 96 and
  3 beats per bar, Save, Load. **Done when:** the guitar's metronome reads
  96 BPM and 3 beats, and the notice reports the metronome part applied (the
  beat unit is not sent). Then Metronome Start and Stop pads start and stop
  the click.
- **Apply (optional, after a Snapshot):** Tones, an empty-looking slot, Start
  a tone, + Pitch, Shift −12, Apply. **Done when:** that slot plays an octave
  down and shows Sent. Restore then puts the snapshot back slot by slot, each
  slot naming its result. Reconnecting the vendor app afterwards restores its
  own profile.
- **Holding both links:** with the pedal output (BLE) Ready and Hold both
  links chosen, connect the app link. **Done when:** both stay Ready for a
  minute of pad use, or the pedal drops and Connection suggests One link at a
  time (it must not switch by itself). Record which. This is the plan's bench
  check; it decides the default policy.
- **Release:** Connection, App, Release. **Done when:** the lamp reads Off and
  the vendor app can connect at once.
- **Quit with the link Ready:** connect the app link, wait for Ready, then
  close the Ringdown window. **Done when:** Ringdown exits within about two
  seconds and the vendor app connects at once afterwards. If it cannot,
  note it: the release on quit did not reach the guitar.

Woodshed's seams with the Guitar section (R7), in the default Woodshed build
(`cargo run --release -p woodshed-genet`). Woodshed carries no app link, so
setups report their parts skipped there and loops come over USB.

- **Guitar loop into Hocket:** record a loop on the guitar, mount its USB
  disk, Guitar, `Fetch latest guitar loop`. **Done when:** the line under
  `Guitar loop` names the newest `/Loops` file's tempo, meter and bars as the
  guitar shows them, no copy is left in the `loops` folder beside Ringdown's
  `settings.json`, the volume's `Loops` folder is unchanged, and the take's
  length in seconds equals bars × beats × 60 ÷ BPM to within a few
  milliseconds. Note the line.
- **Card setup link:** add a setup under Play, Setups…; in Rehearsal select a
  Card, `Use` that setup, then `Load on guitar`. **Done when:** the Card shows
  the load's result (each part skipped, no app link) and nothing reaches the
  guitar. Delete the setup: the Card then reads `Setup … is missing`, with no
  error.
- **Host-targeted press:** Guitar, Inputs: give Loop Play Stop a MIDI
  controller (Learn MIDI on a footswitch or pad), set its Target to Host, arm
  inputs; load a Set in the Looper. **Done when:** a press starts and the next
  pauses the Looper's backing, nothing is sent to the guitar for it, and
  choosing Rewind for it under Settings, Looper makes the next press rewind.

## 6. Woodshed takes open in Hocket (Mac first, any OS)

In Woodshed, record takes on two Cards of a Set in the Looper, clear one, then
Looper, `Export to Hocket…` and save a `.hock`. Open it in `hocket-genet`.
**Done when:** the file opens with no missing-media notice, each recorded Card
is a track named after its Card label, the cleared Card's track has no active
layer, and the active layers play together. Reopen Woodshed: the remaining
take still plays from its Card, and `Purge unused takes` (after confirming)
drops the cleared one.

# Hocket

Hocket is a cross-platform loop recorder for building a session one turn at a
time. Collaboration is passing the mic around a circle: people add parts
asynchronously rather than jamming across a network. It is a phrase sampler,
not a DAW: a session is a small set of mono tracks, recording appends a
layer, and layers mute independently.

Hocket is hosted under Woodshed's `ports/hocket` directory but remains a
separately versioned, tested, and released nested workspace. Its reusable
model, project, recorder-controller and Cambium-view libraries live under root
`crates/`; the standalone host supplies devices, identity, workers and window
services. The [recorder extraction plan](design_docs/archive_docs/2026-11-03/2026-07-08_genet_host_refactor_plan.md#embeddable-recorder-follow-through-2026-10-13)
records the current embedding boundary and its scoped acceptance.

## Status (2026-08-12)

Pre-alpha. The desktop app works for local solo looping; the pass-the-mic
side is deliberately local until the hand-off UI and a carrier exist.

- Working desktop host (Genet/winit, Windows-first): record, playback,
  per-track mute/solo, tempo, click, master-clock capture, history-backed
  track creation, native Open/Save, per-launch audio device selection, real
  cached waveforms, configurable meter ballistics.
- Open project format: a `.hock` file is an ordinary zip of `manifest.cbor`
  plus one `media/<hash>.wv` per captured phrase (lossless WavPack via the
  sibling [wavicle](../../crates/wavicle) codec, switched
  from WAV 2026-07-18). It opens in any zip tool without Hocket.
- Loop-first WAV mix export through the project worker, including explicit
  musical-bar export for unequal loops.
- Windows auto-update proven end to end (signed feed; an installed 0.1.0
  updated itself to 0.2.0; a tampered artifact was refused). Update policy is
  a persisted device setting.
- Engine-side hand-off groundwork: a signed, recipient-addressed envelope
  with durable-sender attestation and same-root branch acceptance. The host
  cannot send, receive, review, or accept one yet, and envelope bytes are not
  encrypted. Durable identity works on Windows (DPAPI-sealed); other
  platforms report identity unavailable.

Current plans live in [design_docs/](design_docs/DOC_README.md): the hand-off
UI over a file carrier (2026-07-18 plan, scoped, not started), then the
macOS/Linux auto-update legs.

## Use

Two profiles ship: looper-pedal (default: four tracks, layered overdub) and
Deeler (ten tracks, one selected layer per track). Track counts and capture
settings are session settings, not fixed limits.

```sh
cargo run -p hocket-genet      # desktop app
cargo run -p hocket-headless -- --run # manual microphone/output demo
../../scripts/validate-workspace.sh lockfile hocket
../../scripts/validate-workspace.sh test hocket
```

The committed manifests and lockfile resolve the family from Git; no sibling
Genet checkout is required. Optional local Cargo overrides are development
plumbing and are excluded from the clean-checkout validation commands above.
The local validation command runs model, portable project/media, shared
recorder/controller and view, engine,
desktop-host unit tests, and device-free manual CLI tests;
ignored device/custody receipts and the manual headless demo are separate
acceptance lanes.

The headless demo opens real default audio devices for about twelve seconds.
Use headphones or turn the speakers down to avoid feedback. It requires
explicit `--run`; `--help` and an invocation without arguments only describe
the demonstration. Missing hardware, engine errors or capture that never
completes produce a nonzero exit. A successful run reports completed capture
and queued replay, while audibility and musical timing still need a person's
review. It is a manual demonstration, not an automated hardware acceptance gate.

Release cutting is documented in `design_docs/RELEASING.md`. Hocket's tags use
`hocket-v*`; its signed updater manifest must stay on a Hocket-only URL because
the shared repository has one global latest release.

## Separate stems

Arm a track and choose **Separate stems** to split its newest layer. Hocket runs BS-RoFormer on the CPU. While it runs, the command shows progress and lets you cancel. Each result becomes a track with one layer at the model’s sample rate. The source stays in the project, muted.

During live playback, the stems take over together at the next bar, at the position the source loop has reached. If the source has not started playing, the stems start at the beginning. Separation quality depends on the checkpoint. WAV mix export currently requires all audible layers to share a sample rate.

Put `stems.json` beside Hocket’s update settings, or set `HOCKET_STEMS_SETTINGS` to its location. Point it at your checkpoint and matching YAML. Relative paths resolve from the settings file’s directory.

```json
{
  "checkpoint": "models/model.ckpt",
  "config": "models/config.yaml",
  "precision": "full"
}
```

Precision defaults to `full` and also accepts `half`.

## License

MPL-2.0 (see [`LICENSE`](LICENSE)). Provenance is recorded in
[`LICENSES.md`](LICENSES.md); Hocket vendors no third-party source.

---

*This README was generated by AI and will be edited by the author upon
release.*

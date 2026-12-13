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

## Status (2026-12-13)

The standalone desktop recorder supports local recording, overdubs,
mute/solo, waveforms, meters, a click, history, kit patterns and WAV mix
export. Device selection, monitoring, hot-plug recovery and latency still
need [physical checks](design_docs/2026-11-03_hocket_frontier_plan.md).

- **Projects.** A `.hock` is a ZIP containing `manifest.cbor` and lossless
  `media/<hash>.wv` phrases encoded by [Wavicle](../../crates/wavicle/README.md).
  A missing or unreadable recording opens silent. Keep the original project:
  standalone Save refuses a project that still references unavailable media.
- **From Woodshed.** The Looper uses the same project model. Exporting
  writes a copy with a track for each recorded Card and a separate track for
  any guitar loops. Continued edits in Hocket do not update the Set.
  [Export and reopen](../../design_docs/2026-12-08_hosted_hocket_plan.md)
  have software coverage; listening in the standalone app is still owed.
- **Pass the mic.** Exchange contact tokens, write a signed file for the
  recipient, and review the incoming project before accepting it. A shared
  history can retain both branches and select the incoming head. The file
  is **not encrypted**. Use a private channel for private recordings. The
  native check used a self-addressed file; two-peer delivery, a network
  carrier and merging divergent edits remain open.
- **Updates.** There is currently no in-app updater. The old Windows update
  demonstration used transports since removed. See [Releasing](design_docs/RELEASING.md).

[Plans and evidence](design_docs/DOC_README.md)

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

The manifests resolve family dependencies from Git. Locks are untracked;
restore the recorded set for the validation script (see [root build notes](../../README.md#use)).
A sibling Genet checkout is optional. Optional local Cargo overrides are development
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

[Releasing](design_docs/RELEASING.md) covers the `hocket-v*` tags and
installer tooling.

## Separate stems

Arm a track and choose **Separate stems** to split its newest layer. Hocket runs BS-RoFormer on the CPU. While it runs, the command shows progress and lets you cancel. Each result becomes a track with one layer at the model’s sample rate. The source stays in the project, muted.

During live playback, the stems take over together at the next bar, at the position the source loop has reached. If the source has not started playing, the stems start at the beginning. The [offline checks](../../design_docs/2026-12-04_hocket_stems_plan.md) used a tiny CPU checkpoint. Full-model listening quality is unverified. WAV mix export currently requires all audible layers to share a sample rate.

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

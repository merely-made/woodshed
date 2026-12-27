# Hocket

Hocket is an experimental asynchronous loop recorder for building a musical
session one turn at a time: a phrase sampler rather than a DAW, where a session
holds a small set of mono tracks, recording appends a layer, and collaboration
works by passing a project file around rather than jamming live over a network.

Hocket lives under Woodshed's `ports/hocket` directory as an independently
versioned and tested Cargo workspace (`hocket-genet` and `hocket-headless`).
Woodshed's Looper shares the model, `.hock` archive codec, recorder and
Cambium views in the root `crates/` directory. The shared
[`hocket-engine`](../../crates/hocket-engine) can own the standalone audio
stream or play loops on a host's stream and record from its microphone
feed. The Looper keeps its own playback.

The **Hocket** panel in Woodshed opens independent projects. Both desktops
use [`hocket-host`](../../crates/hocket-host) for the project library, file
copies, drum kits and mix export. Stems and hand-offs remain in standalone
Hocket.

[`hocket-app`](../../crates/hocket-app) supplies the project, library, recorder
and sharing controls in the standalone window and in other hosts. The desktop
connects it to the audio devices, dialogs, clipboard, identity and workers.
A worker prepares and writes hand-offs. The desktop asks Djinn to sign them.
Custom styles should target `.hocket-app`, `.hocket-top`,
`.hocket-rail` and the other prefixed classes.

## Mounting Hocket in Cambium

Register the [recorder descriptor](../../crates/hocket-app/src/surface_api.rs)
and install `surface_api::stylesheet()` once. Give each panel its own
`RecorderMount` and borrow the host's audio graph.

```rust
use hocket_app::surface_api::{self, Handle};
use hocket_engine::EngineAudio;

let handle = Handle::new(app, EngineAudio::borrowed(&graph));
let host = handle.host();
let mut panel = surface_api::session(dom, handle);
```

Inside `graph.service_with`, call `host.service_audio(|audio, _| audio.tick(health))`.
Call `host.tick(now_ms, delta_seconds)` on the UI thread even when the graph
is down, then poll the panel. Dispatch each request from `host.drain_requests()`
and return its reply through `host.apply(reply)`. Poll again after replies.

For a host that opens the microphone on Record, set
`app.recorder.set_input_on_demand(true)` before mounting. Use
`host.service_audio` to read `recorder.input_request()` and later call
`audio.resolve_input(recorder, token, result)` with that request's token.
The [offline test](crates/hocket-genet/src/embedded_tests.rs) shows the full
sequence with a synthetic input.

Use `host.request_close()` before removing the panel. If it returns false,
keep the panel open for the prompt and check `host.may_close()` after each
action or reply.

## Status

Desktop prototype; active plans and physical-device checks live in
[`design_docs/DOC_README.md`](design_docs/DOC_README.md) and
[`design_docs/2026-11-03_hocket_frontier_plan.md`](design_docs/2026-11-03_hocket_frontier_plan.md).

- **Desktop recorder:** supports local recording, overdubs, mute/solo,
  waveforms, meters, click, undo history, drum kit patterns, and WAV mix
  export, with looper-pedal (4-track layered) and Deeler (10-track single-layer)
  session profiles.
- **Projects** live in the persona’s `music` mere when it offers audio storage.
  Open and Save use `.hock` files when audio storage is unavailable. Set
  `HOCKET_PROJECTS=files` to always use files in standalone Hocket.
- **File copies and Woodshed export:** `.hock` files are ZIP archives containing
  `manifest.cbor` and lossless [`wavicle`](../../crates/wavicle/README.md)
  `media/<hash>.wv` audio. Woodshed's **Export to Hocket...** writes an
  independent `.hock` copy of recorded Card and guitar-loop tracks.
  If audio is missing or damaged when you open a project, Hocket keeps
  those layers silent and lets you save edits. A new copy warns about
  omitted audio. If another recording goes missing, Hocket refuses to save.
- **Pass the mic:** exchanges contact tokens and writes signed handoff files
  with branch retention and review before adoption. Handoff files are signed
  for attribution and **unencrypted**; use a private channel for private audio.
- **Stem separation:** **Separate stems** runs BS-RoFormer on CPU against a
  track's newest layer, queuing stem tracks to take over on the next bar while
  muting the source layer. Configure checkpoint paths via `stems.json` or
  `HOCKET_STEMS_SETTINGS`:

  ```json
  {
    "checkpoint": "models/model.ckpt",
    "config": "models/config.yaml",
    "precision": "full"
  }
  ```

## Build and run

Run from `ports/hocket` (`Cargo.lock` is untracked; restore recorded locks from
the repository root with `house resolved show <commit> --write` before running
`validate-workspace.sh`):

```sh
cargo run -p hocket-genet               # desktop recorder window
cargo run -p hocket-headless -- --run   # 12-second default-device mic/output demo (use headphones)
../../scripts/validate-workspace.sh test hocket
```

Release tagging (`hocket-v*`) and packaging notes live in
[`design_docs/RELEASING.md`](design_docs/RELEASING.md).

## License

MPL-2.0 ([`LICENSE`](LICENSE); provenance in [`LICENSES.md`](LICENSES.md)).

---

*This readme is periodically refreshed with an automated workflow. I edit as needed but take it with a grain of salt!*

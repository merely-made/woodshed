# Redshank

Redshank is an experimental offline-first audio listening and timed-annotation
application hosted as an independent Cargo workspace under Woodshed's
`ports/redshank`.

## Packages

| Path | Package | Role |
| --- | --- | --- |
| `desktop/` | `redshank-desktop` | Native desktop app over `cambium-desktop`: local/HTTP(S) playback, subscriptions, offline cache, text and microphone notes |
| `web/` | `redshank-web` | Browser surface demo over `cambium-web` using an in-memory fixture (UI state only; no audio clock or network fetch) |
| `surfaces/` | `redshank-surfaces` | Cambium views (Player/Capture dock, Listen, Library, Notes, Overview feed projections, Settings) and Tinct stylesheets |
| `playback/` | `redshank-playback` | Symphonia MP3/AAC decoder worker, Firewheel/CPAL output, and 256 KiB HTTP byte-range reader |
| `feed/` | `redshank-feed` | Host-neutral projection from Errand's RSS/Atom parser into GUID-stable episodes, chapters, and transcripts |
| `cache/` | `redshank-cache` | Content-addressed enclosure downloads, representation digests, and disk-budget enforcement |
| `storage/` | `redshank-storage` | Local generational JSON store with atomic rename publication and fallback recovery |
| `records/` | `listening-records` | The `listening` domain: what is shared between devices, what stays on each, and how changes combine |
| `model/` | `redshank-model` | Portable library, queue, progress, representation receipts, text/voice notes, and ontology export |

## Status

Desktop prototype; open items (background feed scheduling, automatic cache
eviction, real-episode drift checks, and Turnstone host qualification) are
tracked in [`../../design_docs/2026-11-03_listening_annotation_port_plan.md`](../../design_docs/2026-11-03_listening_annotation_port_plan.md)
and [`../../design_docs/2026-11-03_redshank_gui_implementation_plan.md`](../../design_docs/2026-11-03_redshank_gui_implementation_plan.md).

The library, notes and voice audio live in the persona's `listening` mere,
through Djinn or on their own when it isn't running. Files from earlier versions
stay on disk and are not read.

## Build and run

Run from `ports/redshank`:

```sh
cargo run -p redshank-desktop
cargo test -p redshank-model -p redshank-storage
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Format packages individually (`cargo fmt -p <pkg>`) rather than `cargo fmt --all`,
because `audio-primitives` is a path dependency into the Woodshed root workspace
and `--all` traverses across the workspace boundary.

## Guides

- [Desktop controls, caching, and annotations](docs/desktop_and_annotations.md):
  keyboard shortcuts, voice notes, offline downloads, WebVTT realignment,
  scenario drivers, and `REDSHANK_ONTOLOGY_DIR`.
- [Browser fixture host](web/README.md) and [Scenario harness](scenarios/README.md).

## License

MPL-2.0.

---

*This readme is periodically refreshed with an automated workflow. I edit as needed but take it with a grain of salt!*

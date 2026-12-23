# redshank-web

Redshank in a browser. `redshank_surfaces::surface` mounted over
`cambium-genet-web-host`, with `redshank_surfaces::sheet()` as its sheet —
the same view function and the same stylesheet the sovereign desktop draws,
rendered by the same Cambium, genet-layout, and netrender onto a canvas
instead of a window. Nothing about the interface is reimplemented here.

## What this host does

It seeds a built-in fixture (one feed, six episodes, one local item paused at
1:24 of 2:01 with two text notes and one voice note, a queue of three, three
listening sessions) and drains `CompactCommand` in `after_dispatch`. Every
command that is pure state is applied:

| applied | how |
|---|---|
| `SelectTab`, `SelectScene`, `SelectPlace`, `SetLayout`, `SetNotesFilter` | direct |
| `UpdateSettings` | settings, plus seed/mode scope class and skip intervals |
| `Enqueue`, `Dequeue`, `MoveQueue` | the in-memory queue |
| `Seek`, `SkipBackward`, `SkipForward` | `position_ms`, clamped to duration |
| `SetRate`, `SetVolume` | compact fields and settings |
| `Play`, `Pause`, `Replay` | `TransportState` only — see below |
| `BeginTextNote`, `CancelTextNote`, `SaveTextNote`, `SaveSpanNote`, `BeginEditNote`, `EditNote`, `DeleteNote` | in-memory `NoteSummary` list and seek-track markers |
| `SelectItem`, `PinItem`, `OpenNoteApproximately` | change the fixture selection, pin or approximate position |
| `BeginVoiceNote`, `FinishVoiceNote`, `CancelVoiceNote` | shows and clears the recording row |

`Layout` is set from the frame hook's `ctx.logical_size` with the desktop's
rule: `Rail` when `width >= 700 && width > height * 1.15 && width < 1100`,
otherwise `Dock`. The page URL's `?seed=brand&mode=light` query picks the
opening seed and mode (`seed=brand|wetland`, `mode=dark|light|hc-dark|hc-light`).

## What this host does not do

This Redshank host lacks an audio backend, durable storage, a microphone
adapter and a network fetcher. Those commands are refused with
`state.notice = "Not available in the browser host yet: <command>"`:
`OpenLocalFile`, `CacheItem`, `RemoveCachedItem`, `RemoveLibraryItem`,
`RetryItem`, `Subscribe`, `RefreshSubscription`, `SaveTranscript`,
`OpenNote`, `PlaySpan`, `RealignNote`, `OpenAlignedNote`, `ExportNoteClip`,
`ExportAnnotations`, and voice-note audition
(`OpenVoiceNote` / `PlayVoiceNote` / `StopVoiceNote`).

Three further honesties, because a half-truth in a demo is worse than a gap:

- **There is no clock.** `Play` sets `TransportState::Playing` and posts a
  notice that the position does not advance. Only a command moves the
  playhead.
- **`FinishVoiceNote` saves nothing.** The recording row exists so the design
  can be read at that state; finishing clears it and says why.
- **Nothing persists.** A saved text note lives until the tab reloads, and
  says so in its notice.

## Building it

From `ports/redshank` with the Wasm target installed:

```bash
cargo build -p redshank-web --target wasm32-unknown-unknown --release
```

Then run bindgen against the workspace target directory:

```bash
wasm-bindgen --target web --no-typescript --out-dir web/www/pkg \
    "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/redshank_web.wasm"
```

The crate pins `wasm-bindgen = "=0.2.129"`, matching the current
`cambium-genet-web-host`. Use `wasm-bindgen-cli` 0.2.129 when producing the
page glue. A typed wasm32 check qualifies compilation; it does not qualify
bindgen output or a headed browser render.

Serve the page over HTTP — a module script will not load from `file:`, and
WebGPU wants a secure context, which `localhost` is:

```bash
cd web/www
python -m http.server 8080
```

Open `http://localhost:8080/`. Needs a WebGPU browser (Chrome/Edge, Safari 26,
recent Firefox). `www/pkg/` is build output and is not committed.

## Workspace wiring

As of 2026-12-13, `ports/redshank/web/Cargo.toml` takes `cambium`,
`cambium-rootstock` and `cambium-web` from Graphshell main. The crate
uses the host's Rust name `cambium_genet_web_host`. The UI and sheet
come from `redshank-surfaces`. Woodshed's browser playback work did not
add a decoder or output backend to this target.

## Receipt

2026-09-14: `cargo build --target wasm32-unknown-unknown --release` finished
clean against `redshank-surfaces` mid-lane (10.9 MiB module); `wasm-bindgen
--target web --no-typescript` produced `www/pkg/redshank_web.js` exporting
`start` plus `redshank_web_bg.wasm`; `python -m http.server` served the page,
the module, and the wasm (`application/wasm`) at 200. A headed render receipt
in a WebGPU browser at phone and wide widths is Lane R's, not taken here.

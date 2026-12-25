# Genet host and platform acceptance

Historical source: [Genet host: one codebase for desktop + web (mobile downstream)](archive_docs/2026-11-03/2026-07-04_genet_host_cross_platform_plan.md).

**Status (2026-12-13):** shared desktop and browser Stage with playback,
deployed at [mer3ly.net/woodshed](https://mer3ly.net/woodshed/). Desktop
release qualification and browser input devices, storage and accessibility
remain open.

## Scope and findings

Desktop migration and S5 parity cut are complete. The hosted page loads
the app into a WebGPU canvas. The website's startup message and capability
fallback belong to the page, not to the practice model.

## Work and done conditions
- Desktop: address ancestor clipping/occlusion, shell construction and geometry together, responsive scroll/selector reachability and cross-platform runs. Done when measured layouts preserve usable board, scrolling reaches controls and graph paint aligns with hit targets, supplemented by presented native captures (580–605, 690–705).
- Web: verify resize, keyboard, text editing, gesture-started output and
  repaint under playback in a real browser. Supply durable storage, audio
  input for tuner and recording, available MIDI and browser accessibility.
  Done when a saved practice reopens, permitted devices work and unavailable
  capabilities remain explicit. PWA and license packaging are separate.

- Release and platform: platform archive and extracted launch with source-bound evidence; native manual assistive technology and audio quality are independent (708–737).

## Deferred
Mobile shell is downstream of web deployment, not scheduled by this plan. Shared renderer defects belong to Genet, while app shell sizing stays Woodshed-owned. Touch panning, inertia, painted/draggable overlay scrollbars, non-passive cursor-synced web wheel routing, and keyboard container scrolling are owned by Cambium in `cambium/design_docs/cambium_docs/implementation_strategy/2026-12-23_touch_and_scroll_stack_plan.md`.


## Findings and progress

### Shared UI, 2026-12-13

`crates/woodshed-web/src/lib.rs` and `crates/woodshed-genet/src/main.rs`
use `woodshed_views::stage::stage_root`. The web work moved custom-leaf
synchronization, bundled font bytes, focused text and key policy into
`woodshed-views` (`leaf_sync`, `fonts`, `text_fields`, `host_keys`).
Changes to Related, including the note clock, belong there and in
`woodshed-core`, not in a second web interface. A deployed bundle needs a
rebuild to show later source changes.

The tab maps CSS generic families to bundled faces, including IBM Plex
Sans; desktop resolves system families. Do not equate that web substitution
with fixing the Windows graph-label test in `woodshed-genet/src/fonts.rs`.
The fixed-size assertion also fails on a build predating Card setup links.

### Website and app builds, 2026-12-13

`mer3ly.net/apps.toml` selects `woodshed-20261212-4bbdd603c`, before
the default note clock (`4dd51c7f`). The Chrome checks recorded in
`merelyllc.com/docs/2026-08-16_browser_delivery_plan.md` cover Stage,
search, staging, previews, metronome, Rehearsal and backing output.
That record also reports missing play triangles on Hear catalog and Run.
Check the glyphs against the bundled fonts without a system fallback;
done when the controls render legibly and retain accessible names.
The company site shows a credited Stage screenshot, not another host.

### Browser output runs the desktop backend (2026-12-12)

- `woodshed-playback` holds the audio backend that was `woodshed-genet/src/audio.rs`, plus the request handling both hosts share (`requests.rs`). Recording and stored takes stay in `woodshed-genet`, which owns that custody; `realize_request` hands those requests back.
- CPAL's Web Audio host carries the same Firewheel graph. `OutputRuntime` renders on the page's own thread, two blocks ahead, so a slow repaint can outrun it. Blocks are 4096 frames in a tab (`OUTPUT_BLOCK_FRAMES`). An AudioWorklet would remove that coupling, but CPAL's needs shared memory, which needs cross-origin isolation headers GitHub Pages does not send.
- A tab has no worker threads: preview voicing renders inline and the idle heartbeat does nothing (`preview.rs`, `heartbeat.rs`). `web-time` supplies `Instant`.
- The output opens on the first gesture the browser accepts (`woodshed-web/src/audio.rs`); requests made before that wait in the queue.
- CPAL's Web Audio host has no input, so the tuner, recording and calibration report that the microphone is unavailable.
- `fonts_shape_remeasure_and_keep_authored_precedence_with_fixed_overlay_geometry` fails at `ca4881c0`, before the browser work, and still does.

### Dependency relock: crates still locked at several versions (2026-11-12)

Finding, 2026-11-12. The root `Cargo.lock` was relocked onto Mere f4aef3e68's successor (mere 52d740f8) with one scoped `cargo update` naming every package held from a family repository (mere, graphshell, dramatis, eidetic, murm, genet, wgpu-graft, distillery, inker, armillary, emblem, netrender, seiche, wavicle, wgpu-cue, firewheel); every one ends at a single commit. After it, 72 crates are locked at more than one version. Three are listed here with the packages that hold each version: the family-held `getrandom` 0.3 first (pandect, personae, sporran, woodshed-web), then `windows-sys` and `libloading`, which the relock moved edges between.

The lock builds (`cargo check --locked --all-targets` on the workspace and on `validation/relationship-recipe`, Windows, including wgpu-hal's dx12 path) and passes the prek hooks (`cargo clippy --locked --all-targets`), so none of these is a conflict under D137. They are duplicates to clear when their holders move to a common version; nothing here blocks.

- **getrandom**: `0.2.17` (rand_core, redox_users); `0.3.4` (ahash, pandect, personae, rand_core, sporran, woodshed-web); `0.4.3` (crypto-common, inker, jobserver, personae, rand, tempfile, uuid, uuid-rng-internal, woodshed-genet, woodshed-web)
- **windows-sys**: `0.45.0` (jni); `0.48.0` (dirs-sys); `0.52.0` (android-build, winit); `0.59.0` (cap-fs-ext, cap-primitives, fs-set-times, io-extras, rustix, winx); `0.61.2` (async-io, async-signal, bevy_platform, cambium-desktop, dbus, dlopen2, errno, light-file-dialog, mio, polling, rfd, rustix, socket2, stacker, tempfile, tokio, uds_windows, wasmtime, wasmtime-internal-cache, wasmtime-internal-fiber, wasmtime-internal-jit-icache-coherence, wasmtime-wasi, winapi-util, zbus)
- **libloading**: `0.7.4` (dlib, jni); `0.8.9` (ash, khronos-egl, wgpu-hal, x11rb)

69 more crates are locked at several versions; the full list with holders is in `Code/testing/engine-split/p4/woodshed_duplicates_2026-11-12.md`.

## Closure carry-forward check (2026-11-03)

Completed Cambium desktop-host migration does not close desktop matrix, accessibility, narrow layout, web or mobile gates. Preservation D1 supersedes the historical settings split; do not reinstate singleton paths or plaintext migration from that historical record. Original Closure carry-forward.

## Prototype web and mobile intent

Browser/mobile reach and accessible custom widgets remain product interests; keep audio I/O, OPFS/storage, time/scheduling, available Web MIDI and browser accessibility seams explicit. Touch-screen reorder and screen-reader behavior require their own acceptance. The October 11 web ruling called for explicit local builds. The current host is mer3ly.net; historical GitHub deployment, Iced/Xilem and output-only tuner restrictions do not become present mandates. Reconcile earlier store/installer ideas with the current release owner. Original 2026-11-03 prototype carry.

## Platform boundary

A reachable page, JavaScript module and Wasm binary establish delivery. They do not establish a rendered frame, audible audio or a usable keyboard or screen-reader path.

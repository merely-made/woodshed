# Hocket as a panel in any host

**Date:** 2026-12-24
**Closed 2026-12-27.** All eight implementation steps landed. Standalone
Hocket, the Woodshed panel and the Turnstone pane use the same app.
[Hands-on checks](../../2026-12-07_hands_on_checks.md#2-windows-and-linux-two-audible-surfaces-on-one-stream)
remain open for devices and live services.
Mark ruled on [what the panel opens](#ruling) on 2026-12-24.
**Parents:** [Hosted Hocket](../../2026-12-08_hosted_hocket_plan.md) (take ownership),
[Hosted audio](../../2026-12-04_audio_host_mounts_plan.md) (one runtime, many mounts).

## Goal

One Hocket, shown three ways: in its own window, as a panel in Woodshed, and as
a pane in Turnstone. All three run the same state and views. The host lends
audio, storage, identity and dialogs. Closing the panel leaves the host's sound
alone.

## Where the code stands

| Part | State |
|---|---|
| Model, project format, recorder transitions | Shared in root `crates/`, with no device or window code. |
| Recorder view | Shared. `hocket_views::surface` takes any host state type, and `examples/two_mounts.rs` runs two recorders in one window on synthetic audio. |
| Audio slot | Shared in `crates/hocket-engine`. The owner services the graph. Hocket can play on an output-only host and record from the host's microphone feed. |
| Application | [`hocket-app`](../../../crates/hocket-app/) owns the portable state, views and host requests. Both desktops use [`hocket-host`](../../../crates/hocket-host/) for native project work. |
| Embedding descriptor | [`hocket.recorder`](../../../crates/hocket-app/src/surface_api.rs) opens without a source. Hosts lend audio and choose project services. |
| A host that takes such a surface | Turnstone does: `src/contributed_surface.rs` admits retained sessions, paints their leaves, and handles focus and accessibility. Redshank's dock is a live example. |

Woodshed’s Looper uses Hocket’s recorder view over its own Set and playback.
The separate Hocket panel opens recording projects.

Woodshed opens its output graph with zero inputs. Hocket uses the graph
reader when an input exists and skips it otherwise. Hocket's clock stays
independent. Its tick runs between the owner's health check and graph update
so that a loop due on the bar line starts in the next block.

## Which contract

Graphshell's [hosting contract](https://github.com/merely-made/graphshell/blob/main/design_docs/graphshell_docs/technical_architecture/2026-12-06_hosting_contract.md)
(2026-12-06) names two ways for one app to appear in another. Its WIT file is still in
Graphshell: `crates/graphshell-endpoint/wit/world.wit`.

- **Tree mounting:** in process. The guest is a retained Cambium session or
  view. Mark ruled this the default for Cambium apps on 2026-10-07 (AC1 in
  Cambium's app composition brief).
- **Projection mounting:** across a carrier. The guest sends scenes and
  resources and receives intents. WIT is one carrier for it.

The WIT file has no audio, microphone or clock interface. `block-guest` is a
request and response adapter for document blocks. `projection-session` can
carry a picture of the lanes and return "record" or "mute" as intents. So:

- **The instrument embeds by tree mounting.** It needs the host's audio graph.
- **A remote view can come later by projection mounting.** Hocket would run in
  its own process with its own audio and offer an endpoint. That reaches hosts
  that cannot link Rust, other machines and web pages. The contract's rule that
  truth stays home suits it: recordings never cross.

The line is therefore who owns the audio, rather than native against web. A
native host in another process uses the projection too. A Hocket compiled to a
WIT component could not record or play until someone designs an audio interface,
and this plan does not propose one.

The contract still leaves open whether tree mounting is a fast path of
projection mounting. This plan works either way.

## Shape

```
crates/hocket-model, -project, -recorder, -views    unchanged roles
crates/hocket-engine     moved from ports/hocket; graph, plus the RecorderAudio adapter
crates/hocket-app        new: whole-app state and views; no device, dialog, thread or window
crates/hocket-host       native project worker, recordings library and dialogs
ports/hocket/crates/hocket-genet    thin host: window, workers, dialogs, updater, themes, devices
```

`hocket-app` never calls the host. It queues requests, and the host drains
them and sends replies back, as Woodshed does with `ui.audio_requests` and
Redshank with `CompactDock`.

| Moves to `hocket-app` | Stays with each host |
|---|---|
| project status, save, open and discard prompts | file dialogs, `.hock` file I/O |
| project list and other-device notices | the `music` store connection and its worker |
| pack, stem, mix-export and hand-off state and views | worker threads, the stem model, signing |
| copy and paste of loop audio as bytes | the system clipboard |
| requests to close, with the unsaved-work answer | the window, updater, theme editor, device pickers |

Each host states which services it offers. A control whose service is missing
is left out, so a host can start with a recorder and a project list.

## Steps

### 1. Save a `.hock` project that has unavailable audio

**Findings and progress, 2026-12-25.** The file worker used the strict
`ProjectStore::save` even for projects that opened with silent layers.
[ProjectCommand::Save](../../../crates/hocket-host/src/project_io.rs)
now carries the recorder's set of missing and unreadable recordings with the
save request. [ProjectStore::save_with_unavailable](../../../crates/hocket-project/src/project_store.rs)
passes it to `plan_save`. New copies report any audio omitted from the saved
project. Saving in place keeps corrupt media available for explicit repair.

The [file round trip](../../../ports/hocket/crates/hocket-genet/src/project_correlation_tests.rs)
covers a new take alongside both kinds of unavailable audio, copying from a
file or the library, and a refused write leaving the destination unchanged.

**Done when:** a project with one missing and one corrupt layer saves, reopens
with both still listed as unavailable, and a newly lost recording still refuses
the save.

### 2. Move the engine and split servicing from ticking

**Findings and progress, 2026-12-25.** The engine, its tests and
[`EngineAudio`](../../../crates/hocket-engine/src/recorder_audio.rs) now live in the
root workspace. Standalone Hocket uses `owned(selection)`. Its poll calls
`tick` inside the owner's `service_with`. A guest uses `borrowed(host)`.
The Woodshed integration test borrows `CpalBackend::audio_host()` and calls
[`observe_audio_with`](../../../crates/woodshed-playback/src/requests.rs) with
`|health| audio.tick(health)`. This uses the same output service as a frame
without guests. The two applications keep their own clocks and playback code.

The host skips the callback when its stream stops. The adapter checks the
mount on poll as well as on tick, drops stale voices and waits for the owner
to reopen. A fresh mount reports a restart once. The recorder accounts for
any finished take before `audio_restarted()` restores its clock and layers.
A borrowed poll can fall between owner ticks, so Record and Stop drain
queued microphone samples under the previous capture state.

Playback on a zero-input graph moved forward from step 3 to exercise
Woodshed's actual output configuration. The [offline comparison](../../../crates/woodshed-playback/src/tests/hocket.rs)
runs a second copy of the same backing to check timing, recovery and the
samples left after Hocket unmounts. Native device checks remain open.

**Done when:** the existing engine and adapter tests pass from their new home;
an offline test runs Woodshed's output and Hocket on one host, a Hocket layer
starts in the first block after the bar line, and dropping Hocket leaves
Woodshed's samples identical; after a simulated device loss both sound again.

### 3. Let the host feed the microphone

**Findings and progress, 2026-12-25.** [EngineInput](../../../crates/hocket-engine/src/input.rs)
selects the graph reader or a bounded mono feed. Both run the same count-in,
capture and onset code. Standalone Hocket keeps the graph reader.

[Woodshed's adapter](../../../crates/woodshed-playback/src/hocket_input.rs) mounts
playback with `CpalBackend::mount_hocket`. For each frame, tick the guest inside
`observe_audio_with`, service the recorder, then call `service_hocket_input`.
Only Record requests the microphone. The Looper and Hocket have separate
queues on one input session. Hocket enables its queue only for an accepted
capture and returns it when the take ends or the mount closes.

A pending request carries the recorder's session, epoch and generation.
Stop, another press of Record, changing the target or clock, replacing the
project and remounting cancel it. A later tuner grant cannot reverse an
earlier denial. Rate mismatches report both rates. Overflow or a failed
stream discards an unfinished take and leaves a message.

[The engine comparison](../../../crates/hocket-engine/src/input_tests.rs) matches
9,600 samples across two bars after the same count-in.
[The Woodshed tests](../../../crates/woodshed-playback/src/input_admission/tests/hocket.rs)
exercise the Record control, permission worker, real analyzers and queue
with simulated input. The desktop panel comes in step 6. Physical microphone
and OS permission checks remain open.

**Done when:** `Engine::mount` succeeds on a host with zero inputs; a fed
capture has the exact length a graph capture has; overflow discards the take
with a message; opening the panel requests no microphone.

### 4. `hocket-app`

- Create the crate from `AppState` by the table above. Keep `ProjectScope`,
  request ids and the preservation rules exactly: they stop late replies from
  landing in the wrong project.
- Add `HocketApp::tick(&mut impl RecorderAudio, now_ms, delta)`,
  `drain_requests()`, `apply(reply)`, `request_close()` and `may_close()`.
- Move the views and make them generic over the host state, as `hocket-views`
  is. Prefix every CSS class with `hocket-`. Today's `.app`, `.top`, `.body`,
  `.rail`, `.peer` and `.chip` would restyle a host; Woodshed already has a
  `.body`.
- Take `RecorderMount` from the host instead of the constant `1`.
- Put the libraries' colors behind the existing CSS variables so a host can
  supply its own theme.

**Progress, 2026-12-26.** [HocketApp](../../../crates/hocket-app/src/lib.rs)
takes a host mount and service choices. The [request protocol](../../../crates/hocket-app/src/protocol.rs)
ties replies to one app instance, mount, project generation, session and request.
Reopening the same panel rejects old replies. Other-device notices follow
the exact open library source. Close approval covers the project revision
and its name, including edits during a save.

The [two-app test](../../../ports/hocket/crates/hocket-genet/src/embedded_tests.rs)
mounts separate projects with the same track ID in one Cambium window harness.
It clicks rendered Save controls, swaps a reply, unmounts one set of waveform
leaves and checks the computed colors on each mount. The shared app supplies
project types, preservation controls and a prefixed stylesheet.

**Done when:** `hocket-app` depends on none of `firewheel`, `rfd`,
`genet-clipboard`, `cambium-desktop` or `tabard-workshop`; two `HocketApp`s
with separate projects run in one window without sharing waveforms, replies or
styles.

### 5. Make the standalone app a thin host

**Progress, 2026-12-26.** The [desktop](../../../ports/hocket/crates/hocket-genet/src/state.rs)
hosts one `HocketApp`. Its [bridge](../../../ports/hocket/crates/hocket-genet/src/state/bridge.rs)
drains requests into dialogs, clipboard access and workers. Replies carry the
original ticket. The host keeps library connections and their merge bases
while a project is open or staged. The shared app handles project transitions
and decides whether a pending close or replacement can proceed.

For [hand-off](../../../crates/hocket-project/src/handoff.rs), a snapshot shares
immutable audio with the recorder. The worker checks hashes, copies referenced
audio and encodes the v3 signing input. The UI asks the current identity to
attest and sign. It accepts a preparation once for the live request. The
worker encodes and writes the signed file. The identity stays with the host.

The nine unchanged [scenarios](../../../ports/hocket/scenarios/) ran on an isolated
X11 display with software rendering and audio devices disabled. The appearance
runs passed at 1180×980 and 1180×700. Keep the pointer outside the window
during the smaller run. Hovering over the tracks can change the scrollbar
between captures. The project runs used native dialogs and the X clipboard
with a test signing identity.
After a fresh launch, the saved project and its history matched, and each WAV
export matched the reference byte for byte. The update scenarios used a test
transport. These runs leave live Djinn and update delivery unverified.

**Done when:** its lifecycle, correlation and appearance tests pass with no
fewer cases than before; the `.scn` scenarios run unchanged; `state.rs` holds
only host concerns.

### 6. The Woodshed panel

**Findings and progress, 2026-12-27.** The [panel](../../../crates/woodshed-views/src/stage/hocket.rs)
opens a separate project on first use, including when restoring an active
tab. Older layouts keep their tabs. Copying the practice tempo and Looper
meter records edits in an empty project. The clocks run independently and
Hocket’s click starts off.

The [desktop](../../../crates/woodshed-genet/src/hocket.rs) drops the borrowed
audio mount by default when the panel hides, keeping the project in memory.
**Keep playing when hidden** is a device setting. Hiding cancels pending microphone
permission, finishes free recording and lets a timed take reach its boundary.
Window close and persona change wait for project work and unsaved edits.
A practice reload from the same persona keeps the open recording.

Both hosts use [the native project worker](../../../crates/hocket-host/).
Woodshed supplies its practice connection’s endpoint and persona.
Both hosts check whether the resident offers audio storage before enabling
library saves. With a records-only store, a custom practice directory or
an unsaved practice session, Save writes a `.hock` file. The status says
“using .hock files” and Retry library stays available. The Looper continues
to own Set takes.

The [desktop tests](../../../crates/woodshed-genet/src/hocket/tests.rs) compare
the Woodshed click sample by sample against a second offline output after
closing Hocket. They also exchange projects through two workers. A separate
[resident test](../../../crates/woodshed-genet/src/storage/attached/tests.rs)
checks the records-only fallback and reopens a recording with its audio
under the practice persona.

The [offline panel scenario](../../../scenarios/hocket_panel_offline.scn) uses
`WOODSHED_APPEARANCE_RECEIPT=1` with an isolated, unavailable Djinn endpoint.
It checks opening, closing and reopening Hocket.

Three fresh launches on isolated Linux X11 with software rendering, a warm
graphics cache and audio devices disabled exercised the native file dialogs.
Woodshed saved a Basic drums loop. Standalone Hocket opened it, added a
fifth track and saved.
Woodshed reopened all five tracks. The two eight-second stereo WAV exports
matched byte for byte at 48 kHz. Physical playback, microphone input and
sync between two real devices still need hands-on checks.

With a cold Mesa cache, the same one-CPU X11 test on lavapipe showed a
black window before opening Hocket. Genet `487ee771` rejected the first
frame at its five-second deadline in `Qualification::check` with work
still pending. Relaunching with a warm cache passed. The subsequent
[desktop startup fix](../../2026-11-03_tabard_adoption_plan.md#first-frame-on-linux-x11)
addresses this path. Hardware GPU startup remains unverified.

Five Woodshed desktop tests also failed at the preceding commit `6b27d7b6`.
They cover font measurement, narrow settings navigation, graph scrolling,
search focus and the wide Stage tray.

- Add `WorkspacePanel::Hocket` and a `HocketApp` in `UiState`, created when the
  panel is first opened. `woodshed-views` stays free of audio drivers.
- `woodshed-genet` owns `EngineAudio::borrowed` and the workers. The panel
  offers projects, file copies, packs and mix export. Stems and hand-off come
  after the first cut.
- Hocket's project store connection moves from `hocket-genet/src/shared.rs` to
  a root crate both hosts use. Woodshed opens it for its own current persona.
- Closing Woodshed or switching persona asks `HocketApp` too. Unsaved loops
  hold the close with the same Retry, Discard and Cancel choices.
- Hocket keeps its own tempo. An empty project can copy Woodshed's tempo and
  meter with one button. Following the host's clock is separate work.
- Closing the panel stops its loops by default, with a setting to keep them
  playing.

**Done when:** offline, a click from Woodshed and a loop in the panel sound
together, and closing the panel removes only the loop; a project saved in the
panel opens in standalone Hocket, and the reverse; a persona switch with
unsaved loops waits; old workspace layouts still open.

### 7. The surface any Cambium host can mount

**Findings and progress, 2026-12-27.** [`session(dom, handle)`](../../../crates/hocket-app/src/surface_api.rs)
mounts the existing app in Cambium's `RunnerSurfaceSession`. The stylesheet
is scoped to `.hocket-surface`. Tab and Shift+Tab return focus at the edges.
A missing output makes the surface unavailable. An output without a microphone
still supports playback.

The session owns the app, its meter and waveform leaves and a borrowed audio
adapter. The host keeps a weak handle to tick the recorder, drain requests,
apply replies and ask to close. Every tick runs immediately. Polling combines
pending redraws. A late reply cannot reopen a dropped mount.

The [session tests](../../../crates/hocket-app/tests/surface.rs) check the recorded
samples in the save request. The [offline host test](../../../ports/hocket/crates/hocket-genet/src/embedded_tests.rs)
drops a recording session using `EngineAudio` and a synthetic microphone feed.
The feed is released immediately and the other player stays audible on the
same graph. Physical microphone and output checks remain open.

**Done when:** a test drives arm, record, mute and save through the session
alone with synthetic audio; the session has no path to a device; dropping it
mid-capture releases the capture.

### 8. Turnstone, as the second host

**Findings and progress, 2026-12-27.** [Turnstone 4ac0e348](https://github.com/merely-made/turnstone/commit/4ac0e348b6062b64c6c7d11f76ec3a41336a6070)
registers the retained Hocket pane under **Open Hocket** with the desktop
`audio` feature. Turnstone opens one output on demand. Redshank uses
`PlaybackRuntime::mount` and the recorder borrows the same host.
The pane opens and saves `.hock` files. Turnstone supplies playback only.

The offline test in `turnstone/src/audio/tests.rs` identified a left-only
episode and a centered drum loop in the same samples. Closing the recorder
left the episode playing on the original stream. The receiving plan is
`turnstone/design_docs/archive_docs/2026-12-27/2026-12-27_hocket_audio_plan.md`.

**Done when:** Turnstone plays an episode and a loop on one stream.

## Ruling

Mark, 2026-12-24: the panel opens Hocket's own projects. The Looper keeps
handling Set takes, and takes reach Hocket by export, as now. Editing takes in
the panel is outside this plan. It would first need a rule for what an edit to
a track's active layer, tempo or meter does to the Card's timing.

## Not here

- Joining the two playback engines, a shared clock, or live editing of one
  project in two hosts.
- A projection endpoint for remote views, and any WIT audio interface.
- Torn-out windows. Woodshed's workspace reports a tear-out, and its desktop
  host does not act on it yet.
- The appearance code shared by Hocket and Redshank. It stays in the hosts, so
  it can be merged separately.

## Follow-up

- [Hands-on checks](../../2026-12-07_hands_on_checks.md) cover physical audio,
  unplugging, Mac playback, file dialogs and live services.
- [Hosted takes](../../2026-12-08_hosted_hocket_plan.md) tracks crash consistency.
- [Hocket's frontier](../../../ports/hocket/design_docs/2026-11-03_hocket_frontier_plan.md)
  keeps optional host features separate from the shared app.
- [Desktop presentation](../../2026-11-03_tabard_adoption_plan.md) tracks cold
  startup and the outstanding desktop test failures from step 6.

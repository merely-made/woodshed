# Redshank GUI

Historical source: [Redshank GUI implementation plan](archive_docs/2026-11-03/2026-09-13_redshank_gui_implementation_plan.md).

**Status (2026-12-13):** S2 panels and S3 Overview projections exist. Native interaction, accessibility, device and embedding checks remain open.

## Scope
Implement the endorsed Redshank listening surface under the listening plan's product and data authority. Existing standalone/native appearance evidence is bounded to its actual platform and input; Turnstone owns its receiving surface.

## Work and done conditions
Verify the existing S2 panels and S3 feed projections with live data at phone, tablet and desktop widths. Redshank's tab, formerly `Mere`, is labelled Overview (`SurfaceTab::Overview`, scenario token `tab:overview`; Mark, 2026-11-05, extending Woodshed's 2026-11-04 rename). Preserve ordered actions, privacy, visible failure and reversible selection. Verify native export chooser selection, cancellation and write failure; qualify keyboard, human accessibility and a headed Turnstone receipt including microphone where authorized (original lines 164–313, 355–410, 460–520). Done when actual host interactions, save/reopen, stale/cancel playback, exact frame correlation and appropriate human assistive-technology checks are separately demonstrated.

## Deferred and limits
Speech at 1.5x needs human listening confirmation; external audio/playback fixtures, physical microphones and whole-Woodshed acceptance are distinct. Do not translate synthetic or macOS-only coverage into a cross-platform device claim.


## Findings and progress

2026-12-13: `ports/redshank/surfaces/src/lib.rs` defines Listen, Library,
Notes, Overview and Settings. The Overview uses chain, orrery and trail
projections. `tabs/rows.rs` exposes downloading and realignment; `tabs/notes.rs`
offers export. Desktop dispatch is in `ports/redshank/desktop/src/main.rs`.
The browser shares the view and stylesheet, not the media services.
Check keyboard focus and screen-reader names across the dock/rail change,
note editing, approximate opening and failed realignment. A preference
toggle is not evidence of a running background job; see the
[listening plan](2026-11-03_listening_annotation_port_plan.md).

The narrow Listen note row now keeps its already-stacked heading and actions in one flex column. A full-stylesheet layout test checks a long note at 511px; the pinned Genet 01d3f528 layout is covered, while native Turnstone receipt and other gates remain open. Recheck the remaining work against current source.

## Adopted surface design constraints

Original design rules, lines 100–128: one fixed-height dock swaps recording/buffering/completed/unavailable state in place; ember identifies playhead/frozen capture anchor; recording is a word plus danger role, never color alone; selection uses ink weight and active-row ring. Wide, narrow and phone widths share dock behavior; tablet landscape uses a left transport rail. Feed/episode/note nodes are projections of one structure, and capture actions remain beside transport independent of navigation. Validate any proposed change to these design rules with the owner rather than silently substituting a new design.

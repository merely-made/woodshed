# Smart instrument integration

Historical source: [Smart-instrument control: Woodshed drives a HyVibe guitar](archive_docs/2026-11-03/2026-08-27_smart_instrument_plan.md).

**Status (2026-12-13):** W3 shared controls implemented. Device and performance checks remain open.

## Ownership and rulings
Ringdown owns device protocol and standalone control; Woodshed owns integration, Set, recorder and transport. WD1, 2026-08-27: “both, with an explicit toggle.” WD2, same date: “hold a session, and release on demand.” Preserve context and wording at original lines 401–412. Device writes are overwritten when the vendor app reconnects; show that limit and retain Woodshed-authored state locally (418–444).

## W3 and done conditions
Verify the Guitar section on the intended devices. Review bank import/export/diff, resonance reporting and checksum-verified background loop retrieval; existing protocol prerequisites do not constitute a Woodshed GUI. Keep local pack audition, MIDI export and device Beats distinct, with no automatic authority switch (155–220). Done when selected supported actions retain explicit device/session authority, errors and reconnect behavior, save/reopen, and platform-specific actual device acceptance. Assess `SetSpeakerBiquads` separately; the original destructive probe finding precludes assuming it is safe.

## Deferred and limits
W1/W2 are historical hardware evidence, not updated-firmware or phase-sync qualification. Cross-desktop, timing and remote Beats remain open. Whether unsolicited device changes occur and which loop metadata fields denote bars versus beats require dedicated observation (446–460). Adapter publication and rights evidence belong to Ringdown; no private RPC release claim follows.

## Findings and progress, 2026-12-13

[Ringdown R1–R7](../ports/ringdown/design_docs/2026-12-08_gui_plan.md)
supply shared Play, Patterns, Inputs and Connection views. Woodshed
uses the standard path. Tones and live app-link setup writes require
Ringdown's research build. In Woodshed the load reports skipped parts.

- `woodshed-views/src/stage/guitar.rs` delegates a Host press to the
  Looper action selected in Settings. Physical bindings and the meaning
  of an action have [different owners](2026-11-05_woodshed_mere_plan.md#decisions).
- [Setup links](2026-12-12_card_setup_link_plan.md) belong to a Set owner
  and Card occurrence. Deleting a setup leaves a visible missing target.
- `woodshed-genet/src/guitar_loop.rs` imports the USB recording on
  [Hocket's guitar track](2026-12-08_hosted_hocket_plan.md). Software
  checks include compound meter and a simulated volume. Confirm the
  actual panel values and duration in the [hardware run](2026-12-07_hands_on_checks.md).

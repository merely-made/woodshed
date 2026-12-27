# Appearance and native title bars

Historical source: [Shared Tabard authoring and native title bars](archive_docs/2026-11-03/2026-10-08_tabard_adoption_plan.md).

Status (2026-11-03): **in progress; successor approved.**

## Ownership and finding
Shared Tabard owns definitions and workshop; Woodshed owns app selection, native title-bar composition and device-local presentation. Keep authored definition library distinct from persona selection, and recover missing/damaged definitions without replacing authored files (original 19–75).

## Work and done conditions
Windows and Linux headed presentation, native OS decorations/traffic-light regions, live screen-reader acceptance and a formal contrast review remain separate from the bounded macOS client-area receipt. Verify pale Settings navigation label legibility, narrow-start seed/reopen pairs, default startup and circular-arrow glyph. Done when requested fonts/theme/mode survive fresh process reopen, controls and title-bar hit/drag/resize work in each targeted native platform, screen reader observes meaningful semantics, and actual contrast findings are resolved (174–183, 360–418).

## Deferred and limits
Other family consumers own adoption; Hocket project/media/custody and physical devices retain their respective plans. Prior screenshots cannot qualify operating-system chrome or other platforms.


## Findings and progress

2026-12-13: Hocket's built-in theme resolves the person's measure overrides
over the theme defaults in `ports/hocket/crates/hocket-genet/src/appearance.rs`.
The resolved choice retains the selected fonts and overrides; the presentation
uses the effective measures. This does not qualify native window presentation.

## Font-role authority

Original lines 29–43: shared `ThemeChoice.fonts`, `FontPreferences` and `FontRoleEditor` govern ordered requests and explicit reset/missing-family intent; authored typography supplies defaults and ordinary CSS retains cascade authority. Preserve failed-write stability and measured text, hit geometry and paint on mapped surfaces, retaining product state across reopening. Inventory alone does not prove the `⟳` glyph paints.

Current-source pointer: `crates/woodshed-views/src/appearance.rs:10` consumes `ThemeChoice` and `appearance/fonts.rs:6` uses shared font types; this does not prove native glyph or screen-reader acceptance.

## Coverage question for review

Which narrow-start, platform chrome, font-role and contrast gates have newer matching-cohort evidence? Retain platform-specific gaps without reopening bounded completed macOS work.

## First frame on Linux X11

**2026-12-27.** The [Woodshed panel scenario](../scenarios/hocket_panel_offline.scn)
exposed two startup problems before Hocket opened. With an empty Mesa
cache, the first frame could exceed Genet's old deadline. Subsequent
redraws were refused. [Genet c8f77d79](https://github.com/merely-made/genet/commit/c8f77d798f0a558b975b5db72013592244679c65)
keeps a late frame eligible for presentation. Woodshed already resolved a
Genet revision containing that change, but an older local build did not.

The accessibility adapter still showed an empty window during the wait.
[Cambium ce7d53af](https://github.com/merely-made/cambium/commit/ce7d53af42ebf7e1ba189c8a124e1dadaaf75ee4) installs
the accessible root while hidden and shows the X11 window after the first
successful presentation. The system may briefly expose its background
while mapping the window. Cold shader compilation still takes time.

With Genet `e7b09348` on one CPU with Xvfb, Openbox and lavapipe, the
interval from X11 visibility to the first nonblank pixels fell from
9.58 seconds to 95 ms with an empty cache. The warm run measured 129 ms.
These are single observations. The cold launch still took about ten
seconds to display content. Both runs captured four nonblank frames and
reopening Hocket reproduced the original panel exactly.

To check startup, launch Woodshed with a fresh Mesa cache and an isolated
profile on X11. Observe the actual window from launch, since scenario
captures begin after presentation. Open, close and reopen Hocket.
The workspace should appear without a prolonged black window, respond to
input and produce distinct workspace and panel captures. Repeat with the
warm cache. The software-rendered Linux check leaves hardware GPU startup
and other window systems open.

The [panel work](archive_docs/2026-12-27/2026-12-24_embedded_hocket_plan.md#6-the-woodshed-panel)
also recorded five existing desktop test failures covering font measurement,
narrow settings navigation, graph scrolling, search focus and the wide
Stage tray. They need separate review.

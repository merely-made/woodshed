# Building, testing and packaging

Updated 2026-12-13. Locks are untracked. Restore the recorded set for the validation script; see [build notes](../README.md#use).

Run the local lockfile and scoped CPU checks independently for each workspace.
`scripts/validate-workspace.sh <lockfile|test> <workspace>` runs from a temporary
directory outside repository Cargo configuration, using the selected workspace's
toolchain or the root toolchain when the port has none. It preserves each
workspace's own manifest and lockfile. Select `woodshed`, `hocket`, `redshank`,
or `ringdown`:

| Workspace | CPU-test scope |
| --- | --- |
| Woodshed | Theory, DSP, timed text, audio, core, graph, views, portable instrument state, and desktop application tests |
| Hocket | Model, portable project/media operations, engine, desktop-host unit tests, and device-free manual CLI tests |
| Redshank | Model, storage, cache, feeds, playback, surfaces, and desktop-host unit tests |
| Ringdown | All port members including the app and private research crates. This does not represent the default build. |

The script selects packages, not every root library. From the root, run
`cargo test -p wavicle` for the [codec](../crates/wavicle/README.md),
and `cargo test -p midi-runtime -p ringdown-session -p ringdown-views`
for shared control code. Check the standard dependency boundary separately
with `python scripts/check-instrument-boundary.py --suite`.

`scripts/package-windows.ps1`, `scripts/package-macos.sh`, and
`scripts/package-linux.sh` produce checksummed platform archives. The macOS
archive contains an unsigned, architecture-specific app; Linux packaging is
portable archive packaging, with host library requirements. The
[Stage plan](../design_docs/2026-11-03_stage_set_tools_plan.md#open-work-and-done-conditions)
owns the remaining release validation and catalog expansion.

Release tags are product-qualified: `woodshed-v*`, `hocket-v*`, `redshank-v*`,
and `ringdown-v*`. Packaging is an explicit local command with a version
argument; a port's tag does not admit a Woodshed package or publish an update.
[Hocket](../ports/hocket/design_docs/RELEASING.md) has no active update transport. This repository has no GitHub Actions
workflows. Qualified changes are committed and pushed directly to `main`;
pull requests are used only when the maintainer asks for one.

# Releasing Hocket

[`cargo-packager`](https://crates.io/crates/cargo-packager) builds and signs
the installer on each host. No .NET, on any host.

Hocket has no update mechanism. Mark, 2026-12-04: "we are not doing this
weird bespoke approach. We are going to rely upon established standards as
intended for these simple tasks, not overengineer replacement
implementations." The Luggage feed and manifest, the Luggage transport and
the Velopack transport are deleted; `UpdateTransport` stays as the seam and
`NoTransport` reports that this build has none. The stored update policy
(`update-settings.json`) and the status layer stay, and report "unsupported".
Which established tool carries an update is not chosen. The withdrawn
pipeline is in git history and in
`archive_docs/2026-11-03/2026-07-24_auto-update_plan.md`.

Since the 2026-09-09 source rehome, releases live in the Woodshed repository
under product-qualified tags such as `hocket-v0.2.0`. Do not use an unqualified
`v0.2.0` tag: the `github:merely-made/woodshed` shorthand follows the
repository's one global latest release and can resolve to another product.

## Once per machine

```sh
cargo install cargo-packager
```

## Once, ever: the release key

```sh
cargo packager signer generate --path <somewhere outside every repo>/hocket.key
```

Keep the private key offline and out of every repo.

## Per release, per host

Hosts pack their own format: `nsis` on Windows, `app` on macOS, `appimage`
on Linux.

```sh
# 1. Bump the version in crates/hocket-genet/Cargo.toml.

# 2. Pack + sign. The manifest's before-packaging-command rebuilds first:
#    see the traps below for why that is not optional.
export CARGO_PACKAGER_SIGN_PRIVATE_KEY=<path to hocket.key>
export CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD=
cargo packager -p hocket-genet --release --formats nsis   # or app / appimage
```

A Hocket GitHub release puts each artifact and its `.sig` at
`https://github.com/merely-made/woodshed/releases/download/hocket-v<ver>/<file>`.

## Working across the release machines

`Cargo.lock` is committed (correct for an application), but each machine
re-resolves it — a dev box has the gitignored `.cargo/config.toml` patches,
a clean one does not. So the lock is usually dirty on the secondary hosts,
and `git pull` **aborts**:

```text
Please commit your changes or stash them before you merge.
Aborting
```

The dangerous part is that a `git pull … && cargo build …` chain then
builds the *old* commit and fails in a way that looks like your fix did not
work. Restore the generated lock before pulling, and check the commit you
actually got:

```sh
git restore Cargo.lock && git pull --ff-only && git log --oneline -1
```

### Linux: two env vars this box needs

Fedora 44 (and anything else without libfuse2, or with a newer libxml2 than
linuxdeploy's bundled `strip` understands):

```sh
export APPIMAGE_EXTRACT_AND_RUN=1   # no libfuse2: AppImage tools cannot self-mount
export NO_STRIP=1                   # linuxdeploy's strip chokes on libxml2's .relr.dyn
```

Both are needed for *packing*, not just for running the result — the packer
runs linuxdeploy and appimagetool, which are themselves AppImages.

## Traps, both found the hard way on 2026-07-24

1. **`cargo packager` does not build your app.** `--release` only tells it
   where to look for a binary. Without a `before-packaging-command` it will
   package whatever is already in `target/release`.
2. **`cargo build` does not rebuild when only the version changed.** A
   version bump with no source change leaves the old binary in place, so the
   installer is *named* for the new version while the binary inside still
   reports the old one through `env!("CARGO_PKG_VERSION")` — and an update
   to it looks like it silently did nothing.

Both are handled by the `before-packaging-command` in
`crates/hocket-genet/Cargo.toml`, which cleans that one crate and rebuilds
before packing. Do not "simplify" it away.

**After packing, check the binary matches the label:** run the packed
binary and confirm it reports the new version.

## macOS: Gatekeeper (a different job from the signatures above)

The minisign signature proves the artifact's bytes are ours.
Code signing and notarization are what stop macOS warning the user at
install. Both are wanted; neither replaces the other.

The signing identity is in `crates/hocket-genet/Cargo.toml`
(`[package.metadata.packager.macos] signing-identity`) and must match
`security find-identity -v -p codesigning` on the signing Mac exactly.
Packing then signs automatically.

**Cut macOS releases in Terminal.app on the Mac, not over SSH.** `codesign`
needs the login keychain, and an SSH session can neither unlock it nor
prompt you, so it fails with:

```text
errSecInternalComponent            # from codesign
User interaction is not allowed.   # from `security`
```

That is macOS working as designed, not a misconfiguration. `~/mac-release.sh`
on the Mac does the whole run (identity check, pack, notarize, staple,
verify); the first run asks permission to use the signing key — choose
**Always Allow**. Automating this later means a dedicated CI keychain with
the certificate imported from a `.p12` and unlocked from a secret, not this
machine's login keychain.

Notarization needs credentials, which are secrets and so come from the
environment. Store them once per machine:

```sh
xcrun notarytool store-credentials "hocket-notary" \
  --apple-id "<apple id>" --team-id "<TEAMID>" --password "<app-specific-password>"
```

Then pack with `APPLE_KEYCHAIN_PROFILE=hocket-notary` set (or
`APPLE_ID` + `APPLE_PASSWORD` + `APPLE_TEAM_ID`).

**Notarization uploads to Apple and waits for a verdict — minutes of
silence is normal.** Do not pipe the pack through `tail`/`head` while
waiting: they buffer until the command exits, so a working notarization
looks exactly like a hung one (it fooled us on 2026-07-26; `ps` showed
`notarytool` alive and working the whole time). Let the output stream.

**A first submission from a new Developer ID can sit "In Progress" for
hours.** Apple holds uploads it does not recognise for deeper analysis, and
says the wait shrinks as a team notarizes more. Ours took over an hour on
the first try with no verdict. This is not a failure and there is nothing
to fix; treat it as asynchronous:

- The submission processes **on Apple's side**. Interrupting `notarytool`
  only kills the local wait — the upload keeps going, which is how we ended
  up with two queued submissions of the same app. Harmless, but do not
  re-submit expecting to unstick it.
- No re-pack is needed later. The `.app` is already signed; a ticket is
  attached afterwards with `xcrun stapler staple`, or by re-running
  `~/mac-notary-finish.sh`, which waits, staples and verifies.
- `notarytool log <id>` reporting "not yet available" means *no verdict
  yet*, not a rejection. Do not read a missing staple as a rejection either
  (we did, briefly): check `notarytool info <id>` for the actual status.

Verify the result the way Gatekeeper will:

```sh
codesign -dvv Hocket.app          # identity + hardened runtime
spctl -a -vv Hocket.app           # "accepted", source=Notarized Developer ID
```

An app that is signed but *not* notarized still trips Gatekeeper on another
Mac, so `spctl` is the check that matters — not `codesign` alone.

## What is not automated yet

- Windows Authenticode: a purchasing decision (Azure Trusted Signing, or an
  EV certificate). Unsigned still installs; users meet SmartScreen.
- Publishing a release (upload to GitHub Releases or a host).
- Updating an installed Hocket: unassessed since the 2026-12-04 ruling above.

## Release trust

Before a public release, establish OS installation trust separately from the
artifact signature: on macOS, Developer ID signing and notarization, verified
on the packaged app; on Windows, a code-signing arrangement verified on the
target system. Use one deliberate release signing key, not the three
acceptance keys of the withdrawn update runs.

# wavicle

A pure-Rust WavPack v5 codec: lossless, bit-exact decode and encode with no C
anywhere in the build graph.

Wavicle is maintained in
[Woodshed](https://github.com/merely-made/woodshed/tree/main/crates/wavicle)
as `crates/wavicle`; its own repository was retired on 2026-11-25 and its
history came along.

## Status (2026-12-13)

Feature-complete for its declared scope; published as
[Wavicle 0.2.0](https://crates.io/crates/wavicle/0.2.0). Since 0.1.0: the licence is MPL-2.0, both codec directions
are default features, and malformed WavPack arithmetic is rejected in bounded
capture decode.

- Both directions are lossless and bit-exact: decode and encode of 16/24/32
  bit integer and 32-bit float, mono and stereo, any input length (long data
  splits into independent blocks). Float survives a BLAKE3 identity check
  over decoded bytes in both directions, including signed zero, denormals,
  and NaN payloads.
- Golden fixtures and reference comparisons use WavPack 5.9.0.
  Malformed-input coverage includes a decoder fuzz target and regression
  cases for invalid block arithmetic.

- Multi-term decorrelation landed 2026-07-18, so encoded sizes roughly match
  the reference encoder.
- `#![forbid(unsafe_code)]`, std-only, zero runtime dependencies, builds for
  wasm32. Decode and encode are both default features; either can be built
  alone.

In scope: the WavPack v5 stream, versions 0x402..=0x410 read, 0x410 written.
Out of scope, rejected with clear errors: DSD, hybrid/lossy modes and `.wvc`
correction files, more than two channels, pre-4.0 streams.

[Hocket](../../ports/hocket/README.md) stores float phrases as
`media/<hash>.wv` in its projects. Woodshed uses that project format
for hosted takes and also uses Wavicle in its earlier capture store.
The [codec plan](design_docs/2026-07-15_wavpack_codec_plan.md) records
the reference method and open test coverage.

## Use

Use the crate from Rust, including wasm, without a C codec library.

```sh
cargo add wavicle                                                 # decode and encode (default)
cargo add wavicle --no-default-features --features decode         # decode only
```

API entry points: `decode_stream` (decode); `encode_int` / `encode_float`
with `EncodeParams` (encode); block inspection via `Blocks`, `BlockHeader`,
`StreamInfo` with no features.

From the Woodshed root, put `wvunpack` and `wavpack` 5.9.0 on PATH for the
reference comparisons. Missing tools skip those comparisons; a passing
self-round-trip alone does not demonstrate interoperability.

```sh
cargo test -p wavicle
cargo test -p wavicle --no-default-features --features decode
cargo check -p wavicle --lib --no-default-features --features encode
```

The encode-only library builds. The integration suite still calls
`decode_stream` without the decode feature, so run round-trip tests with
both features enabled.

## Relationship to WavPack

WavPack is David Bryant's audio compression format
([wavpack.com](https://www.wavpack.com), BSD-3-Clause). This crate is an
independent Rust implementation of the WavPack v5 bitstream, written for
interoperability, not affiliated with or endorsed by the WavPack project.
Portions derive from the reference implementation at tag 5.9.0; see
[ATTRIBUTION.md](ATTRIBUTION.md) and [PROVENANCE.md](PROVENANCE.md).

## License

MPL-2.0 (see LICENSE).

The codec modules are substantial derivatives of the BSD-3-Clause reference and
carry MPL-2.0 with that notice retained; [LICENSES.md](LICENSES.md) is the
provenance ledger, [ATTRIBUTION.md](ATTRIBUTION.md) holds the upstream notice
verbatim. The published 0.1.0 keeps the MIT OR Apache-2.0 grant it shipped
with; 0.2.0 and later are MPL-2.0.

The root workspace owns hooks and style checks. Shared house style: `mere/design_docs/mere_docs/implementation_strategy/2026-10-30_house_style_plan.md`.

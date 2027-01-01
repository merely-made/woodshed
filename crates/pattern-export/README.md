# pattern-export

Writes a step pattern through a mod. `wit/world.wit` is the interface
(`mere:music`, world `pattern-exporter`): a pattern goes in, one file comes
out. A mod for another file format implements the same world.

`midi-export-guest/` at the repository root is the first one. It compiles
`audio-pattern`'s MIDI writer to a WebAssembly component:

```sh
cd midi-export-guest && cargo build --release --target wasm32-wasip2 && cd ..
cargo run -p pattern-export --example export_pattern -- \
  midi-export-guest/target/wasm32-wasip2/release/midi_export_guest.wasm \
  bundled backbeat groove
```

A host app calls three things: `ExportMod::load(bytes)`, `format()` for the
menu name and extension, and `write(pattern, voices)` for the file. Mods run in
Graphshell's `guest-sandbox` with its memory, fuel and time limits. They import
no host function and can't open a file, a device or the network.

//! Write a kit's pattern through an exporter mod, as a host app would.
use pattern_export::ExportMod;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [component, kit, pattern, output] = args.as_slice() else {
        return Err("Usage: <mod.wasm> <bundled|kit folder|rhythm.json> <pattern> <output, without extension>".into());
    };
    let exporter = ExportMod::load(&std::fs::read(component)?)?;
    let selection = audio_packs::files::load(Path::new(kit), Some(pattern))?;
    let bytes = exporter.write(selection.pattern(), &selection.midi_mappings()?)??;
    let path = format!("{output}.{}", exporter.format().extension);
    audio_packs::files::write_new(Path::new(&path), &bytes)?;
    println!("{}: {path}, {} bytes", exporter.format().label, bytes.len());
    Ok(())
}

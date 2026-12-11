//! The faces Woodshed ships with, as bytes. Each host wraps them in its own
//! font type; the set is the same on the desktop and in a browser.

/// IBM Plex Mono (four styles) and Source Serif 4 (roman and italic).
pub fn bundled_font_bytes() -> [&'static [u8]; 6] {
    [
        include_bytes!("../../../assets/fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf").as_slice(),
        include_bytes!("../../../assets/fonts/ibm-plex-mono/IBMPlexMono-Bold.ttf").as_slice(),
        include_bytes!("../../../assets/fonts/ibm-plex-mono/IBMPlexMono-Italic.ttf").as_slice(),
        include_bytes!("../../../assets/fonts/ibm-plex-mono/IBMPlexMono-BoldItalic.ttf").as_slice(),
        include_bytes!("../../../assets/fonts/source-serif-4/SourceSerif4.ttf").as_slice(),
        include_bytes!("../../../assets/fonts/source-serif-4/SourceSerif4-Italic.ttf").as_slice(),
    ]
}

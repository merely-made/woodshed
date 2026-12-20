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

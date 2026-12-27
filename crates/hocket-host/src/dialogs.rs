#[cfg(feature = "native-dialogs")]
use rfd::FileDialog;
#[cfg(feature = "native-dialogs")]
use std::path::PathBuf;

pub enum Dialog {
    Open,
    Save(String),
    Mix(String),
    Kit,
    Midi,
    Send(String),
    Receive,
}

#[cfg(feature = "native-dialogs")]
pub fn choose(dialog: Dialog) -> Option<PathBuf> {
    let picker = FileDialog::new();
    match dialog {
        Dialog::Open => picker.add_filter("Hocket project", &["hock"]).pick_file(),
        Dialog::Save(label) => picker
            .add_filter("Hocket project", &["hock"])
            .set_file_name(crate::shared::worker::chosen_copy_name(&label).to_string_lossy())
            .save_file()
            .map(|path| ensure_extension(path, "hock")),
        Dialog::Mix(name) => picker
            .add_filter("WAV audio", &["wav"])
            .set_file_name(name)
            .save_file()
            .map(|path| ensure_extension(path, "wav")),
        Dialog::Kit => picker
            .set_title("Choose an audio pack folder")
            .pick_folder(),
        Dialog::Midi => picker
            .set_title("Export rhythm MIDI to a new file")
            .set_file_name("rhythm.mid")
            .add_filter("MIDI", &["mid"])
            .save_file(),
        Dialog::Send(name) => picker
            .add_filter("Hocket hand-off", &["hocket"])
            .set_file_name(name)
            .save_file()
            .map(|path| ensure_extension(path, "hocket")),
        Dialog::Receive => picker
            .add_filter("Hocket hand-off", &["hocket"])
            .pick_file(),
    }
}

#[cfg(feature = "native-dialogs")]
fn ensure_extension(mut path: PathBuf, extension: &str) -> PathBuf {
    if path.extension().is_none() {
        path.set_extension(extension);
    }
    path
}

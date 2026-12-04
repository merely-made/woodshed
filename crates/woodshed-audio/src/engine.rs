//! Native input operation errors. Output is owned by `OutputRuntime`.

#[derive(Debug)]
pub enum AudioError {
    NoOutputDevice,
    NoInputDevice,
    Input(audio_runtime::InputError),
}

impl From<audio_runtime::InputError> for AudioError {
    fn from(error: audio_runtime::InputError) -> Self {
        match error {
            audio_runtime::InputError::NoDevice => Self::NoInputDevice,
            error => Self::Input(error),
        }
    }
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoOutputDevice => f.write_str("no audio output device available"),
            Self::NoInputDevice => f.write_str("no audio input device available"),
            Self::Input(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for AudioError {}

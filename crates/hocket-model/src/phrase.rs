use serde::{Deserialize, Serialize};

use crate::ids::{MediaRef, PhraseId};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Phrase {
    pub id: PhraseId,
    pub media: MediaRef,
    pub length_bars: u8,
    pub bpm: f32,
    pub captured_at_ms: u64,
}

impl Phrase {
    pub fn new(media: MediaRef, length_bars: u8, bpm: f32, captured_at_ms: u64) -> Self {
        Self {
            id: PhraseId::new(),
            media,
            length_bars,
            bpm,
            captured_at_ms,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub phrase_id: PhraseId,
    pub gain: f32,
    pub muted: bool,
}

impl Layer {
    pub fn new(phrase_id: PhraseId) -> Self {
        Self {
            phrase_id,
            gain: 1.0,
            muted: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrase_new_assigns_fresh_id() {
        let p1 = Phrase::new(MediaRef::ZERO, 4, 120.0, 0);
        let p2 = Phrase::new(MediaRef::ZERO, 4, 120.0, 0);
        assert_ne!(p1.id, p2.id);
    }

    #[test]
    fn layer_new_defaults() {
        let id = PhraseId::new();
        let l = Layer::new(id);
        assert_eq!(l.phrase_id, id);
        assert_eq!(l.gain, 1.0);
        assert!(!l.muted);
    }
}

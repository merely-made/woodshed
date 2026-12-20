use serde::{Deserialize, Serialize};

use crate::{StageState, format_role};
use woodshedding::chord::{ChordFormula, catalog as chord_catalog};
pub use woodshedding::identity::BarId;
use woodshedding::pitch::{Pitch, Spelling};
use woodshedding::progression::catalog as progression_catalog;
use woodshedding::scale::catalog as scale_catalog;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SongBar {
    #[serde(default)]
    pub id: BarId,
    pub label: String,
    pub chord_label: String,
    pub formula_name: String,
    #[serde(default)]
    pub silent: bool,
    #[serde(default)]
    pub root_pc: u8,
    pub root_freq_hz: f32,
    pub pitches_hz: Vec<f32>,
    pub bpm: f32,
    pub beats: u8,
    pub length: u8,
}

const ROOT_BASE_MIDI: i32 = 48;

impl Default for SongBar {
    fn default() -> Self {
        let mut bar = Self {
            id: BarId::fresh(),
            label: String::new(),
            chord_label: String::new(),
            formula_name: "Major".to_string(),
            silent: false,
            root_pc: 0,
            root_freq_hz: 0.0,
            pitches_hz: Vec::new(),
            bpm: 120.0,
            beats: 4,
            length: 1,
        };
        bar.revoice();
        bar
    }
}

impl SongBar {
    pub fn is_silent(&self) -> bool {
        self.silent || !(self.root_freq_hz > 0.0)
    }

    fn root_pitch(&self) -> Pitch {
        Pitch::from_midi(
            ROOT_BASE_MIDI + (self.root_pc % 12) as i32,
            Spelling::Sharps,
        )
    }

    pub fn root_name(&self) -> String {
        let p = self.root_pitch();
        format!("{}{}", p.name, p.accidental)
    }

    fn formula(&self) -> &'static ChordFormula {
        chord_catalog()
            .iter()
            .find(|c| c.name == self.formula_name.as_str())
            .unwrap_or(&chord_catalog()[0])
    }

    pub fn revoice(&mut self) {
        if self.formula_name.is_empty() {
            self.root_freq_hz = 0.0;
            self.pitches_hz.clear();
            self.chord_label.clear();
            return;
        }
        let root = self.root_pitch();
        let formula = self.formula();
        let pitches: Vec<f32> = formula
            .apply_to(root)
            .map(|ps| ps.iter().map(|p| p.frequency() as f32).collect())
            .unwrap_or_else(|_| vec![root.frequency() as f32]);
        self.root_freq_hz = root.frequency() as f32;
        self.pitches_hz = pitches;
        self.chord_label = format!("{}{}{}", root.name, root.accidental, formula.symbol);
    }

    pub fn cycle_root(&mut self) {
        self.root_pc = (self.root_pc + 1) % 12;
        if !self.formula_name.is_empty() {
            self.revoice();
        }
    }

    pub fn cycle_formula(&mut self) {
        let names: Vec<&str> = chord_catalog().iter().map(|c| c.name).collect();
        let next = match names.iter().position(|n| *n == self.formula_name.as_str()) {
            Some(i) => names[(i + 1) % names.len()],
            None => names[0],
        };
        self.formula_name = next.to_string();
        self.revoice();
    }

    pub fn toggle_silent(&mut self) {
        if self.is_silent() {
            self.silent = false;
        } else {
            self.silent = true;
        }
    }

    pub fn nudge_bpm(&mut self, delta: f32) {
        self.bpm = (self.bpm + delta).clamp(30.0, 300.0);
    }

    pub fn cycle_beats(&mut self) {
        self.beats = match self.beats {
            3 => 4,
            4 => 5,
            5 => 6,
            6 => 7,
            _ => 3,
        };
    }

    pub fn cycle_length(&mut self) {
        self.length = if self.length >= 4 { 1 } else { self.length + 1 };
    }
}

pub const SECTION_LABELS: [&str; 6] = ["", "Intro", "Verse", "Chorus", "Bridge", "Outro"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SongDoc {
    pub name: String,
    pub bars: Vec<SongBar>,
    pub one_shot: bool,
    pub click: bool,
}

impl Default for SongDoc {
    fn default() -> Self {
        Self {
            name: String::new(),
            bars: Vec::new(),
            one_shot: false,
            click: true,
        }
    }
}

impl SongDoc {
    pub fn is_empty(&self) -> bool {
        self.bars.is_empty()
    }

    fn check_bar_ids(&self, allow_missing: bool) -> Result<(), &'static str> {
        let mut seen = std::collections::HashSet::with_capacity(self.bars.len());
        for bar in &self.bars {
            if !bar.id.is_assigned() && allow_missing {
                continue;
            }
            if !bar.id.is_assigned() || !seen.insert(bar.id) {
                return Err("Saved song bars need distinct, assigned identities");
            }
        }
        Ok(())
    }

    pub fn validate_bar_ids(&self) -> Result<(), &'static str> {
        self.check_bar_ids(false)
    }

    pub fn admit_bar_ids(&mut self) -> Result<(), &'static str> {
        self.check_bar_ids(true)?;
        for bar in &mut self.bars {
            if !bar.id.is_assigned() {
                bar.id = BarId::fresh();
            }
        }
        Ok(())
    }

    pub fn index_of(&self, id: BarId) -> Option<usize> {
        self.bars.iter().position(|bar| bar.id == id)
    }

    pub fn add_bar_after(&mut self, idx: usize) -> usize {
        let mut bar = SongBar::default();
        if let Some(src) = self.bars.get(idx) {
            bar.bpm = src.bpm;
            bar.beats = src.beats;
        }
        let at = (idx + 1).min(self.bars.len());
        self.bars.insert(at, bar);
        at
    }

    pub fn duplicate(&mut self, idx: usize) -> usize {
        if let Some(mut bar) = self.bars.get(idx).cloned() {
            bar.id = BarId::fresh();
            let at = idx + 1;
            self.bars.insert(at, bar);
            at
        } else {
            idx
        }
    }

    pub fn remove(&mut self, idx: usize) -> usize {
        if idx < self.bars.len() {
            self.bars.remove(idx);
        }
        idx.min(self.bars.len().saturating_sub(1))
    }

    pub fn move_bar(&mut self, idx: usize, dir: i32) -> usize {
        let target = idx as i32 + dir;
        if idx >= self.bars.len() || target < 0 || target as usize >= self.bars.len() {
            return idx;
        }
        let target = target as usize;
        self.bars.swap(idx, target);
        target
    }
}

pub fn song_from_progression(state: &StageState, bpm: f32) -> Option<SongDoc> {
    let idx = state.progression_idx?;
    let prog = progression_catalog().get(idx)?;
    let major = scale_catalog().iter().find(|s| s.name == "Major")?;
    let chords = prog.apply_in_key(state.root(), major).ok()?;
    if chords.is_empty() {
        return None;
    }
    let name = format!("{} in {}", prog.name, state.root_name());
    let bars = chords
        .iter()
        .map(|c| {
            let mut bar = SongBar {
                id: BarId::fresh(),
                label: format_role(&c.role),
                chord_label: String::new(),
                formula_name: c.formula.name.to_string(),
                silent: false,
                root_pc: c.root.pitch_class(),
                root_freq_hz: 0.0,
                pitches_hz: Vec::new(),
                bpm,
                beats: 4,
                length: 1,
            };
            bar.revoice();
            bar
        })
        .collect();
    Some(SongDoc {
        name,
        bars,
        one_shot: false,
        click: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Lens;

    #[test]
    fn bar_identity_survives_edit_reorder_and_reopen_with_a_fresh_id_for_each_copy() {
        let mut song = SongDoc::default();
        song.add_bar_after(0);
        let first = song.bars[0].id;
        let mut peer = song.clone();
        song.duplicate(0);
        peer.duplicate(0);
        let copy = song.bars[1].id;
        assert_ne!(first, copy);
        assert_ne!(peer.bars[1].id, copy);
        song.move_bar(0, 1);
        assert_eq!(song.index_of(first), Some(1));
        let wire = serde_json::to_string(&song).unwrap();
        let mut reopened: SongDoc = serde_json::from_str(&wire).unwrap();
        reopened.validate_bar_ids().unwrap();
        assert_eq!(reopened.index_of(copy), Some(0));
        reopened.bars[1].id = copy;
        assert!(reopened.admit_bar_ids().is_err());
    }

    #[test]
    fn progression_becomes_song_doc() {
        let mut s = StageState::new();
        s.set_lens(Lens::Progressions);
        assert!(song_from_progression(&s, 100.0).is_none(), "cold start");
        s.select_progression(0);
        let doc = song_from_progression(&s, 100.0).expect("doc");
        assert!(doc.name.contains(" in A"));
        assert!(!doc.bars.is_empty());
        assert!(doc.click, "click on by default");
        for b in &doc.bars {
            assert!(b.root_freq_hz > 0.0);
            assert!(b.pitches_hz.len() >= 2, "chord tones voiced");
            assert_eq!(b.bpm, 100.0);
            assert!(!b.label.is_empty(), "roman numeral label");
            assert!(!b.chord_label.is_empty(), "chord label revoiced");
        }
    }

    #[test]
    fn bar_editing_revoices() {
        let mut bar = SongBar::default();
        assert_eq!(bar.root_name(), "C");
        assert_eq!(bar.chord_label, "C");
        bar.cycle_root();
        assert_eq!(bar.root_name(), "C#");
        assert!(bar.chord_label.starts_with("C#"));
        bar.cycle_formula();
        assert_ne!(bar.formula_name, "Major");
        assert!(bar.root_freq_hz > 0.0);
        let authored = bar.clone();
        bar.toggle_silent();
        assert!(bar.is_silent());
        assert_eq!(
            (
                bar.chord_label.as_str(),
                bar.formula_name.as_str(),
                bar.root_pc
            ),
            (
                authored.chord_label.as_str(),
                authored.formula_name.as_str(),
                authored.root_pc
            ),
            "mute retains authored chord identity"
        );
        assert_eq!(bar.root_freq_hz.to_bits(), authored.root_freq_hz.to_bits());
        assert_eq!(
            bar.pitches_hz
                .iter()
                .map(|pitch| pitch.to_bits())
                .collect::<Vec<_>>(),
            authored
                .pitches_hz
                .iter()
                .map(|pitch| pitch.to_bits())
                .collect::<Vec<_>>()
        );
        bar.toggle_silent();
        assert!(!bar.is_silent());
        assert_eq!(bar, authored, "unmute restores the exact authored chord");
    }

    #[test]
    fn silent_toggle_and_serde_reopen_preserve_exact_payload() {
        let mut bar = SongBar {
            label: "Odd meter".into(),
            chord_label: "bespoke voicing".into(),
            formula_name: "Custom formula".into(),
            root_pc: 9,
            root_freq_hz: f32::from_bits(0x4356_789a),
            pitches_hz: vec![
                f32::from_bits(0x42f6_e979),
                -0.0,
                f32::from_bits(0x447a_1234),
            ],
            bpm: f32::from_bits(0x42e3_8001),
            beats: 7,
            length: 3,
            ..SongBar::default()
        };
        let authored = bar.clone();
        bar.toggle_silent();
        assert!(bar.is_silent());
        let mut authored_muted = authored.clone();
        authored_muted.silent = true;
        assert_eq!(bar, authored_muted);

        let encoded = serde_json::to_vec(&SongDoc {
            bars: vec![bar],
            ..SongDoc::default()
        })
        .unwrap();
        let reopened: SongDoc = serde_json::from_slice(&encoded).unwrap();
        let reopened = &reopened.bars[0];
        assert!(reopened.is_silent());
        assert_eq!(reopened.chord_label, authored.chord_label);
        assert_eq!(reopened.formula_name, authored.formula_name);
        assert_eq!(reopened.root_pc, authored.root_pc);
        assert_eq!(
            reopened.root_freq_hz.to_bits(),
            authored.root_freq_hz.to_bits()
        );
        assert_eq!(
            reopened
                .pitches_hz
                .iter()
                .map(|pitch| pitch.to_bits())
                .collect::<Vec<_>>(),
            authored
                .pitches_hz
                .iter()
                .map(|pitch| pitch.to_bits())
                .collect::<Vec<_>>()
        );
        assert_eq!(reopened.bpm.to_bits(), authored.bpm.to_bits());
        assert_eq!(
            (reopened.beats, reopened.length),
            (authored.beats, authored.length)
        );

        let mut reopened = reopened.clone();
        reopened.toggle_silent();
        assert_eq!(reopened, authored);
    }

    #[test]
    fn legacy_song_bars_admit_voiced_and_silent_payloads() {
        let voiced: SongBar = serde_json::from_value(serde_json::json!({
            "label": "old", "chord_label": "Dm", "formula_name": "Minor",
            "root_pc": 2, "root_freq_hz": 146.83, "pitches_hz": [146.83, 174.61],
            "bpm": 96.0, "beats": 3, "length": 2
        }))
        .unwrap();
        assert!(!voiced.is_silent());
        assert!(!voiced.silent, "missing marker defaults to voiced");

        let legacy_custom_voiced: SongBar = serde_json::from_value(serde_json::json!({
            "label": "old custom", "chord_label": "", "formula_name": "",
            "root_pc": 0, "root_freq_hz": 220.0, "pitches_hz": [220.0, 330.0],
            "bpm": 120.0, "beats": 4, "length": 1
        }))
        .unwrap();
        assert!(
            !legacy_custom_voiced.is_silent(),
            "legacy playback admitted positive-root custom voicings regardless of formula/display text"
        );

        let silent: SongBar = serde_json::from_value(serde_json::json!({
            "label": "old silent", "chord_label": "", "formula_name": "",
            "root_pc": 0, "root_freq_hz": 0.0, "pitches_hz": [],
            "bpm": 120.0, "beats": 4, "length": 1
        }))
        .unwrap();
        assert!(silent.is_silent(), "legacy no-root bar stays silent");
        let mut silent = silent;
        silent.toggle_silent();
        assert!(
            silent.is_silent(),
            "unmuting a no-payload rest cannot invent sound"
        );
        assert!(silent.formula_name.is_empty());
    }

    #[test]
    fn chord_edits_while_silent_update_voicing_without_unmuting() {
        let mut bar = SongBar::default();
        bar.toggle_silent();
        bar.cycle_root();
        assert!(bar.is_silent());
        assert_eq!(bar.root_pc, 1);
        assert_eq!(bar.chord_label, "C#");
        assert!(bar.root_freq_hz > 0.0);
        let mut edited_payload = bar.clone();
        bar.toggle_silent();
        edited_payload.silent = false;
        assert_eq!(bar, edited_payload);
    }

    #[test]
    fn doc_bar_ops() {
        let mut doc = SongDoc {
            name: "t".into(),
            bars: vec![SongBar::default(), SongBar::default()],
            one_shot: false,
            click: true,
        };
        doc.bars[0].cycle_root();
        let at = doc.add_bar_after(0);
        assert_eq!(at, 1);
        assert_eq!(doc.bars.len(), 3);
        let dup = doc.duplicate(0);
        assert_eq!(dup, 1);
        assert_eq!(doc.bars[1].root_name(), "C#", "dup copies the edited bar");
        let moved = doc.move_bar(0, 1);
        assert_eq!(moved, 1);
        let cursor = doc.remove(3);
        assert!(cursor < doc.bars.len());
    }
}

use super::*;

#[derive(Clone, Debug)]
pub struct ExerciseDot {
    pub string_index: usize,
    pub fret: u8,
    pub recency: usize,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct ExerciseBoard {
    pub dots: Vec<ExerciseDot>,
    pub step: usize,
    pub total: usize,
    pub starting_fret: u8,
    pub name: &'static str,
    pub description: &'static str,
}

#[derive(Clone, Debug)]
pub struct ProgressionCard {
    pub numeral: String,
    pub chord_label: String,
    pub quality: &'static str,
    pub is_expanded: bool,
}

#[derive(Clone, Debug)]
pub struct ProgressionBoard {
    pub name: &'static str,
    pub description: &'static str,
    pub cards: Vec<ProgressionCard>,
    pub dots: Vec<FretDot>,
    pub expanded_label: String,
}

#[derive(Clone, Debug)]
pub struct LensMarker {
    pub string_index: usize,
    pub fret: u8,
    pub is_root: bool,
    pub is_current: bool,
    pub is_trail: bool,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct ArpDot {
    pub string_index: usize,
    pub fret: u8,
    pub is_root: bool,
    pub is_current: bool,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct ArpeggioBoard {
    pub dots: Vec<ArpDot>,
    pub shape_count: usize,
    pub position_idx: usize,
    pub start_fret: u8,
    pub walk_len: usize,
    pub step: usize,
    pub direction: ArpeggioDirection,
    pub inversion_label: String,
}

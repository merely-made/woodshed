use super::*;

pub fn card_from_practice_item(item: &PracticeItem, set_name: &str) -> Card {
    let recipe = Some(Recipe::PracticeSet {
        name: set_name.to_string(),
    });
    let window = |position: u8| {
        Some(FretWindow {
            start: position,
            span: 4,
        })
    };
    match item {
        PracticeItem::Scale {
            formula,
            root,
            position,
        } => Card {
            id: CardId::UNASSIGNED,
            label: item.label(),
            material: Material::Scale {
                name: formula.name.to_string(),
                root: PitchClass::new(root.pitch_class()),
            },
            setting: Setting {
                fret_window: window(*position),
                ..Setting::default()
            },
            touch: Touch::Block,
            timing: Timing::default(),
            from: recipe,
        },
        PracticeItem::Chord {
            formula,
            root,
            position,
        } => Card {
            id: CardId::UNASSIGNED,
            label: item.label(),
            material: Material::Chord {
                name: formula.name.to_string(),
                root: PitchClass::new(root.pitch_class()),
            },
            setting: Setting {
                fret_window: window(*position),
                ..Setting::default()
            },
            touch: Touch::Block,
            timing: Timing::default(),
            from: recipe,
        },
        PracticeItem::Exercise {
            exercise,
            starting_fret,
        } => Card {
            id: CardId::UNASSIGNED,
            label: item.label(),
            material: Material::Riff {
                name: exercise.name.to_string(),
            },
            setting: Setting {
                fret_window: window(*starting_fret),
                ..Setting::default()
            },
            touch: Touch::Block,
            timing: Timing::default(),
            from: recipe,
        },
    }
}

pub fn set_from_practice(ps: &PracticeSet) -> Set {
    Set::from_cards(
        ps.items
            .iter()
            .map(|item| card_from_practice_item(item, &ps.name)),
        LoopMode::All,
    )
}

pub fn card_dwell(
    card: &Card,
    fallback_bpm: f32,
) -> Result<Option<std::time::Duration>, CardTimingError> {
    Ok(resolve_card_timing(&card.timing, fallback_bpm)?.dwell)
}

pub fn step_set(set: &mut Set, dir: i32) -> bool {
    if set.cards.is_empty() {
        return false;
    }
    let n = set.cards.len() as i32;
    let next = set.cursor as i32 + dir;
    match set.loop_mode {
        LoopMode::All => {
            set.cursor = next.rem_euclid(n) as usize;
            true
        },
        LoopMode::Off | LoopMode::Card => {
            if next < 0 || next >= n {
                false
            } else {
                set.cursor = next as usize;
                true
            }
        },
    }
}

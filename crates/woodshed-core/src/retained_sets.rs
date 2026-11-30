//! Independent retained Set snapshots.
pub use music_domain::retained_sets::*;

#[cfg(test)]
mod tests {
    use super::*;
    use woodshedding::rehearsal::Set;
    use crate::StageState;

    #[test]
    fn snapshots_are_independent_and_open_mints_fresh_working_occurrences() {
        let mut working = Set::default();
        working.push(StageState::new().card_from_lens().unwrap());
        let original_id = working.cards[0].id;
        let original_label = working.cards[0].label.clone();
        let mut saved = RetainedSets::default();
        let first = saved.save_snapshot(&working, "First");
        let second = saved.save_snapshot(&working, "Second");
        assert_ne!(first, second);
        working.cards[0].label = "Edited working instruction".into();
        assert_eq!(saved.get(first).unwrap().set.cards[0].label, original_label);
        assert!(saved.restore_into(first, &mut working));
        assert_ne!(working.cards[0].id, original_id);
        let opened_id = working.cards[0].id;
        assert!(saved.restore_into(first, &mut working));
        assert_ne!(working.cards[0].id, opened_id);
        assert_eq!(saved.get(first).unwrap().set.cards[0].id, original_id);
        let before = serde_json::to_value(&working).unwrap();
        assert!(!saved.restore_into(SavedSetId(999), &mut working));
        assert_eq!(serde_json::to_value(&working).unwrap(), before);
    }

    #[test]
    fn restore_preserves_order_setup_timing_cursor_and_loop_without_reusing_ids() {
        use woodshedding::rehearsal::{CardId, LoopMode};
        let mut working = Set::default();
        let mut first = StageState::new().card_from_lens().unwrap();
        first.label = "First instruction".into();
        first.setting.capo = Some(2);
        first.setting.tuning = Some("Standard (high-G)".into());
        first.timing.bpm = Some(83.0);
        working.push(first);
        let mut second = StageState::new().card_from_lens().unwrap();
        second.label = "Second instruction".into();
        working.push(second);
        working.cursor = 1;
        working.loop_mode = LoopMode::All;
        let mut retained = RetainedSets::default();
        let id = retained.save_snapshot(&working, "Ordered study");
        let original = retained.get(id).unwrap().set.clone();
        working.cards.clear();
        assert!(retained.restore_into(id, &mut working));
        assert_eq!(working.cursor, 1);
        assert_eq!(working.loop_mode, original.loop_mode);
        for (opened, saved) in working.cards.iter().zip(&original.cards) {
            assert!(original.index_of(opened.id).is_none());
            let mut opened = opened.clone();
            let mut saved = saved.clone();
            opened.id = CardId::UNASSIGNED;
            saved.id = CardId::UNASSIGNED;
            assert_eq!(
                serde_json::to_value(opened).unwrap(),
                serde_json::to_value(saved).unwrap()
            );
        }
    }

    #[test]
    fn old_empty_library_and_reopened_allocator_are_safe() {
        let empty: RetainedSets = serde_json::from_str("{}").unwrap();
        assert!(empty.entries.is_empty());
        let mut saved = RetainedSets::default();
        let first = saved.save_snapshot(&Set::default(), "");
        let mut reopened: RetainedSets =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        let second = reopened.save_snapshot(&Set::default(), "");
        assert_ne!(first, second);
        assert_eq!(reopened.get(second).unwrap().name, "Saved Set 2");
    }
}

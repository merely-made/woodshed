//! Editable working Set owners.
pub use music_domain::working_sets::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StageState;
    use woodshedding::rehearsal::Set;
    #[test]
    fn working_sets_keep_creation_order_after_switch_reopen_and_legacy_decode() {
        let mut current = Set::default();
        let mut sets = WorkingSets::default();
        let first = sets.active_id;
        let second = sets.create(&mut current, "", Set::default());
        let third = sets.create(&mut current, "", Set::default());
        let order = |sets: &WorkingSets, set: &Set| {
            sets.summaries(set)
                .into_iter()
                .map(|s| s.id)
                .collect::<Vec<_>>()
        };
        for selected in [first, third, second] {
            assert!(sets.activate(selected, &mut current));
            assert_eq!(order(&sets, &current), [first, second, third]);
            sets = serde_json::from_value(serde_json::to_value(&sets).unwrap()).unwrap();
        }
        let mut legacy = serde_json::json!({
            "active_id": 2, "active_name": "Second",
            "inactive": [{"id": 3, "name": "Third", "set": current},
                         {"id": 1, "name": "First", "set": current}]
        });
        let mut old: WorkingSets = serde_json::from_value(legacy.take()).unwrap();
        let expected = [WorkingSetId(1), WorkingSetId(2), WorkingSetId(3)];
        assert_eq!(order(&old, &current), expected);
        old.activate(WorkingSetId(3), &mut current);
        assert_eq!(order(&old, &current), expected);
    }

    #[test]
    fn independent_devices_can_create_working_and_retained_sets_from_the_same_checkpoint() {
        let mut first = WorkingSets::default();
        let mut second: WorkingSets =
            serde_json::from_value(serde_json::to_value(&first).unwrap()).unwrap();
        assert_eq!(first.active_id, second.active_id);
        let mut left = Set::default();
        let mut right = Set::default();
        let left_id = first.create(&mut left, "Practice", Set::default());
        let right_id = second.create(&mut right, "Practice", Set::default());
        assert_ne!(left_id, right_id);
        let mut snapshots = crate::retained_sets::RetainedSets::default();
        let mut other_snapshots = snapshots.clone();
        assert_ne!(
            snapshots.save_snapshot(&left, "Today"),
            other_snapshots.save_snapshot(&right, "Today")
        );
    }

    #[test]
    fn switching_preserves_independent_edits_and_background_owner() {
        let mut active = Set::default();
        active.push(StageState::new().card_from_lens().unwrap());
        let first_id = active.cards[0].id;
        let mut bank = WorkingSets::default();
        let first = bank.active_id;
        let second = bank.create(&mut active, "Second", Set::default());
        assert!(active.cards.is_empty());
        bank.get_mut(first, &mut active).unwrap().cards[0].label = "Background edit".into();
        assert!(bank.activate(first, &mut active));
        assert_eq!(active.cards[0].id, first_id);
        assert_eq!(active.cards[0].label, "Background edit");
        assert!(bank.get(second, &active).unwrap().cards.is_empty());
        let before = (
            serde_json::to_value(&bank).unwrap(),
            serde_json::to_value(&active).unwrap(),
        );
        assert!(!bank.activate(WorkingSetId(999), &mut active));
        assert_eq!(
            before,
            (
                serde_json::to_value(&bank).unwrap(),
                serde_json::to_value(&active).unwrap()
            )
        );
    }
    #[test]
    fn duplicate_is_fresh_and_old_files_have_one_existing_owner() {
        let mut active = Set::default();
        active.push(StageState::new().card_from_lens().unwrap());
        let old = active.cards[0].id;
        let mut bank: WorkingSets = serde_json::from_str("{}").unwrap();
        assert!(bank.active_id.is_assigned());
        assert!(bank.inactive.is_empty());
        let original = bank.active_id;
        let duplicate = bank.duplicate(original, &mut active, "Copy").unwrap();
        assert_ne!(active.cards[0].id, old);
        assert_eq!(bank.get(original, &active).unwrap().cards[0].id, old);
        let mut bank: WorkingSets =
            serde_json::from_str(&serde_json::to_string(&bank).unwrap()).unwrap();
        let third = bank.create(&mut active, "", Set::default());
        assert_ne!(third, duplicate);
    }
}

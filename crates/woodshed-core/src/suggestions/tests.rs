use super::*;
use crate::{
    StageState,
    history::{EngagementKind, PracticeHistory},
    storage::{PersistedSession, decode_session},
};
use woodshedding::{
    identity::{CardId, WorkingSetId},
    pitch::PitchClass,
    progression::{ChordRole, RoleQuality},
    rehearsal::{Hold, Material, Recipe, Set},
    suggestion::{Proposal, Suggestion},
};

const DAY: u64 = 86_400_000;

fn composed() -> Suggestion {
    Suggestion {
        proposal: Proposal::Progression {
            key: PitchClass::new(0),
            scale: "Major".into(),
            roles: vec![
                ChordRole::new(2, RoleQuality::Minor7),
                ChordRole::new(5, RoleQuality::Dominant7),
                ChordRole::new(1, RoleQuality::Major7),
            ],
            hold_bars: 2,
        },
        reason: "Practice a ii–V–I in C.".into(),
    }
}

#[test]
fn deterministic_dated_menu_skips_occupied_and_declined_cards() {
    let stage = StageState::new();
    let mut set = Set::default();
    set.push(stage.card_from_lens().unwrap());
    let mut history = PracticeHistory::default();
    for (id, at) in [
        ("chord:Minor 7", DAY),
        ("chord:Major", DAY + 1),
        ("scale:Minor Pentatonic", 1),
    ] {
        history.record(Some(at), id, EngagementKind::Completed, None, Some(60_000));
    }
    let mut session = PersistedSession {
        set: set.clone(),
        practice_history: history.clone(),
        ..Default::default()
    };
    let build = || menu(&session, &stage, 4, Some(3 * DAY), 1);
    let first = build();
    assert_eq!(first.len(), 4);
    assert_eq!(
        first.iter().map(|c| &c.catalog_id).collect::<Vec<_>>(),
        build().iter().map(|c| &c.catalog_id).collect::<Vec<_>>()
    );
    // Groups take turns, so the second stale subject may arrive first as a
    // graph neighbor. Either way it is offered once.
    assert_eq!(first[0].catalog_id, "chord:Minor 7");
    assert_eq!(
        first
            .iter()
            .filter(|c| c.catalog_id == "chord:Major")
            .count(),
        1
    );
    assert_eq!(first[0].why, RuleReason::Stale { days: 2 });
    assert!(!matches!(first[1].why, RuleReason::Stale { .. }));
    assert!(
        !first
            .iter()
            .any(|c| c.catalog_id == "scale:Minor Pentatonic")
    );
    let mut declined = vec![first[0].card.label.clone()];
    declined.extend((0..30).map(|i| format!("Older menu {i}")));
    let ctx =
        context(&history, &set, &stage, 1, &declined, Some(3 * DAY)).for_menu(&first, &declined);
    assert_eq!(
        ctx.render()
            .lines()
            .filter(|line| line.starts_with("History:"))
            .count(),
        1
    );
    assert!(ctx.render().contains("practiced minutes 1"));
    let ask = Ask {
        context: &ctx,
        menu: &first,
        compose: false,
        cancelled: &|| false,
    };
    let suggested = RulesSource.suggest(&ask).unwrap();
    assert_eq!(suggested.suggestion.proposal, Proposal::Pick { choice: 1 });

    let admitted = admit(&suggested.suggestion, &first, &session, &stage.tuning()).unwrap();
    assert_eq!(admitted.cards()[0].id, CardId::UNASSIGNED);
    accept(&mut session, &admitted, &suggested, &ctx, None).unwrap();
    assert_eq!(session.set.cards.len(), 2);
    assert!(matches!(
        RulesSource.suggest(&Ask {
            cancelled: &|| true,
            ..ask
        }),
        Err(SourceError::Cancelled)
    ));
}

#[test]
fn recent_history_is_not_stale_and_does_not_crowd_out_other_groups() {
    let stage = StageState::new();
    let mut history = PracticeHistory::default();
    for id in ["chord:Minor 7", "chord:Major", "chord:Dominant 7"] {
        history.record(
            Some(9 * DAY),
            id,
            EngagementKind::Completed,
            None,
            Some(60_000),
        );
    }
    let session = PersistedSession {
        practice_history: history,
        ..Default::default()
    };
    let recent = menu(&session, &stage, 24, Some(10 * DAY), 7);
    assert!(!recent.is_empty());
    assert!(
        !recent
            .iter()
            .any(|c| matches!(c.why, RuleReason::Stale { .. }))
    );
    let old = menu(&session, &stage, 3, Some(30 * DAY), 7);
    assert!(matches!(old[0].why, RuleReason::Stale { days: 21 }));
    assert!(
        old.iter()
            .any(|c| !matches!(c.why, RuleReason::Stale { .. })),
        "three stale subjects must not fill a three-entry menu"
    );
}

#[test]
fn undated_history_never_makes_a_stale_claim() {
    let stage = StageState::new();
    let set = Set::default();
    let mut h = PracticeHistory::default();
    h.record(
        None,
        "chord:Major",
        EngagementKind::Completed,
        None,
        Some(60_000),
    );
    let session = PersistedSession {
        set: set.clone(),
        practice_history: h.clone(),
        ..Default::default()
    };
    let menu = menu(&session, &stage, 24, Some(365 * DAY), 0);
    assert!(!menu.is_empty());
    assert!(
        !menu
            .iter()
            .any(|c| matches!(c.why, RuleReason::Stale { .. }))
    );
    assert!(
        context(&h, &set, &stage, 4, &[], Some(DAY))
            .render()
            .contains("days since last seen unknown")
    );
}

#[test]
fn admission_materializes_a_progression_and_refuses_invalid_material() {
    let session = PersistedSession::default();
    let stage = StageState::new();
    let tuning = stage.tuning();
    let check = |suggestion: &Suggestion| admit(suggestion, &[], &session, &tuning);
    let admitted = check(&composed()).unwrap();
    assert!(session.set.cards.is_empty());
    let chords = admitted
        .cards()
        .iter()
        .map(|card| {
            assert_eq!(card.id, CardId::UNASSIGNED);
            assert!(matches!(card.timing.hold, Hold::Bars(2)));
            assert_eq!(card.setting.tuning.as_ref(), Some(&tuning.name));
            match &card.material {
                Material::Chord { name, root } => (name.as_str(), root.value()),
                _ => panic!("expected chord"),
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(chords, [("Minor 7", 2), ("Dominant 7", 7), ("Major 7", 0)]);
    assert!(matches!(
        check(&Suggestion {
            proposal: Proposal::Pick { choice: 1 },
            reason: "Pick.".into()
        }),
        Err(Refusal::UnknownChoice(1))
    ));
    for name in ["Unknown key scale", "Minor Pentatonic"] {
        let mut bad = composed();
        let Proposal::Progression { scale, .. } = &mut bad.proposal else {
            unreachable!()
        };
        *scale = name.into();
        assert!(matches!(check(&bad), Err(Refusal::UnknownScale(_))));
    }
    for roles in [
        vec![ChordRole::new(8, RoleQuality::Major); 2],
        vec![ChordRole::new(1, RoleQuality::Major); 9],
    ] {
        let mut bad = composed();
        let Proposal::Progression { roles: actual, .. } = &mut bad.proposal else {
            unreachable!()
        };
        *actual = roles;
        assert!(matches!(check(&bad), Err(Refusal::Bounds(_))));
    }
}

#[test]
fn accept_persists_one_record_and_qualified_history_for_each_card() {
    let stage = StageState::new();
    let mut session = PersistedSession::default();
    let owner = session.working_sets.active_id;
    let context = context(
        &session.practice_history,
        &session.set,
        &stage,
        8,
        &[],
        None,
    );
    let suggestion = composed();
    let admitted = admit(&suggestion, &[], &session, &stage.tuning()).unwrap();
    let replay = b"private practice context";
    let sourced = Sourced {
        suggestion,
        origin: Origin::Model {
            model_id: "test-model".into(),
            provider: "test-model via stub loader".into(),
            session_id: "test-session".into(),
            template_hash: "t".into(),
            schema_blake3: "s".into(),
            context_blake3: "c".into(),
            tokens: 42,
            replay: Some(replay.to_vec()),
        },
    };
    let id = accept(&mut session, &admitted, &sourced, &context, Some(100)).unwrap();
    let encoded = session.into_local_checkpoint().unwrap();
    assert!(!encoded.contains("private practice context"));
    let restored = decode_session(&encoded).unwrap().session;
    assert_eq!(restored.suggestions.accepted.len(), 1);
    let record = &restored.suggestions.accepted[0];
    assert_eq!(record.id, id);
    assert!(
        matches!(&record.origin, RecordedOrigin::Model { provider, .. } if provider == "test-model via stub loader")
    );
    assert_eq!(record.replay, Some(ReplayRef::from_bytes(replay)));
    assert_eq!(record.accepted_at_ms, Some(100));
    assert_eq!(
        record.card_ids,
        restored.set.cards.iter().map(|c| c.id).collect::<Vec<_>>()
    );
    for (card, event) in restored
        .set
        .cards
        .iter()
        .rev()
        .zip(restored.practice_history.recent(3))
    {
        assert!(
            matches!(&card.from,Some(Recipe::Suggestion{id:s,source}) if *s==id && source=="test-model")
        );
        assert_eq!(event.kind, EngagementKind::Staged);
        let provenance = event.provenance.unwrap();
        assert_eq!(provenance.working_set_id, Some(owner));
        assert_eq!(provenance.occurrence_id, card.id);
    }
    assert_eq!(restored.practice_history.len(), 3);
    let exported_set = serde_json::to_value(restored.set).unwrap();
    assert!(exported_set.get("suggestions").is_none());
    assert!(!exported_set.to_string().contains("context_blake3"));
}

#[test]
fn acceptance_is_atomic_after_owner_edit_or_snapshot_refusal() {
    let stage = StageState::new();
    let mut session = PersistedSession::default();
    let old_owner = session.working_sets.active_id;
    let ctx = context(
        &session.practice_history,
        &session.set,
        &stage,
        8,
        &[],
        None,
    );
    let suggestion = composed();
    let admitted = admit(&suggestion, &[], &session, &stage.tuning()).unwrap();
    let sourced = Sourced {
        suggestion,
        origin: Origin::Rules { version: "test" },
    };
    session.working_sets.active_id = WorkingSetId::fresh();
    assert!(matches!(
        accept(&mut session, &admitted, &sourced, &ctx, None),
        Err(Refusal::Snapshot(_))
    ));
    session.working_sets.active_id = old_owner;
    session
        .working_sets
        .inactive
        .push(music_domain::working_sets::WorkingSet {
            id: old_owner,
            name: "Duplicate owner".into(),
            set: Set::default(),
        });
    assert!(matches!(
        accept(&mut session, &admitted, &sourced, &ctx, None),
        Err(Refusal::Snapshot(reason)) if reason.contains("duplicate")
    ));
    assert!(session.set.cards.is_empty());
    session.working_sets.inactive.clear();
    session.set.push(stage.card_from_lens().unwrap());
    assert!(matches!(
        accept(&mut session, &admitted, &sourced, &ctx, None),
        Err(Refusal::Snapshot(_))
    ));
    assert_eq!(session.set.cards.len(), 1);
    assert!(session.suggestions.is_empty() && session.practice_history.is_empty());
    session.working_sets.active_id = WorkingSetId::UNASSIGNED;
    assert!(matches!(
        admit(&sourced.suggestion, &[], &session, &stage.tuning()),
        Err(Refusal::Snapshot(_))
    ));
}

#[test]
fn old_split_checkpoint_defaults_to_empty_ledger() {
    let encoded = PersistedSession::default().into_local_checkpoint().unwrap();
    assert!(!encoded.contains("\"suggestions\""));
    assert!(
        decode_session(&encoded)
            .unwrap()
            .session
            .suggestions
            .is_empty()
    );
}

#[test]
fn catalog_progression_pick_retains_its_original_key_after_accept_and_reopen() {
    let mut stage = StageState::new();
    let mut session = PersistedSession::default();
    let source = "progression:ii-V-I (Jazz)";
    session
        .practice_history
        .record(Some(DAY), source, EngagementKind::Completed, None, None);
    let index = crate::tunings()
        .iter()
        .position(|spec| spec.strings.len() == 4)
        .unwrap();
    stage.set_tuning(index);
    let offered = menu(&session, &stage, 1, Some(2 * DAY), 1);
    assert_eq!(offered[0].catalog_id, source);
    let tuning = stage.tuning();
    assert_eq!(
        offered[0].card.setting.tuning.as_deref(),
        Some(tuning.name.as_str())
    );
    assert_eq!(
        offered[0].card.setting.instrument,
        tuning.instrument.to_string()
    );
    let ctx = context(
        &session.practice_history,
        &session.set,
        &stage,
        1,
        &[],
        None,
    );
    let sourced = RulesSource
        .suggest(&Ask {
            context: &ctx,
            menu: &offered,
            compose: false,
            cancelled: &|| false,
        })
        .unwrap();
    let admitted = admit(&sourced.suggestion, &offered, &session, &tuning).unwrap();
    accept(&mut session, &admitted, &sourced, &ctx, None).unwrap();
    let restored = decode_session(&session.into_local_checkpoint().unwrap())
        .unwrap()
        .session;
    let pick = restored.suggestions.accepted[0].picked.as_ref().unwrap();
    assert_eq!(pick.id, source);
    assert_eq!(pick.key.unwrap().value(), stage.root().pitch_class());
    assert!(restored.suggestions.accepted[0].replay.is_none());
    assert!(
        !menu(&restored, &stage, 24, Some(2 * DAY), 1)
            .iter()
            .any(|entry| entry.catalog_id == source)
    );
    stage.set_root(3);
    assert_eq!(
        menu(&restored, &stage, 1, Some(2 * DAY), 1)[0].catalog_id,
        source
    );
}

#[test]
fn composed_cards_retain_the_supplied_custom_tuning() {
    let tuning = woodshedding::tuning::Tuning::custom(
        "My three strings",
        [48, 55, 62]
            .map(|midi| {
                woodshedding::pitch::Pitch::from_midi(midi, woodshedding::pitch::Spelling::Sharps)
            })
            .to_vec(),
        woodshedding::tuning::Instrument::Other,
    );
    let result = admit(&composed(), &[], &PersistedSession::default(), &tuning).unwrap();
    for card in result.cards() {
        assert_eq!(card.setting.tuning.as_deref(), Some("My three strings"));
        assert_eq!(card.setting.instrument, tuning.instrument.to_string());
    }
}

#[test]
fn composed_progressions_spell_flat_keys_with_flats() {
    let mut suggestion = composed();
    let Proposal::Progression { key, .. } = &mut suggestion.proposal else {
        unreachable!()
    };
    *key = PitchClass::new(8);
    let tuning = StageState::new().tuning();
    let admitted = admit(&suggestion, &[], &PersistedSession::default(), &tuning).unwrap();
    let labels: Vec<_> = admitted.cards().iter().map(|c| c.label.as_str()).collect();
    assert!(labels[0].starts_with("Bbm7"), "{labels:?}");
    assert!(labels[1].starts_with("Eb7"), "{labels:?}");
    assert!(labels[2].starts_with("Ab"), "{labels:?}");
    assert!(
        admitted.label().ends_with("in Ab Major"),
        "{}",
        admitted.label()
    );

    // Sharp keys keep sharps.
    let Proposal::Progression { key, .. } = &mut suggestion.proposal else {
        unreachable!()
    };
    *key = PitchClass::new(4);
    let admitted = admit(&suggestion, &[], &PersistedSession::default(), &tuning).unwrap();
    assert!(admitted.cards()[0].label.starts_with("F#m7"));
}

use super::*;

#[test]
fn takes_are_owner_qualified_navigation_nodes_and_orphans_stay_unassigned() {
    use crate::working_sets::{WorkingSetId, WorkingSets};
    let mut set = Set::default();
    let mut sets = WorkingSets::default();
    let first = sets.active_id;
    set.push(riff("Verse"));
    let verse = set.cards[0].id;
    let mut other = Set::default();
    other.push(riff("Bridge"));
    let bridge = other.cards[0].id;
    let second = sets.create(&mut set, "Second", other);
    // Parallel staging on separate owners mints distinct occurrence IDs.
    assert_ne!(verse, bridge);
    let missing_set = WorkingSetId(999);
    let mut manifest = LoopCaptureManifest {
        namespace: Some("0123456789abcdef0123456789abcdef".into()),
        ..Default::default()
    };
    manifest.takes = vec![
        take(first, verse.0),
        take(second, bridge.0),
        take(first, 77),
        take(missing_set, verse.0),
    ];
    manifest.validate().unwrap();
    let before = serde_json::to_value(&manifest).unwrap();
    let sets_before = serde_json::to_value(&sets).unwrap();
    let graph = take_overview(&set, &sets, None, &manifest);
    assert_eq!(serde_json::to_value(&manifest).unwrap(), before);
    assert_eq!(serde_json::to_value(&sets).unwrap(), sets_before);
    let takes: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| {
            matches!(
                node.id,
                OverviewNodeId::Artifact(SessionArtifactId::LoopTake(_))
            )
        })
        .collect();
    assert_eq!(takes.len(), 4);
    let id = |set, card: u128| {
        OverviewNodeId::Artifact(SessionArtifactId::LoopTake(LoopSegmentId {
            set,
            card: woodshedding::rehearsal::CardId(card),
        }))
    };
    assert_eq!(
        id(second, bridge.0).wire_key(),
        format!("artifact:loop-take:{}:{}", second.0, bridge.0)
    );
    assert_ne!(
        id(first, verse.0).wire_key(),
        id(second, bridge.0).wire_key()
    );
    let node = |key: &OverviewNodeId| graph.nodes.iter().find(|node| &node.id == key).unwrap();
    assert_eq!(node(&id(first, verse.0)).label, "Take · Verse");
    assert_eq!(node(&id(second, bridge.0)).label, "Take · Bridge");
    assert!(
        node(&id(second, bridge.0))
            .detail
            .contains("once that backing is admitted")
    );
    for orphan in [id(first, 77), id(missing_set, verse.0)] {
        assert!(node(&orphan).label.starts_with("Take · Set "));
        assert!(node(&orphan).detail.contains("not reassigned"));
        assert!(
            !graph
                .relations
                .iter()
                .any(|edge| edge.from == orphan || edge.to == orphan)
        );
    }
    for (take, owner) in [(id(first, verse.0), first), (id(second, bridge.0), second)] {
        assert_eq!(
            graph
                .relations
                .iter()
                .filter(|edge| edge.from == take)
                .cloned()
                .collect::<Vec<_>>(),
            vec![OverviewRelation {
                from: take.clone(),
                to: OverviewNodeId::Artifact(SessionArtifactId::WorkingSetInstance(owner)),
                kind: OverviewRelationKind::CapturedFor,
            }]
        );
    }
    // Admission only changes lane disclosure; it never adds or moves takes.
    let mut plan = admitted_plan(second);
    plan.segments[0].id.card = bridge;
    let admitted = take_overview(&set, &sets, Some(&plan), &manifest);
    let admitted_node = admitted
        .nodes
        .iter()
        .find(|node| node.id == id(second, bridge.0))
        .unwrap();
    assert!(admitted_node.detail.contains("recorder lane is loaded"));
    assert!(
        admitted
            .nodes
            .iter()
            .find(|node| node.id == id(first, verse.0))
            .unwrap()
            .detail
            .contains("once that backing is admitted")
    );
}

#[test]
fn empty_manifest_projects_no_takes() {
    use crate::working_sets::WorkingSets;
    let mut set = Set::default();
    set.push(riff("Verse"));
    let sets = WorkingSets::default();
    let graph = take_overview(&set, &sets, None, &LoopCaptureManifest::default());
    assert!(!graph.nodes.iter().any(|node| matches!(
        node.id,
        OverviewNodeId::Artifact(SessionArtifactId::LoopTake(_))
    )));
    assert!(
        !graph
            .relations
            .iter()
            .any(|edge| edge.kind == OverviewRelationKind::CapturedFor)
    );
}

#[test]
fn refused_manifest_keeps_references_visible_and_explained() {
    use crate::working_sets::WorkingSets;
    let mut set = Set::default();
    set.push(riff("Verse"));
    let sets = WorkingSets::default();
    let card = set.cards[0].id.0;
    let manifest = LoopCaptureManifest {
        version: 99,
        namespace: Some("0123456789abcdef0123456789abcdef".into()),
        takes: vec![take(sets.active_id, card), take(sets.active_id, card)],
    };
    assert!(manifest.validate().is_err());
    let graph = take_overview(&set, &sets, None, &manifest);
    let takes: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| {
            matches!(
                node.id,
                OverviewNodeId::Artifact(SessionArtifactId::LoopTake(_))
            )
        })
        .collect();
    // Duplicate identities never mint ambiguous navigation targets.
    assert_eq!(takes.len(), 1);
    assert!(takes[0].detail.contains("manifest is refused"));
}

#[test]
fn take_edits_advance_revisions_and_keep_existing_slots() {
    use crate::working_sets::WorkingSets;
    let mut set = Set::default();
    set.push(riff("Verse"));
    set.push(riff("Chorus"));
    let sets = WorkingSets::default();
    let owner = sets.active_id;
    let mut manifest = LoopCaptureManifest {
        namespace: Some("0123456789abcdef0123456789abcdef".into()),
        ..Default::default()
    };
    manifest.takes.push(take(owner, set.cards[1].id.0));
    let before = take_overview(&set, &sets, None, &manifest);
    manifest.takes.insert(0, take(owner, set.cards[0].id.0));
    let after = take_overview(&set, &sets, None, &manifest);
    let chorus = OverviewNodeId::Artifact(SessionArtifactId::LoopTake(manifest.takes[1].id));
    let verse = OverviewNodeId::Artifact(SessionArtifactId::LoopTake(manifest.takes[0].id));
    let mut projection = OverviewProjection::default();
    let initial = projection.project(&before).clone();
    let chorus_slot = projection.instance(&chorus).unwrap();
    let added = projection.project(&after).clone();
    assert_eq!(added.epoch, initial.epoch);
    assert_eq!(added.revision.0, initial.revision.0 + 1);
    assert_eq!(projection.instance(&chorus), Some(chorus_slot));
    assert_eq!(projection.project(&after).revision, added.revision);
    let verse_slot = projection.instance(&verse).unwrap();
    let mut receiver = initial.clone();
    receiver
        .apply_diff(&initial.diff_to(&added).unwrap())
        .unwrap();
    assert_eq!(receiver, added);
    let removed = projection.project(&before).clone();
    assert_eq!(removed.revision.0, added.revision.0 + 1);
    assert!(removed.active_item(verse_slot).is_none());
    let returned = projection.project(&after).clone();
    assert!(returned.active_item(verse_slot).is_none());
    assert_ne!(projection.instance(&verse), Some(verse_slot));
    assert_eq!(projection.instance(&chorus), Some(chorus_slot));
}

#[test]
fn hosted_takes_appear_only_while_active() {
    use crate::loop_capture::{ActiveTake, TakeLink, TakeLinks, TakeTiming};
    use crate::loop_capture::{PhraseId, SessionId, TrackId};
    let mut set = Set::default();
    let sets = crate::working_sets::WorkingSets::default();
    set.push(riff("Verse"));
    set.push(riff("Chorus"));
    let segment = |card: usize| LoopSegmentId {
        set: sets.active_id,
        card: set.cards[card].id,
    };
    let timing = TakeTiming {
        bpm: 120.0,
        beats: 4,
        bars: 2,
        seconds: None,
        clock: Some(crate::loop_capture::PER_BEAT_CLOCK.into()),
    };
    let (verse, chorus) = (PhraseId::new(), PhraseId::new());
    let links = TakeLinks {
        session: SessionId::new(),
        links: vec![
            TakeLink { id: segment(0), track: TrackId::new(), phrase: verse, timing: timing.clone() },
            // Cleared: linked, not active.
            TakeLink { id: segment(1), track: TrackId::new(), phrase: chorus, timing },
        ],
        active: vec![ActiveTake { id: segment(0), phrase: verse }],
        ..TakeLinks::default()
    };
    links.validate().unwrap();
    let graph = take_overview_with(&set, &sets, None, &LoopCaptureManifest::default(), &links);
    let take = |id| {
        graph
            .nodes
            .iter()
            .find(|node| node.id == OverviewNodeId::Artifact(SessionArtifactId::LoopTake(id)))
    };
    let verse = take(segment(0)).expect("active take is shown");
    assert_eq!(verse.label, "Take · Verse");
    assert!(verse.detail.contains("4.0 s"), "{}", verse.detail);
    assert!(take(segment(1)).is_none());
}

use super::*;
use domain_store::test_support::SyntheticMere;
use hocket_model::{Edit, Layer, Phrase, PlaybackMode, ProjectBundle, Session};
use std::sync::atomic::AtomicUsize;

fn pair() -> Pair {
    let source = Location::personal(PersonaId::for_master(&[5; 32]));
    let mut destination = source;
    destination.home.0 = "42f23db6-0e84-4ffc-a073-83866c3485c0".parse().unwrap();
    Pair {
        source,
        destination,
        widening: true,
    }
}

fn publish(mere: &SyntheticMere, records: Records) {
    mere.update(Box::new(move |_| Ok(Step::Together(records.clone()))))
        .unwrap();
}

fn fixture() -> Libraries<SyntheticMere> {
    let source = SyntheticMere::default();
    let mut session = Session::new_default();
    let mut history = History::new();
    let mut bodies = vec![];
    for n in 1..=3 {
        let (media, bytes) = encode_media_buffer(&[n as f32 / 4.0; 12], 48_000).unwrap();
        let phrase = Phrase::new(media, 2, session.bpm, n);
        history.commit(
            Edit::AppendLayer {
                track_id: session.tracks[0].id,
                layer: Layer::new(phrase.id),
                phrase,
            },
            &mut session,
            n,
        );
        bodies.push((media, source.store(bytes).unwrap()));
    }
    assert!(history.undo(&mut session));
    assert_eq!(session.phrases.len(), 3);
    let first = session.tracks[0].layers[0];
    session.tracks[0].name = "First\ntrack".into();
    session.tracks[0].layers[1].muted = true;
    session.tracks[1].layers.push(first);
    session.tracks[1].playback_mode = PlaybackMode::SelectOne { active: None };
    let kit = audio_packs::bundled_drum_kit().unwrap();
    let id = kit.definition().patterns.keys().next().unwrap().clone();
    let mut bundle = ProjectBundle::new(session, history);
    bundle.audio_pack = Some(audio_packs::PackSelection::new(kit, &id).unwrap());
    let mut records = Records::default();
    let title = Title {
        name: "Rehearsal".into(),
        named_at_ms: 5,
    };
    projects::put_project(&mut records, &Project { title, bundle }).unwrap();
    for (id, reference) in bodies {
        put_media(&mut records, &media_name(id), reference);
    }
    projects::validate(&records).unwrap();
    publish(&source, records);
    Libraries {
        source,
        destination: SyntheticMere::default(),
        pair: pair(),
    }
}

fn review(libs: &Libraries<SyntheticMere>) -> Plan {
    let catalog = libs.catalog().unwrap();
    assert_eq!(catalog.len(), 1);
    libs.prepare(&catalog[0].key, &[]).unwrap().plan
}

#[test]
fn reviewed_layers_reopen_with_new_identities_audio_and_an_independent_undo_root() {
    let libs = fixture();
    let before = libs.source.head();
    let original = projects::project(&before).unwrap().unwrap().bundle;
    let plan = review(&libs);
    assert_eq!(review(&libs), plan);
    assert_eq!(plan.source_node, Some(project_node(original.session.id)));
    assert_eq!(plan.required.len(), 4);
    assert!(
        plan.required
            .iter()
            .all(|s| !s.chars().any(char::is_control))
    );
    assert!(plan.required.iter().any(|s| s.contains("muted")));
    assert!(plan.required.iter().any(|s| s.contains("inactive")));
    assert_eq!(plan.optional[0].key, KIT);
    let checks = Arc::new(AtomicUsize::default());
    let count = checks.clone();
    let confirmed = libs
        .install(
            &plan,
            Arc::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }),
        )
        .unwrap();
    assert_eq!(checks.load(Ordering::SeqCst), 3); // Two distinct bodies, then the project.
    assert_eq!(libs.source.head(), before);
    let copied = libs.destination.head();
    let id = projects::id(&copied).unwrap();
    assert_ne!(id, original.session.id);
    assert_eq!(confirmed.key, id.to_string());
    assert_eq!(confirmed.node, Some(project_node(id)));
    assert_eq!(media(&copied).count(), 2);
    let mut library = Projects::new(libs.destination.clone(), Arc::new(|| {}));
    let open = library.open(id, "Rehearsal").unwrap();
    let (_, _, loaded) = open.fetch().unwrap();
    assert!(loaded.missing_media.is_empty());
    assert!(loaded.bundle.audio_pack.is_none());
    let ProjectBundle {
        mut session,
        mut history,
        ..
    } = loaded.bundle;
    assert_eq!(history.nodes.len(), 1);
    assert_ne!(history.root, original.history.root);
    assert!(!history.can_undo() && !history.can_redo());
    assert_eq!(session.phrases.len(), 2);
    assert!(
        session
            .phrases
            .keys()
            .all(|id| !original.session.phrases.contains_key(id))
    );
    assert!(
        session
            .tracks
            .iter()
            .zip(&original.session.tracks)
            .all(|(a, b)| a.id != b.id)
    );
    assert_eq!(
        session.tracks[0].layers[0].phrase_id,
        session.tracks[1].layers[0].phrase_id
    );
    assert!(session.tracks[0].layers[1].muted);
    let name = session.tracks[0].name.clone();
    assert_eq!(name, original.session.tracks[0].name);
    history.commit(
        Edit::RenameTrack {
            track_id: session.tracks[0].id,
            from: name.clone(),
            to: "Changed".into(),
        },
        &mut session,
        10,
    );
    assert!(history.undo(&mut session));
    assert_eq!(session.tracks[0].name, name);
    assert_eq!(libs.source.head(), before);
}

#[test]
fn kit_requires_explicit_selection_and_preserves_earlier_project() {
    let libs = fixture();
    let plan = review(&libs);
    let with = libs.prepare(&plan.item.key, &[KIT.into()]).unwrap().plan;
    assert_ne!(plan.version, with.version);
    assert!(libs.prepare(&plan.item.key, &["history".into()]).is_err());
    assert!(
        libs.prepare(&plan.item.key, &[KIT.into(), KIT.into()])
            .is_err()
    );
    let earlier = libs.install(&plan, Arc::new(|| Ok(()))).unwrap();
    let kept = libs.destination.head();
    let next = libs.install(&with, Arc::new(|| Ok(()))).unwrap();
    assert_ne!(earlier.key, next.key);
    let lines = libs.destination.lines().unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].heads[0], kept);
    let project = projects::project(&lines[1].heads[0]).unwrap().unwrap();
    assert_eq!(
        project.bundle.audio_pack,
        projects::project(&libs.source.head())
            .unwrap()
            .unwrap()
            .bundle
            .audio_pack
    );
}

#[test]
fn unavailable_or_mismatched_audio_stops_before_publication() {
    let libs = fixture();
    let plan = review(&libs);
    let mut invalid = libs.source.head();
    let bundle = projects::project(&invalid).unwrap().unwrap().bundle;
    let layer = bundle.session.tracks[0].layers[0];
    let media = bundle.session.phrases[&layer.phrase_id].media;
    let (_, bytes) = encode_media_buffer(&[-0.25; 12], 48_000).unwrap();
    let swapped = libs.source.store(bytes).unwrap();
    let corrupt = libs.source.store(vec![0; 13]).unwrap();
    for wrong in [swapped, corrupt, Value::from(99)] {
        put_media(&mut invalid, &media_name(media), wrong);
        publish(&libs.source, invalid.clone());
        assert!(libs.prepare(&plan.item.key, &[]).is_err());
        assert!(libs.install(&plan, Arc::new(|| Ok(()))).is_err());
        assert!(libs.destination.lines().unwrap().is_empty());
    }
}

#[test]
fn revocation_between_body_writes_or_at_publication_cannot_save_a_project() {
    for denied in 1..=3 {
        let libs = fixture();
        let plan = review(&libs);
        let count = AtomicUsize::default();
        let check = Arc::new(move || {
            if count.fetch_add(1, Ordering::SeqCst) + 1 == denied {
                Err("Withdrawn".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(libs.install(&plan, check).unwrap_err(), "Withdrawn");
        assert!(libs.destination.lines().unwrap().is_empty());
    }
}

#[test]
fn changed_source_target_or_conflicting_heads_require_a_new_review() {
    let mut libs = fixture();
    let mut plan = review(&libs);
    plan.destination.push_str("different");
    assert!(libs.install(&plan, Arc::new(|| Ok(()))).is_err());
    let plan = review(&libs);
    let source = libs.source.clone();
    let (a, b) = source.part();
    let changed = Arc::new(move || {
        let mut records = source.head();
        records.0.get_mut("title").unwrap()["name"] = "Another title".into();
        publish(&source, records);
        Ok(())
    });
    assert!(libs.install(&plan, changed).is_err());
    assert!(libs.install(&plan, Arc::new(|| Ok(()))).is_err());
    assert!(libs.destination.lines().unwrap().is_empty());
    a.meet(&b, Vec::new());
    libs.source = a;
    assert!(libs.prepare(&plan.item.key, &[]).is_err());
}

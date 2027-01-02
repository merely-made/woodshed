use super::*;
use crate::shared::Shared;
use domain_store::{Step, imports::Location, test_support::SyntheticMere};
use listening_records::split;
use music_imports::Libraries;
use personae::PersonaId;
use redshank_model::{FeedEpisodeFacts, FeedSubscription, FeedTranscript, Progress, TimedTarget};
use std::sync::Arc;

const URL: &str = "https://example.test/show.mp3";
const FEED: &str = "https://example.test/feed";

fn episode() -> RedshankModel {
    let mut model = RedshankModel::default();
    let id = ItemId("feed:source".into());
    let resource = FeedTranscript {
        url: "https://example.test/cues.vtt".into(),
        ..Default::default()
    };
    let item = LibraryItem::FeedEpisode {
        id: id.clone(),
        feed_url: FEED.into(),
        guid: "ep1".into(),
        title: "A\nshow".into(),
        source: MediaSource::Cached {
            origin_url: URL.into(),
            representation: Default::default(),
            path: "/private/cache.mp3".into(),
        },
        facts: Box::new(FeedEpisodeFacts {
            transcripts: vec![resource.clone()],
            duration: Some("2:30".into()),
            ..Default::default()
        }),
    };
    model.add_item(item).unwrap();
    model.upsert_subscription(FeedSubscription {
        feed_url: FEED.into(),
        title: "Show".into(),
        ..Default::default()
    });
    model.enqueue(&id).unwrap();
    model.pinned.insert(id.clone());
    model.selected_item = Some(id.clone());
    model
        .set_progress(
            &id,
            Progress {
                position_ms: 17,
                completed: false,
                updated_at_ms: 1,
            },
        )
        .unwrap();
    model.transcripts.insert(
        id.clone(),
        SavedTranscript {
            final_url: resource.url.clone(),
            resource,
            retrieved_at_ms: 2,
            source: "WEBVTT\n\n00:01.000 --> 00:02.000\nWord".into(),
        },
    );
    let note = Annotation {
        id: AnnotationId("note:source".into()),
        body: NoteBody::Text {
            plain_text: "Point".into(),
        },
        created_at_ms: 12,
        target: TimedTarget {
            item_id: id,
            offset_ms: 1_000,
            end_offset_ms: Some(2_000),
            pressed_offset_ms: None,
            fingerprint: None,
            representation: RepresentationReceipt {
                requested_url: Some(URL.into()),
                ..Default::default()
            },
        },
        privacy: NotePrivacy::Shareable,
    };
    model.add_annotation(note).unwrap();
    model
}

fn publish(mere: &SyntheticMere, model: &RedshankModel) {
    let records = split(model, &Records::default()).unwrap().0;
    mere.update(Box::new(move |_| Ok(Step::Together(records.clone()))))
        .unwrap();
}

fn setup(model: &RedshankModel) -> Libraries<SyntheticMere> {
    let source = Location::personal(PersonaId::for_master(&[12; 32]));
    let mut destination = source;
    destination.home.0 = "42f23db6-0e84-4ffc-a073-83866c3485c0".parse().unwrap();
    let libraries = Libraries {
        pair: Pair {
            source,
            destination,
            widening: false,
        },
        source: SyntheticMere::default(),
        destination: SyntheticMere::default(),
    };
    publish(&libraries.source, model);
    libraries
}

fn key(libraries: &Libraries<SyntheticMere>) -> String {
    libraries
        .catalog(&Listening::default())
        .unwrap()
        .remove(0)
        .key
}

fn reopen(mere: &SyntheticMere) -> RedshankModel {
    let root = tempfile::tempdir().unwrap();
    Shared::open(mere.clone(), root.path(), root.path())
        .unwrap()
        .model()
        .unwrap()
}

#[test]
fn independent_episode_reopens_without_subscribing_or_copying_local_state() {
    let source = episode();
    let libraries = setup(&source);
    let original = libraries.source.head();
    let key = key(&libraries);
    let plan = libraries.plan(&Listening::default(), &key, &[]).unwrap();
    assert_eq!(plan.item.title, "A show");
    assert_eq!(plan.optional.len(), 2);
    assert!(plan.required.iter().any(|line| line.contains(URL)));
    let result = libraries
        .install(&Listening::default(), &plan, Arc::new(|| Ok(())))
        .unwrap();
    assert_ne!(result.node, plan.source_node);
    let mut copy = reopen(&libraries.destination);
    assert!(copy.subscriptions.is_empty() && copy.queue.is_empty() && copy.pinned.is_empty());
    assert!(copy.progress.is_empty() && copy.selected_item.is_none());
    assert!(copy.annotations.is_empty() && copy.transcripts.is_empty());
    assert_eq!(copy.library.len(), 1);
    let (id, item) = copy.library.first_key_value().unwrap();
    assert_eq!(result.node, Some(item_node(id)));
    assert_eq!(item.title(), "A\nshow");
    assert!(matches!(item.source(), MediaSource::Enclosure { url } if url == URL));
    assert!(
        matches!(item, LibraryItem::FeedEpisode { facts, .. } if facts.duration.as_deref() == Some("2:30"))
    );
    assert_eq!(libraries.source.head(), original);
    // A later feed refresh cannot replace an independent copy.
    assert!(
        copy.upsert_feed_item(source.library.into_values().next().unwrap())
            .unwrap()
    );
    assert_eq!(copy.library.len(), 2);
}

#[test]
fn selected_note_and_transcript_retarget_without_overwriting_existing_work() {
    let source = episode();
    let libraries = setup(&source);
    publish(&libraries.destination, &source);
    let before = libraries.destination.head();
    let key = key(&libraries);
    let plain = libraries.plan(&Listening::default(), &key, &[]).unwrap();
    let repeated = vec![TRANSCRIPT.to_owned(), TRANSCRIPT.to_owned()];
    assert!(
        libraries
            .plan(&Listening::default(), &key, &repeated)
            .is_err()
    );
    let mut choices: Vec<_> = plain.optional.iter().map(|o| o.key.clone()).collect();
    choices.sort();
    let plan = libraries
        .plan(&Listening::default(), &key, &choices)
        .unwrap();
    assert_eq!(choices, plan.selected);
    assert_ne!(plain.version, plan.version);
    let result = libraries
        .install(&Listening::default(), &plan, Arc::new(|| Ok(())))
        .unwrap();
    let records = libraries.destination.head();
    assert!(
        before
            .0
            .iter()
            .all(|(key, value)| records.0.get(key) == Some(value))
    );
    let copy = reopen(&libraries.destination);
    assert_eq!(copy.library.len(), 2);
    let id = copy
        .library
        .keys()
        .find(|id| item_node(id) == result.key)
        .unwrap();
    assert_eq!(copy.transcripts.get(id), source.transcripts.values().next());
    let note = copy
        .annotations
        .values()
        .find(|note| &note.target.item_id == id)
        .unwrap();
    let old = source.annotations.values().next().unwrap();
    assert_ne!(note.id, old.id);
    assert_eq!(note.target.offset_ms, old.target.offset_ms);
    assert_eq!(note.body, old.body);
}

#[test]
fn missing_cues_repeated_extras_and_credentials_cannot_cross_the_review() {
    let mut source = episode();
    source
        .transcripts
        .values_mut()
        .next()
        .unwrap()
        .source
        .clear();
    let libraries = setup(&source);
    let key = key(&libraries);
    libraries.plan(&Listening::default(), &key, &[]).unwrap();
    assert!(
        libraries
            .plan(&Listening::default(), &key, &[TRANSCRIPT.into()])
            .is_err()
    );
    assert!(
        libraries
            .plan(&Listening::default(), &key, &["unrecognized".into()])
            .is_err()
    );
    let mut changed = episode();
    let item = changed.library.values_mut().next().unwrap();
    item.replace_source(MediaSource::Enclosure {
        url: "https://name:password@example.test/secret".into(),
    });
    publish(&libraries.source, &changed);
    assert!(libraries.plan(&Listening::default(), &key, &[]).is_err());
    assert!(libraries.destination.versions().is_empty());
}

#[test]
fn fresh_direct_urls_respect_revocation_source_changes_and_unsettled_destinations() {
    let mut source = RedshankModel::default();
    source
        .add_item(LibraryItem::DirectAudio {
            id: ItemId("direct:url".into()),
            title: "Direct".into(),
            source: MediaSource::Enclosure { url: URL.into() },
        })
        .unwrap();
    let libraries = setup(&source);
    let key = key(&libraries);
    let plan = libraries.plan(&Listening::default(), &key, &[]).unwrap();
    assert!(
        libraries
            .install(
                &Listening::default(),
                &plan,
                Arc::new(|| Err("revoked".into()))
            )
            .is_err()
    );
    assert!(libraries.destination.versions().is_empty());
    source
        .library
        .values_mut()
        .next()
        .unwrap()
        .replace_source(MediaSource::Enclosure {
            url: "https://example.test/updated.mp3".into(),
        });
    publish(&libraries.source, &source);
    let approved = Arc::new(|| Ok(()));
    assert!(
        libraries
            .install(&Listening::default(), &plan, approved.clone())
            .is_err()
    );
    let new = libraries.plan(&Listening::default(), &key, &[]).unwrap();
    libraries
        .install(&Listening::default(), &new, approved)
        .unwrap();
    let destination = reopen(&libraries.destination);
    assert_eq!(destination.library.len(), 1);
    let other = SyntheticMere::default();
    libraries.destination.meet(&other, vec![]);
    assert!(libraries.plan(&Listening::default(), &key, &[]).is_err());
}

#[test]
fn private_notes_need_a_selected_option_and_an_unwidened_audience() {
    let mut source = episode();
    source.annotations.values_mut().next().unwrap().privacy = NotePrivacy::Private;
    let mut libraries = setup(&source);
    let owner = Listening::default();
    let item = key(&libraries);
    let comparison = libraries.plan(&owner, &item, &[]).unwrap();
    let option = comparison
        .optional
        .iter()
        .find(|i| i.title.contains("Private text"))
        .unwrap()
        .key
        .clone();
    assert!(comparison.selected.is_empty());
    let selected = libraries
        .plan(&owner, &item, std::slice::from_ref(&option))
        .unwrap();
    libraries.pair.widening = true;
    let wider = libraries.plan(&owner, &item, &[]).unwrap();
    assert!(wider.required.iter().any(|line| line.contains("Shareable")));
    assert!(!wider.optional.iter().any(|i| i.key == option));
    assert!(
        libraries
            .install(&owner, &selected, Arc::new(|| Ok(())))
            .is_err()
    );
    assert!(libraries.destination.versions().is_empty());
    libraries.pair.widening = false;
    libraries
        .install(&owner, &selected, Arc::new(|| Ok(())))
        .unwrap();
    let copy = reopen(&libraries.destination);
    assert_eq!(
        copy.annotations.values().next().unwrap().privacy,
        NotePrivacy::Private
    );
}

fn audio_file(root: &std::path::Path) -> (std::path::PathBuf, NoteBody) {
    let note = crate::voice::write_blob(&root.join("voice"), 8_000, &[0.0; 800]).unwrap();
    let NoteBody::Audio { blob_id, .. } = &note else {
        unreachable!()
    };
    (
        crate::voice::LocalVoiceCapture::blob_path(root, blob_id).unwrap(),
        note,
    )
}

#[test]
fn local_audio_reopens_without_the_original_device_and_host_audio_can_be_copied_again() {
    let root = tempfile::tempdir().unwrap();
    let (path, _) = audio_file(root.path());
    let bytes = std::fs::read(&path).unwrap();
    let mut source = RedshankModel::default();
    let local = crate::arrivals::local_identity(&path).unwrap();
    source
        .add_item(LibraryItem::LocalAudio {
            id: local.clone(),
            title: "Track".into(),
            source: MediaSource::Local {
                path: path.to_str().unwrap().into(),
            },
        })
        .unwrap();
    let owner = Listening {
        root: root.path().to_owned(),
    };
    let libraries = setup(&source);
    let library = root
        .path()
        .join("personas")
        .join(libraries.pair.source.persona.as_uuid().to_string());
    let item = key(&libraries);
    assert!(libraries.plan(&owner, &item, &[]).is_err());
    let store = Shared::open(libraries.source.clone(), &library, &library).unwrap();
    store.keep(&source).unwrap();
    let review = libraries.plan(&owner, &item, &[]).unwrap();
    assert!(review.required.iter().any(|i| i.contains("Transfer")));
    assert!(
        libraries
            .install(&owner, &review, Arc::new(|| Err("revoked".into())))
            .is_err()
    );
    std::fs::write(&path, b"changed").unwrap();
    assert!(
        libraries
            .install(&owner, &review, Arc::new(|| Ok(())))
            .is_err()
    );
    assert!(libraries.destination.versions().is_empty());
    std::fs::write(&path, &bytes).unwrap();
    let result = libraries
        .install(&owner, &review, Arc::new(|| Ok(())))
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    let copy = reopen(&libraries.destination);
    let held = copy.library.values().next().unwrap();
    assert_ne!(held.id(), &local);
    let MediaSource::HostBlob { id } = held.source() else {
        unreachable!()
    };
    assert_eq!(reader(libraries.destination.clone())(id).unwrap(), bytes);
    let mut missing = libraries.destination.head();
    missing.0.retain(|name, _| !name.starts_with("audio/"));
    assert!(validate(&missing).is_err());
    let mut orphaned = libraries.destination.head();
    orphaned.0.retain(|name, _| !name.starts_with("item/"));
    assert!(validate(&orphaned).is_err());
    assert!(reader(libraries.source.clone())(id).is_err());
    let next = Libraries {
        pair: Pair {
            source: libraries.pair.destination,
            destination: libraries.pair.source,
            widening: false,
        },
        source: libraries.destination,
        destination: libraries.source,
    };
    let review = next.plan(&owner, &result.key, &[]).unwrap();
    next.install(&owner, &review, Arc::new(|| Ok(()))).unwrap();
    assert_eq!(reader(next.destination.clone())(id).unwrap(), bytes);
    let records = next.destination.head();
    assert_eq!(
        split(&reopen(&next.destination), &records)
            .unwrap()
            .0
            .of("audio")
            .count(),
        1
    );
}

#[test]
fn voice_is_optional_but_a_chosen_note_must_reopen_with_exact_verified_audio() {
    let root = tempfile::tempdir().unwrap();
    let (path, note) = audio_file(root.path());
    let bytes = std::fs::read(&path).unwrap();
    let mut model = episode();
    model.annotations.values_mut().next().unwrap().body = note.clone();
    let libraries = setup(&model);
    let item = key(&libraries);
    let owner = Listening::default();
    let review = libraries.plan(&owner, &item, &[]).unwrap();
    let choice = [review
        .optional
        .iter()
        .find(|i| i.title.contains("voice"))
        .unwrap()
        .key
        .clone()];
    assert!(libraries.plan(&owner, &item, &choice).is_err());
    let NoteBody::Audio { blob_id, .. } = &note else {
        unreachable!()
    };
    let mut records = libraries.source.head();
    listening_records::put_voice(
        &mut records,
        blob_id,
        libraries.source.store(bytes.clone()).unwrap(),
    )
    .unwrap();
    libraries
        .source
        .update(Box::new(move |_| Ok(Step::Together(records.clone()))))
        .unwrap();
    let choice = libraries.plan(&owner, &item, &choice).unwrap();
    libraries
        .install(&owner, &choice, Arc::new(|| Ok(())))
        .unwrap();
    let copy = reopen(&libraries.destination);
    let body = &copy.annotations.values().next().unwrap().body;
    assert_eq!(
        audio::voice(&libraries.destination, &libraries.destination.head(), body).unwrap(),
        bytes
    );
}

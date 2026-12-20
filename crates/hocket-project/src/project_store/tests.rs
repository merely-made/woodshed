use hocket_model::{Edit, History, Layer, Phrase, Session};
use muniment::{Backend, MemoryBackend};
use pollster::block_on;

use super::*;

fn bundle_with_one_layer(store: &mut InMemoryStore) -> ProjectBundle {
    let mut session = Session::new_default();
    let mut history = History::new();
    let media = store.put(&[0.25, -0.5, 0.75], 48_000);
    let phrase = Phrase::new(media, session.bars_per_phrase, session.bpm, 1);
    let layer = Layer::new(phrase.id);
    let track_id = session.tracks[0].id;
    history.commit(
        Edit::AppendLayer {
            track_id,
            phrase,
            layer,
        },
        &mut session,
        1,
    );
    ProjectBundle::new(session, history)
}

#[test]
fn invalid_save_and_load_leave_existing_archive_bytes_intact() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend.clone());
        let mut media = InMemoryStore::new();
        let valid = bundle_with_one_layer(&mut media);
        project.save(&valid, &media).await.unwrap();
        let keys = backend.list("").await.unwrap();
        let mut before = Vec::new();
        for key in &keys {
            before.push((key.clone(), backend.get(key).await.unwrap()));
        }
        let mut invalid = ProjectBundle::new(Session::new_default(), History::new());
        invalid.history.head = hocket_model::NodeId::new();
        assert!(matches!(
            project.save(&invalid, &InMemoryStore::new()).await,
            Err(ProjectStoreError::Manifest(PersistenceError::History(_)))
        ));
        assert_eq!(backend.list("").await.unwrap(), keys);
        for (key, bytes) in &before {
            assert_eq!(backend.get(key).await.unwrap(), *bytes);
        }
        let corrupt = cbor_core::Value::serialized(&invalid).unwrap().encode();
        backend.put(MANIFEST_KEY, &corrupt).await.unwrap();
        assert!(matches!(
            project.load().await,
            Err(ProjectStoreError::Manifest(PersistenceError::History(_)))
        ));
        assert_eq!(backend.get(MANIFEST_KEY).await.unwrap(), Some(corrupt));
        for (key, bytes) in before {
            if key != MANIFEST_KEY {
                assert_eq!(backend.get(&key).await.unwrap(), bytes);
            }
        }
    });
}

#[test]
fn save_and_load_round_trip_manifest_and_media() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend.clone());
        let mut media = InMemoryStore::new();
        let bundle = bundle_with_one_layer(&mut media);

        project.save(&bundle, &media).await.unwrap();
        let loaded = project.load().await.unwrap();

        assert_eq!(loaded.bundle, bundle);
        assert!(loaded.missing_media.is_empty());
        let reference = loaded.bundle.session.phrases.values().next().unwrap().media;
        assert_eq!(
            loaded.media.get(&reference).unwrap().samples,
            vec![0.25, -0.5, 0.75]
        );
        assert!(backend.get(MANIFEST_KEY).await.unwrap().is_some());
    });
}

#[test]
fn save_uses_human_friendly_entry_names() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend.clone());
        let mut media = InMemoryStore::new();
        let bundle = bundle_with_one_layer(&mut media);

        project.save(&bundle, &media).await.unwrap();

        let reference = bundle.session.phrases.values().next().unwrap().media;
        let mut keys = backend.list("").await.unwrap();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "manifest.cbor".to_string(),
                media_key(reference),
                "meta.json".to_string(),
            ]
        );
        assert!(media_key(reference).starts_with("media/"));
        assert!(media_key(reference).ends_with(".wv"));

        let wv = backend.get(&media_key(reference)).await.unwrap().unwrap();
        assert_eq!(&wv[..4], b"wvpk");

        let meta = backend.get("meta.json").await.unwrap().unwrap();
        let meta = String::from_utf8(meta).unwrap();
        assert!(
            meta.contains("\"format\": \"hocket-project\""),
            "meta.json: {meta}"
        );
    });
}

#[test]
fn save_rejects_manifest_that_references_missing_media() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend);
        let mut populated = InMemoryStore::new();
        let bundle = bundle_with_one_layer(&mut populated);
        let empty = InMemoryStore::new();

        let error = project.save(&bundle, &empty).await.unwrap_err();
        assert!(matches!(error, ProjectStoreError::MissingMedia(_)));
    });
}

#[test]
fn load_keeps_project_when_a_media_blob_is_missing() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend.clone());
        let mut media = InMemoryStore::new();
        let bundle = bundle_with_one_layer(&mut media);
        backend
            .put(MANIFEST_KEY, &bundle.to_bytes().unwrap())
            .await
            .unwrap();

        let loaded = project.load().await.unwrap();
        assert_eq!(loaded.bundle, bundle);
        assert_eq!(loaded.missing_media.len(), 1);
        assert!(loaded.media.is_empty());
    });
}

#[test]
fn corrupt_media_is_rejected() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend.clone());
        let mut media = InMemoryStore::new();
        let bundle = bundle_with_one_layer(&mut media);
        let reference = bundle.session.phrases.values().next().unwrap().media;
        backend
            .put(MANIFEST_KEY, &bundle.to_bytes().unwrap())
            .await
            .unwrap();
        backend
            .put(&media_key(reference), b"not audio")
            .await
            .unwrap();

        let loaded = project.load().await.unwrap();
        assert_eq!(loaded.unreadable_media, BTreeSet::from([reference]));
        assert!(loaded.missing_media.is_empty());
        assert!(loaded.media.is_empty());
        assert_eq!(loaded.unavailable_media(), BTreeSet::from([reference]));
    });
}

#[test]
fn repair_heals_a_corrupt_existing_media_blob() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend.clone());
        let mut media = InMemoryStore::new();
        let bundle = bundle_with_one_layer(&mut media);
        let reference = bundle.session.phrases.values().next().unwrap().media;
        backend
            .put(&media_key(reference), b"not audio")
            .await
            .unwrap();

        project.save(&bundle, &media).await.unwrap();
        assert_eq!(project.load().await.unwrap().unreadable_media.len(), 1);
        assert_eq!(project.repair_media(&media, &bundle).await.unwrap(), 1);
        assert_eq!(project.repair_media(&media, &bundle).await.unwrap(), 0);

        let loaded = project.load().await.unwrap();
        assert!(loaded.missing_media.is_empty());
        assert_eq!(loaded.bundle, bundle);
    });
}

#[test]
fn save_prunes_media_the_new_project_no_longer_references() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend.clone());

        let mut media_a = InMemoryStore::new();
        let bundle_a = bundle_with_one_layer(&mut media_a);
        let reference_a = bundle_a.session.phrases.values().next().unwrap().media;
        project.save(&bundle_a, &media_a).await.unwrap();

        let mut media_b = InMemoryStore::new();
        let mut session = Session::new_default();
        let mut history = History::new();
        let media = media_b.put(&[0.1, -0.2, 0.3], 44_100);
        let phrase = Phrase::new(media, session.bars_per_phrase, session.bpm, 2);
        let layer = Layer::new(phrase.id);
        let track_id = session.tracks[0].id;
        history.commit(
            Edit::AppendLayer {
                track_id,
                phrase,
                layer,
            },
            &mut session,
            2,
        );
        let bundle_b = ProjectBundle::new(session, history);
        project.save(&bundle_b, &media_b).await.unwrap();

        assert!(
            backend
                .get(&media_key(reference_a))
                .await
                .unwrap()
                .is_none()
        );
        let media_keys = backend.list(MEDIA_PREFIX).await.unwrap();
        assert_eq!(media_keys.len(), 1, "only project B's media remains");
    });
}

fn append_take(bundle: &mut ProjectBundle, media: MediaRef, now: u64) {
    let session = &mut bundle.session;
    let phrase = Phrase::new(media, session.bars_per_phrase, session.bpm, now);
    let layer = Layer::new(phrase.id);
    let track_id = session.tracks[0].id;
    bundle.history.commit(
        Edit::AppendLayer {
            track_id,
            phrase,
            layer,
        },
        session,
        now,
    );
}

fn puts(writes: &[WriteOp]) -> Vec<&str> {
    writes
        .iter()
        .filter_map(|op| match op {
            WriteOp::Put { key, .. } if key.starts_with(MEDIA_PREFIX) => Some(key.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn plan_save_skips_existing_media_keys() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend.clone());
        let mut media = InMemoryStore::new();
        let mut bundle = bundle_with_one_layer(&mut media);
        project.save(&bundle, &media).await.unwrap();
        let first = bundle.session.phrases.values().next().unwrap().media;
        backend.put(&media_key(first), b"trusted").await.unwrap();
        let second = media.put(&[0.5, 0.5], 48_000);
        append_take(&mut bundle, second, 2);
        let writes = project
            .plan_save(&bundle, &media, &BTreeMap::new(), &BTreeSet::new())
            .await
            .unwrap();
        assert_eq!(puts(&writes), vec![media_key(second).as_str()]);
        assert!(!writes.iter().any(|op| matches!(op, WriteOp::Delete { .. })));
        assert!(backend.get(&media_key(second)).await.unwrap().is_none());
    });
}

#[test]
fn plan_save_uses_pre_encoded_bytes() {
    block_on(async {
        let project = ProjectStore::new(MemoryBackend::new());
        let mut media = InMemoryStore::new();
        let bundle = bundle_with_one_layer(&mut media);
        let reference = bundle.session.phrases.values().next().unwrap().media;
        let (encoded_ref, _) = encode_media_buffer(&[0.25, -0.5, 0.75], 48_000).unwrap();
        assert_eq!(encoded_ref, reference);
        let pre = BTreeMap::from([(reference, b"pre-encoded".to_vec())]);
        let writes = project
            .plan_save(&bundle, &media, &pre, &BTreeSet::new())
            .await
            .unwrap();
        assert!(writes.iter().any(|op| matches!(op,
            WriteOp::Put { key, value } if *key == media_key(reference) && value == b"pre-encoded")));
    });
}

#[test]
fn plan_save_prunes_unreferenced_media() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend.clone());
        backend.put("media/stale.wv", b"old").await.unwrap();
        let mut media = InMemoryStore::new();
        let bundle = bundle_with_one_layer(&mut media);
        let writes = project
            .plan_save(&bundle, &media, &BTreeMap::new(), &BTreeSet::new())
            .await
            .unwrap();
        assert!(writes.iter().any(|op| matches!(op,
            WriteOp::Delete { key } if key == "media/stale.wv")));
    });
}

#[test]
fn plan_save_keeps_already_missing_media_without_blocking_new_takes() {
    block_on(async {
        let backend = MemoryBackend::new();
        let project = ProjectStore::new(backend.clone());
        let mut populated = InMemoryStore::new();
        let mut bundle = bundle_with_one_layer(&mut populated);
        let lost = bundle.session.phrases.values().next().unwrap().media;
        backend.put(&media_key(lost), b"damaged").await.unwrap();
        let mut media = InMemoryStore::new();
        let fresh = media.put(&[0.1, 0.2], 48_000);
        append_take(&mut bundle, fresh, 2);

        let refused = project
            .plan_save(&bundle, &media, &BTreeMap::new(), &BTreeSet::new())
            .await
            .unwrap_err();
        assert!(
            matches!(refused, ProjectStoreError::MissingMedia(m) if m == BTreeSet::from([lost]))
        );

        let allowed = BTreeSet::from([lost]);
        let writes = project
            .plan_save(&bundle, &media, &BTreeMap::new(), &allowed)
            .await
            .unwrap();
        assert_eq!(puts(&writes), vec![media_key(fresh).as_str()]);
        assert!(!writes.iter().any(|op| matches!(op, WriteOp::Delete { .. })));

        let ghost = MediaRef([9; 32]);
        append_take(&mut bundle, ghost, 3);
        assert!(
            project
                .plan_save(&bundle, &media, &BTreeMap::new(), &allowed)
                .await
                .is_err()
        );
    });
}

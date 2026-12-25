use super::*;
use mere_records::changes::judged_over;
use mere_records::keyed::Conflict;
use mere_test_surface::Surface;
use redshank_model::{AnnotationId, CaptureAnchor, FeedEpisodeFacts, NotePrivacy};
use serde_json::json;

const FEED: &str = "https://example.test/feed.xml";
const URL: &str = "https://example.test/one.mp3";

fn id(name: &str) -> ItemId {
    ItemId(name.into())
}

fn note(name: &str, item: &str, body: NoteBody) -> Annotation {
    Annotation {
        id: AnnotationId(name.into()),
        target: CaptureAnchor {
            item_id: id(item),
            offset_ms: 1_000,
            end_offset_ms: None,
            pressed_offset_ms: None,
            representation: RepresentationReceipt::default(),
            fingerprint: None,
        },
        body,
        created_at_ms: 5,
        privacy: NotePrivacy::Private,
    }
}

fn text(plain_text: &str) -> NoteBody {
    NoteBody::Text {
        plain_text: plain_text.into(),
    }
}

fn progress(position_ms: u64, updated_at_ms: u64) -> Progress {
    Progress {
        position_ms,
        completed: false,
        updated_at_ms,
    }
}

fn listener() -> RedshankModel {
    let mut model = RedshankModel::default();
    let episode = LibraryItem::FeedEpisode {
        id: id("episode/one"),
        feed_url: FEED.into(),
        guid: "one".into(),
        title: "One".into(),
        source: MediaSource::Cached {
            path: r"C:\cache\one".into(),
            origin_url: URL.into(),
            representation: Box::default(),
        },
        facts: Box::new(FeedEpisodeFacts::default()),
    };
    let take = LibraryItem::LocalAudio {
        id: id("local"),
        title: "Take".into(),
        source: MediaSource::Local {
            path: r"C:\Users\someone\take.wav".into(),
        },
    };
    model.add_item(episode).unwrap();
    model.add_item(take).unwrap();
    model.upsert_subscription(FeedSubscription {
        feed_url: FEED.into(),
        title: "Feed".into(),
        last_refreshed_ms: Some(9),
        ..Default::default()
    });
    model.enqueue(&id("local")).unwrap();
    model.enqueue(&id("episode/one")).unwrap();
    model.toggle_pin(&id("local")).unwrap();
    model.selected_item = Some(id("local"));
    model.set_progress(&id("local"), progress(10, 1)).unwrap();
    model
        .add_annotation(note("a", "local", text("First")))
        .unwrap();
    model.record_listening_session(ListeningSession {
        item_id: id("local"),
        start_ms: 0,
        stop_ms: 10,
        started_at_ms: 1,
        ended_at_ms: 2,
        completed: false,
    });
    model.settings.volume_percent = 33;
    model.settings.reaction_offset_ms = 700;
    model
}

fn parts(model: &RedshankModel) -> (Records, Device) {
    split(model, &Records::default()).unwrap()
}

fn changed(base: &Records, change: impl FnOnce(&mut RedshankModel)) -> Records {
    let mut model = join(base, &Device::default()).unwrap();
    change(&mut model);
    split(&model, base).unwrap().0
}

fn both_ways(base: &Records, ours: &Records, theirs: &Records) -> Result<Records, Conflict> {
    let shared = std::slice::from_ref(base);
    let merged = Listening.merge(shared, ours, theirs);
    assert_eq!(merged, Listening.merge(shared, theirs, ours));
    merged
}

#[test]
fn a_library_round_trips_and_the_device_keeps_its_paths_and_levels() {
    let model = listener();
    let (records, device) = parts(&model);
    let mut graph = Surface::default();
    write(&mut graph, &records).unwrap();
    let held = read(&graph).unwrap();
    assert_eq!(join(&held, &device).unwrap(), model);
    let shown = held.canonical();
    for local in [
        "someone",
        "cache",
        "settings/volume",
        "last_refreshed_ms\":9",
    ] {
        assert!(!shown.contains(local), "{local} left the device");
    }
    let elsewhere = join(&held, &Device::default()).unwrap();
    assert_eq!(elsewhere.settings.reaction_offset_ms, 700);
    assert_eq!(elsewhere.settings.volume_percent, 80);
    let source = elsewhere.library[&id("episode/one")].source();
    assert_eq!(*source, MediaSource::Enclosure { url: URL.into() });
    assert_eq!(split(&elsewhere, &held).unwrap().0, held);
}

#[test]
fn listening_on_two_devices_joins() {
    let (base, _) = parts(&listener());
    let ours = changed(&base, |model| {
        model.set_progress(&id("local"), progress(90, 8)).unwrap();
        model.dequeue(&id("local")).unwrap();
        model
            .add_annotation(note("b", "local", text("Mine")))
            .unwrap();
    });
    let theirs = changed(&base, |model| {
        model.set_progress(&id("local"), progress(50, 9)).unwrap();
        model.reorder_queue(0, 1).unwrap();
        model
            .add_annotation(note("c", "local", text("Yours")))
            .unwrap();
    });
    let merged = both_ways(&base, &ours, &theirs).unwrap();
    let merged = join(&merged, &Device::default()).unwrap();
    assert_eq!(merged.progress[&id("local")], progress(50, 9));
    assert_eq!(merged.queue, [id("episode/one")]);
    assert_eq!(merged.annotations.len(), 3);
}

#[test]
fn one_note_edited_twice_waits_for_a_choice() {
    let (base, _) = parts(&listener());
    let edit = |words: &str| {
        changed(&base, |model| {
            let id = AnnotationId("a".into());
            model.update_text_annotation(&id, words.into()).unwrap();
        })
    };
    let clash = both_ways(&base, &edit("Mine"), &edit("Yours"));
    assert_eq!(clash, Err(Conflict::Records(["note/a".to_owned()].into())));
}

#[test]
fn a_removed_recording_takes_its_place_with_it_but_never_a_new_note() {
    let (base, _) = parts(&listener());
    let removed = changed(&base, |model| {
        model.remove_item(&id("local")).unwrap();
        model.listening_sessions.clear();
    });
    let played = changed(&base, |model| {
        model.set_progress(&id("local"), progress(90, 8)).unwrap();
    });
    let merged = both_ways(&base, &removed, &played).unwrap();
    assert_eq!(merged, removed);
    let noted = changed(&base, |model| {
        model
            .add_annotation(note("b", "local", text("Mine")))
            .unwrap();
    });
    let clash = both_ways(&base, &removed, &noted);
    assert!(matches!(clash, Err(Conflict::Together(_))));
}

#[test]
fn a_voice_note_keeps_its_audio_reference_until_the_note_goes() {
    let mut model = listener();
    let body = NoteBody::Audio {
        blob_id: "voice:ab12".into(),
        media_type: "audio/wav".into(),
        duration_ms: 5,
    };
    model.add_annotation(note("voice", "local", body)).unwrap();
    let (mut records, device) = parts(&model);
    validate(&records).unwrap();
    assert_eq!(voices(&records).unwrap(), [("voice:ab12".into(), None)]);
    put_voice(&mut records, "voice:ab12", json!({"hash": "x"})).unwrap();
    validate(&records).unwrap();
    assert_eq!(split(&model, &records).unwrap(), (records.clone(), device));
    let held = voices(&records).unwrap();
    assert_eq!(held, [("voice:ab12".into(), Some(json!({"hash": "x"})))]);
    let without = changed(&records, |model| {
        model.annotations.remove(&AnnotationId("voice".into()));
    });
    assert!(!without.0.keys().any(|key| key.starts_with("voice/")));
    assert_eq!(both_ways(&records, &without, &records).unwrap(), without);
}

#[test]
fn a_record_that_does_not_belong_is_refused() {
    let (records, _) = parts(&listener());
    let with = |key: &str, body: Value| {
        let mut records = records.clone();
        records.0.insert(key.into(), body);
        validate(&records)
    };
    let stray = json!({"of": "gone", "value": true});
    assert!(with("pin/gone", stray.clone()).is_err());
    assert!(with("pin/local", stray).is_err());
    assert!(with("settings/volume_percent", json!(5)).is_err());
    assert!(with("unheard/of", json!(5)).is_err());
    assert!(with("queue", json!(["local", "local"])).is_err());
}

#[test]
fn a_save_is_judged_by_what_it_changes() {
    let mut model = listener();
    let audio = |blob: &str| NoteBody::Audio {
        blob_id: blob.into(),
        media_type: "audio/wav".into(),
        duration_ms: 1,
    };
    model
        .add_annotation(note("b", "local", audio("blob")))
        .unwrap();
    let (mut held, _) = parts(&model);
    put_voice(&mut held, "blob", json!({ "at": 1 })).unwrap();
    validate(&held).unwrap();
    let mut other = Records::default();
    put(&mut other, "voice", "nobody", &json!({ "at": 2 })).unwrap();
    put(
        &mut other,
        "note",
        "c",
        &note("c", "episode/one", audio("blob")),
    )
    .unwrap();
    put(
        &mut other,
        "note",
        "b",
        &note("b", "local", text("Not spoken")),
    )
    .unwrap();
    put(&mut other, "pin", "episode/one", &true).unwrap();
    put(&mut other, "progress", "episode/one", &progress(3, 4)).unwrap();
    other.0.insert("queue".into(), json!(["local"]));
    other.0.insert("settings/volume_percent".into(), json!(3));
    other.0.insert("draft".into(), json!(3));
    let pool = [held.clone(), other];
    let accepted = judged_over(&VOCABULARY, &Listening, &held, &pool, 1_500);
    assert!(accepted > 100 && accepted < 1_400, "{accepted}");
}

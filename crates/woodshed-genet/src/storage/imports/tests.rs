use super::*;
use domain_store::{Step, imports::Location, test_support::SyntheticMere};
use music_imports::Libraries;
use personae::PersonaId;
use std::sync::Arc;
use woodshedding::{
    identity::{CardId, LineId, VersionId},
    passage::{Attack, Binding, Event, Line, Note, Part, Span, Transition, Version},
    rehearsal::ListeningPhrase,
};

const OWNER: Practice = Practice { device: None };

pub(in crate::storage) fn score() -> Set {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../support/scene-editing/progression-set.json"
    ))
    .unwrap();
    let mut set: Set = serde_json::from_value(fixture["set"].clone()).unwrap();
    set.transitions.push(Transition {
        pair: woodshedding::passage::Pair {
            from: set.cards[0].id,
            to: set.cards[1].id,
        },
        versions: vec![Version {
            id: VersionId(8),
            name: "Skip".into(),
            grid: 4,
            span: Span::Fit { tail: 1, head: 1 },
            replace_all: false,
            lines: vec![Line {
                id: LineId(9),
                binding: Binding::Pitch,
                part: Part::String(0),
                events: vec![Event {
                    at: 0,
                    length: 1,
                    note: Note::Rest,
                    attack: Attack::Pick,
                }],
            }],
        }],
        selected: Some(VersionId(8)),
    });
    set
}

fn session(set: Set) -> Records {
    let mut session = PersistedSession {
        working_sets: WorkingSets::default(),
        ..Default::default()
    };
    session
        .retained_sets
        .save_snapshot_from(&set, "Study", session.working_sets.active_id);
    let text = session.into_local_checkpoint().unwrap();
    records::save(&Records::default(), Slot::Session, &text)
        .unwrap()
        .records
}

fn publish(mere: &SyntheticMere, records: Records) {
    mere.update(Box::new(move |_| Ok(Step::Together(records.clone()))))
        .unwrap();
}

fn fixture(set: Set) -> Libraries<SyntheticMere> {
    let source = Location::personal(PersonaId::for_master(&[56; 32]));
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
    publish(&libraries.source, session(set));
    libraries
}

fn key(libraries: &Libraries<SyntheticMere>) -> String {
    libraries.catalog(&OWNER).unwrap().remove(0).key
}

fn reopen(mere: &SyntheticMere) -> PersistedSession {
    let text = records::load(&mere.head(), Slot::Session, None)
        .unwrap()
        .unwrap();
    decode_session(&text).unwrap().session
}

pub(in crate::storage) fn over_resident(
    root: &std::path::Path,
    resident: &domain_store::Resident,
    source: Location,
    destination: Location,
) {
    let endpoint = &resident.endpoint;
    let owner = Practice {
        device: Some((
            root.to_owned(),
            domain_store::Resident {
                shared_root: resident.shared_root.clone(),
                endpoint: endpoint.clone(),
                vault_dir: resident.vault_dir.clone(),
            },
        )),
    };
    let at = |location: Location| {
        domain_store::Attached::open_in(
            &attached::music(),
            endpoint.clone(),
            location.persona,
            location.home,
            None,
        )
        .unwrap()
    };
    let libraries = Libraries {
        pair: Pair {
            source,
            destination,
            widening: false,
        },
        source: at(source),
        destination: at(destination),
    };
    let entry = libraries
        .catalog(&owner)
        .unwrap()
        .into_iter()
        .find(|item| item.title.starts_with("Kept"))
        .unwrap();
    assert!(entry.title.contains("review a portable passage"));
    let plan = libraries.plan(&owner, &entry.key, &[]).unwrap();
    assert!(
        plan.required
            .iter()
            .any(|text| text.contains("arrangement"))
    );
    let refused = libraries.install(&owner, &plan, Arc::new(|| Err("withdrawn".into())));
    assert!(refused.unwrap_err().contains("withdrawn"));
    let saved = libraries
        .install(&owner, &plan, Arc::new(|| Ok(())))
        .unwrap();
    assert_ne!(saved.node, plan.source_node);
    assert!(
        libraries
            .install(&owner, &plan, Arc::new(|| Ok(())))
            .is_err()
    );

    let entry = libraries
        .catalog(&owner)
        .unwrap()
        .into_iter()
        .find(|e| e.title.contains("Card 1 · device take"))
        .expect("The review names the Card kept only on this device");
    let preview = libraries.plan(&owner, &entry.key, &[]).unwrap();
    assert!(preview.selected.is_empty());
    assert_eq!(preview.optional.len(), 1);
    let approved = libraries
        .plan(&owner, &entry.key, &[preview.optional[0].key.clone()])
        .unwrap();
    assert_ne!(approved.version, preview.version);
    libraries
        .install(&owner, &approved, Arc::new(|| Ok(())))
        .unwrap();
}

#[test]
fn arrangement_reopens_with_fresh_dependencies_without_replacing_an_active_practice() {
    let original = score();
    let libraries = fixture(original.clone());
    let source = libraries.source.head();
    let previous = session(score());
    publish(&libraries.destination, previous.clone());
    let key = key(&libraries);
    let plan = libraries.plan(&OWNER, &key, &[]).unwrap();
    assert_eq!(plan, libraries.plan(&OWNER, &key, &[]).unwrap());
    assert!(
        plan.required
            .iter()
            .any(|line| line.contains("arrangement"))
    );
    let result = libraries
        .install(&OWNER, &plan, Arc::new(|| Ok(())))
        .unwrap();
    assert_ne!(result.key, key);
    assert_eq!(result.node, Some(copies::node(&result.key)));
    assert_ne!(result.node, plan.source_node);
    assert_eq!(source, libraries.source.head());
    let after = libraries.destination.head();
    assert!(
        previous
            .0
            .iter()
            .all(|(key, value)| after.0.get(key) == Some(value))
    );
    let session = reopen(&libraries.destination);
    assert_eq!(session.retained_sets.entries.len(), 2);
    let saved = &session.retained_sets.entries[1];
    assert!(saved.source_working_set_id.is_none());
    let copy = &saved.set;
    saved_arrangement_stage(copy).unwrap();
    assert_ne!(copy.cards[0].id, original.cards[0].id);
    assert_eq!(copy.transitions[0].pair.from, copy.cards[0].id);
    assert_eq!(copy.transitions[0].pair.to, copy.cards[1].id);
    let version = copy.transitions[0].active().unwrap();
    assert_ne!(version.id, VersionId(8));
    assert_ne!(version.lines[0].id, LineId(9));
    let a = &copy.progression_arrangement.as_ref().unwrap().alignment;
    let b = &original.progression_arrangement.as_ref().unwrap().alignment;
    assert_eq!(a.cards[0].placement, b.cards[0].placement);
    assert_ne!(a.cards[0].card, b.cards[0].card);
}

#[test]
fn optional_note_does_not_travel_by_default_and_an_empty_library_reopens() {
    let phrase = ListeningPhrase {
        title: "Clip".into(),
        source_page_url: "https://example.com/page".into(),
        listening_url: "https://example.com/clip".into(),
        start_ms: 1,
        end_ms: 5,
        note: "Private note".into(),
    };
    let libraries = fixture(Set {
        listening_phrase: Some(phrase),
        ..Default::default()
    });
    let key = key(&libraries);
    let plan = libraries.plan(&OWNER, &key, &[]).unwrap();
    assert_eq!(plan.optional[0].key, NOTE);
    assert!(libraries.plan(&OWNER, &key, &["foreign".into()]).is_err());
    let extra = libraries.plan(&OWNER, &key, &[NOTE.into()]).unwrap();
    assert_ne!(plan.version, extra.version);
    libraries
        .install(&OWNER, &plan, Arc::new(|| Ok(())))
        .unwrap();
    let kept = reopen(&libraries.destination);
    assert_eq!(kept.retained_sets.entries.len(), 1);
    assert!(
        kept.retained_sets.entries[0]
            .set
            .listening_phrase
            .as_ref()
            .unwrap()
            .note
            .is_empty()
    );
}

#[test]
fn refuses_detached_cards_before_the_copy_can_mint_replacements() {
    let mut set = score();
    set.progression_arrangement
        .as_mut()
        .unwrap()
        .alignment
        .cards[0]
        .card = CardId::fresh();
    let libraries = fixture(set);
    assert!(libraries.plan(&OWNER, &key(&libraries), &[]).is_err());
    let mut set = score();
    set.transitions[0].pair.to = CardId::fresh();
    let libraries = fixture(set);
    assert!(libraries.plan(&OWNER, &key(&libraries), &[]).is_err());
}

#[test]
fn stale_destination_stale_source_and_withdrawal_cannot_publish() {
    let libraries = fixture(score());
    let key = key(&libraries);
    let plan = libraries.plan(&OWNER, &key, &[]).unwrap();
    let accepted = Arc::new(|| Ok(()));
    let withdrawn = Arc::new(|| Err("withdrawn".into()));
    assert!(
        libraries
            .install(&OWNER, &plan, withdrawn)
            .unwrap_err()
            .contains("withdrawn")
    );
    assert!(libraries.destination.versions().is_empty());
    let before = session(score());
    publish(&libraries.destination, before.clone());
    assert!(libraries.install(&OWNER, &plan, accepted.clone()).is_err());
    let plan = libraries.plan(&OWNER, &key, &[]).unwrap();
    let mut latest = libraries.source.head();
    latest.0.get_mut(&key).unwrap()["entry"]["name"] = "Revised".into();
    publish(&libraries.source, latest);
    assert_ne!(
        libraries.plan(&OWNER, &key, &[]).unwrap().version,
        plan.version
    );
    assert!(libraries.install(&OWNER, &plan, accepted).is_err());
    assert_eq!(libraries.destination.head(), before);
}

/// The resident can re-enter the write closure if its optimistic update
/// lost a race. A retry may never turn a new head into an implicit merge.
#[derive(Clone)]
struct Retry(SyntheticMere);

impl RecordMere for Retry {
    fn lines(&self) -> Result<Vec<mere_resident::domain_client::Versions<Records>>, String> {
        self.0.lines()
    }
    fn update(&self, change: domain_store::Change) -> Result<Records, String> {
        change(&self.0.versions())?;
        self.0.update(change)
    }
    fn moved(&self) -> Result<bool, String> {
        self.0.moved()
    }
    fn store(&self, body: Vec<u8>) -> Result<serde_json::Value, String> {
        self.0.store(body)
    }
    fn body(&self, reference: serde_json::Value) -> Result<Vec<u8>, String> {
        self.0.body(reference)
    }
}

#[test]
fn retries_require_the_same_source_destination_and_live_approval() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    for reason in ["source", "destination", "revoked"] {
        let existing = fixture(score());
        let key = key(&existing);
        let plan = existing.plan(&OWNER, &key, &[]).unwrap();
        let libraries = Libraries {
            pair: existing.pair,
            source: Retry(existing.source.clone()),
            destination: Retry(existing.destination.clone()),
        };
        let next = session(score());
        let intervening = next.clone();
        let target = existing.destination.clone();
        let checks = Arc::new(AtomicUsize::new(0));
        let count = checks.clone();
        let result = libraries.install(
            &OWNER,
            &plan,
            Arc::new(move || {
                match (count.fetch_add(1, Ordering::SeqCst), reason) {
                    (0, "source") => publish(&existing.source, intervening.clone()),
                    (0, "destination") => publish(&target, intervening.clone()),
                    (1, "revoked") => return Err("revoked".into()),
                    _ => (),
                }
                Ok(())
            }),
        );
        assert!(result.is_err());
        assert_eq!(
            checks.load(Ordering::SeqCst),
            if reason == "revoked" { 2 } else { 1 }
        );
        if reason == "destination" {
            assert_eq!(existing.destination.head(), next);
        } else {
            assert!(existing.destination.versions().is_empty());
        }
    }
}

fn working(set: Set) -> Records {
    let mut session = PersistedSession {
        set,
        working_sets: WorkingSets::default(),
        ..Default::default()
    };
    session.working_sets.active_name = "Working study".into();
    let text = session.into_local_checkpoint().unwrap();
    records::save(&Records::default(), Slot::Session, &text)
        .unwrap()
        .records
}

pub(in crate::storage) fn recording() -> (Set, Vec<u8>) {
    use woodshedding::rehearsal::{WavPhrase, WavPhraseSource};
    let mut cursor = std::io::Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(
        &mut cursor,
        hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for i in 0..800 {
        // Distinct sentinels outside the reviewed marks.
        writer
            .write_sample(if (160..400).contains(&i) {
                0_i16
            } else {
                8192_i16
            })
            .unwrap();
    }
    writer.finalize().unwrap();
    let bytes = cursor.into_inner();
    let mut set = score();
    set.wav_phrase = Some(WavPhrase {
        wav_bytes: bytes.len(),
        wav_blake3: blake3::hash(&bytes).to_hex().to_string(),
        region_only: false,
        source: WavPhraseSource {
            title: "Short excerpt".into(),
            start_ms: 20,
            end_ms: 50,
            source_page_url: String::new(),
            note: String::new(),
        },
    });
    (set, bytes)
}

#[test]
fn marked_recording_survives_reopen_as_an_inactive_working_set() {
    use crate::storage::practice::PracticeBackend;
    use music_records::practice::MEDIA;
    use woodshed_core::storage::SessionStore;
    let libraries = fixture(score());
    let (set, bytes) = recording();
    let original_hash = set.wav_phrase.as_ref().unwrap().wav_blake3.clone();
    let mut from = working(set);
    let media = format!("{MEDIA}/{original_hash}");
    from.put(media.clone(), libraries.source.store(vec![0; 12]).unwrap())
        .unwrap();
    publish(&libraries.source, from.clone());
    let key = key(&libraries);
    assert!(libraries.plan(&OWNER, &key, &[]).is_err());
    from.0.insert(media, libraries.source.store(bytes).unwrap());
    publish(&libraries.source, from.clone());
    publish(&libraries.destination, session(score()));
    let active = reopen(&libraries.destination).working_sets.active_id;
    let plan = libraries.plan(&OWNER, &key, &[]).unwrap();
    assert!(plan.required.iter().any(|line| line.contains("20–50 ms")));
    let saved = libraries
        .install(&OWNER, &plan, Arc::new(|| Ok(())))
        .unwrap();
    assert_ne!(saved.node, plan.source_node);
    assert_eq!(libraries.source.head(), from);
    let target = reopen(&libraries.destination);
    assert_eq!(target.working_sets.active_id, active);
    assert_eq!(target.retained_sets.entries.len(), 1);
    assert_eq!(target.working_sets.inactive.len(), 1);
    let copied = &target.working_sets.inactive[0];
    assert_ne!(copied.id, reopen(&libraries.source).working_sets.active_id);
    let phrase = copied.set.wav_phrase.as_ref().unwrap();
    assert!(phrase.region_only);
    assert_ne!(phrase.wav_blake3, original_hash);
    assert_eq!(libraries.destination.head().of(MEDIA).count(), 1);
    let backend = PracticeBackend::open(
        muniment::MemoryBackend::new(),
        libraries.destination.clone(),
    )
    .unwrap();
    let raw = SessionStore::new(backend)
        .try_read_wav_region(&phrase.wav_blake3, phrase.wav_bytes)
        .unwrap();
    let wav = hound::WavReader::new(&raw[..]).unwrap();
    assert_eq!(wav.duration(), 240);
    match wav.spec().sample_format {
        hound::SampleFormat::Float => assert!(wav.into_samples::<f32>().all(|n| n.unwrap() == 0.0)),
        hound::SampleFormat::Int => assert!(wav.into_samples::<i16>().all(|n| n.unwrap() == 0)),
    }
    let next = records::save(
        &libraries.destination.head(),
        Slot::Session,
        &target.into_local_checkpoint().unwrap(),
    )
    .unwrap();
    assert_eq!(next.records.of(MEDIA).count(), 1);
}

mod takes;

#[test]
fn marked_passage_keeps_timing_and_title_but_never_a_device_address() {
    for url in [
        "file:///Users/test/hidden.wav",
        "https://example.test/source",
    ] {
        let libraries = fixture(score());
        let (mut set, bytes) = recording();
        let phrase = set.wav_phrase.as_mut().unwrap();
        phrase.source.source_page_url = url.into();
        phrase.source.note = "Private margin".into();
        let name = format!("{}/{}", music_records::practice::MEDIA, phrase.wav_blake3);
        let mut records = working(set);
        publish(&libraries.source, records.clone());
        let entry = libraries.catalog(&OWNER).unwrap().remove(0);
        assert!(entry.title.contains("Short excerpt (20–50 ms)"));
        assert!(entry.title.contains("review a portable passage"));
        assert!(
            libraries
                .plan(&OWNER, &entry.key, &[])
                .unwrap_err()
                .contains("Short excerpt")
        );
        records
            .put(name, libraries.source.store(bytes).unwrap())
            .unwrap();
        publish(&libraries.source, records);
        let review = libraries.plan(&OWNER, &entry.key, &[]).unwrap();
        assert!(
            review
                .optional
                .iter()
                .all(|option| !option.title.contains("hidden"))
        );
        assert_eq!(
            review.optional.len(),
            if url.starts_with("file:") { 1 } else { 2 }
        );
        libraries
            .install(&OWNER, &review, Arc::new(|| Ok(())))
            .unwrap();
        let mut chosen = vec![WAV_NOTE.to_string()];
        if url.starts_with("file:") {
            assert!(
                libraries
                    .plan(&OWNER, &entry.key, &[WAV_PAGE.into()])
                    .is_err()
            );
        } else {
            chosen.push(WAV_PAGE.into());
        }
        let opt_in = libraries.plan(&OWNER, &entry.key, &chosen).unwrap();
        assert_ne!(opt_in.version, review.version);
        libraries
            .install(&OWNER, &opt_in, Arc::new(|| Ok(())))
            .unwrap();
        let session = reopen(&libraries.destination);
        let info = |index: usize| {
            &session.working_sets.inactive[index]
                .set
                .wav_phrase
                .as_ref()
                .unwrap()
                .source
        };
        assert_eq!(info(0).title, "Short excerpt");
        assert_eq!((info(0).start_ms, info(0).end_ms), (20, 50));
        assert!(info(0).note.is_empty() && info(0).source_page_url.is_empty());
        assert_eq!(info(1).note, "Private margin");
        assert_eq!(
            info(1).source_page_url,
            if url.starts_with("file:") { "" } else { url }
        );
    }
}

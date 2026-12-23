use super::*;
use crate::hosted_recorder::HostedRecorder;
use domain_store::test_support::SyntheticMere;
use muniment::MemoryBackend;
use std::sync::Arc;
use woodshed_core::loop_capture::{TakeLinks, TakeTiming};
use woodshed_core::loop_plan::LoopSegmentId;
use woodshed_core::settings::{AppSettings, LooperTransport};
use woodshed_core::storage::{PersistedSession, SessionStore, decode_session};

type Store = SessionStore<PracticeBackend<MemoryBackend, SyntheticMere>>;

fn open(mere: &SyntheticMere) -> Store {
    SessionStore::new(PracticeBackend::open(MemoryBackend::new(), mere.clone()).unwrap())
}

fn session(store: &Store) -> PersistedSession {
    decode_session(&store.try_load().unwrap().unwrap())
        .unwrap()
        .session
}

fn save(store: &Store, session: &PersistedSession) -> Result<(), StoreError> {
    store.try_save(&session.clone().into_local_checkpoint().unwrap())
}

#[test]
fn a_practice_is_kept_in_the_mere_and_the_view_on_the_device() {
    let mere = SyntheticMere::default();
    let first = open(&mere);
    assert!(first.try_load().unwrap().is_none());
    let mut practice = PersistedSession {
        root_idx: 5,
        ..Default::default()
    };
    practice.retained_sets.save_snapshot(&practice.set, "Kept");
    save(&first, &practice).unwrap();
    let settings = AppSettings::default().into_local_checkpoint().unwrap();
    first.try_save_settings(&settings).unwrap();
    let plain = SessionStore::new(MemoryBackend::new());
    plain.try_save_settings(&settings).unwrap();
    assert_eq!(first.load_settings(), plain.load_settings());
    assert_eq!(session(&first).root_idx, 5);

    let second = open(&mere);
    let opened = session(&second);
    assert_eq!(opened.retained_sets.entries.len(), 1);
    assert_eq!(opened.root_idx, PersistedSession::default().root_idx);
    assert!(second.load_settings().is_some());
}

#[test]
fn separate_edits_from_two_windows_both_stay() {
    let mere = SyntheticMere::default();
    let first = open(&mere);
    let practice = PersistedSession::default();
    save(&first, &practice).unwrap();
    let second = open(&mere);
    let (mut ours, mut theirs) = (practice, session(&second));
    ours.retained_sets.save_snapshot(&ours.set, "Ours");
    theirs.retained_sets.save_snapshot(&theirs.set, "Theirs");
    theirs.musical_context = Default::default();
    save(&first, &ours).unwrap();
    save(&second, &theirs).unwrap();
    ours.retained_sets.save_snapshot(&ours.set, "Ours again");
    save(&first, &ours).unwrap();
    let names: std::collections::BTreeSet<_> = session(&open(&mere))
        .retained_sets
        .entries
        .into_iter()
        .map(|saved| saved.name)
        .collect();
    assert_eq!(
        names,
        ["Ours", "Ours again", "Theirs"].map(String::from).into()
    );
}

fn active(store: &Store) -> String {
    session(store).working_sets.active_name
}

fn rename(store: &Store, name: &str) {
    let mut practice = session(store);
    practice.working_sets.active_name = name.into();
    save(store, &practice).unwrap();
}

#[test]
fn an_edit_over_another_windows_edit_is_kept_and_can_be_given_back() {
    let mere = SyntheticMere::default();
    let first = open(&mere);
    save(&first, &PersistedSession::default()).unwrap();
    let second = open(&mere);
    rename(&first, "Ours");
    rename(&second, "Theirs");
    assert!(second.save_problem().is_none());
    assert_eq!(active(&open(&mere)), "Theirs");
    let practice = second.backend().practice();
    assert!(practice.difference().unwrap().contains("another device"));
    practice.choose(Side::Other, &mut || Ok(())).unwrap();
    assert_eq!(practice.difference(), None);
    assert_eq!(active(&second), "Ours");
    assert_eq!(active(&open(&mere)), "Ours");
}

#[test]
fn devices_that_changed_one_set_stay_apart_until_a_choice() {
    let mere = SyntheticMere::default();
    save(&open(&mere), &PersistedSession::default()).unwrap();
    let shared = mere.head();
    for (side, wanted) in [(Side::This, "Mine again"), (Side::Other, "Yours")] {
        let (here, there) = mere.part();
        let (mine, yours) = (open(&here), open(&there));
        rename(&mine, "Mine");
        rename(&yours, "Yours");
        here.meet(&there, vec![shared.clone()]);

        let practice = mine.backend().practice();
        assert!(practice.waiting().unwrap());
        practice.admit(&mut || Ok(())).unwrap();
        assert!(!practice.waiting().unwrap());
        assert!(practice.difference().is_some());
        assert_eq!(active(&mine), "Mine");
        rename(&mine, "Mine again");
        let heads = &here.versions()[0].heads;
        assert_eq!(heads.len(), 2);
        assert!(practice.difference().is_some());

        practice.choose(side, &mut || Ok(())).unwrap();
        assert_eq!(here.versions()[0].heads.len(), 1);
        assert_eq!(practice.difference(), None);
        assert_eq!(active(&mine), wanted);
        assert!(!practice.waiting().unwrap());
    }
}

#[test]
fn a_reopened_device_stands_on_its_own_version() {
    let mere = SyntheticMere::default();
    let device = Arc::new(MemoryBackend::new());
    let reopen = |mere: &SyntheticMere| {
        SessionStore::new(PracticeBackend::open(device.clone(), mere.clone()).unwrap())
    };
    let first = reopen(&mere);
    let practice = PersistedSession::default();
    first
        .try_save(&practice.into_local_checkpoint().unwrap())
        .unwrap();
    let shared = mere.head();
    let (here, there) = mere.part();
    rename(&open(&there), "Yours");
    let mine = reopen(&here);
    let mut practice = decode_session(&mine.try_load().unwrap().unwrap())
        .unwrap()
        .session;
    practice.working_sets.active_name = "Mine".into();
    mine.try_save(&practice.into_local_checkpoint().unwrap())
        .unwrap();
    here.meet(&there, vec![shared]);
    here.reverse();
    let text = reopen(&here).try_load().unwrap().unwrap();
    let opened = decode_session(&text).unwrap().session;
    assert_eq!(opened.working_sets.active_name, "Mine");
}

#[test]
fn separate_edits_from_a_paired_device_arrive_together() {
    let mere = SyntheticMere::default();
    save(&open(&mere), &PersistedSession::default()).unwrap();
    let shared = mere.head();
    let (here, there) = mere.part();
    let (mine, yours) = (open(&here), open(&there));
    rename(&mine, "Mine");
    let mut practice = session(&yours);
    practice.retained_sets.save_snapshot(&practice.set, "Kept");
    save(&yours, &practice).unwrap();
    here.meet(&there, vec![shared]);
    let practice = mine.backend().practice();
    assert!(practice.waiting().unwrap());
    practice.admit(&mut || Ok(())).unwrap();
    assert_eq!(practice.difference(), None);
    assert_eq!(active(&mine), "Mine");
    assert_eq!(session(&mine).retained_sets.entries[0].name, "Kept");
}

#[test]
fn an_arrival_the_window_cannot_open_leaves_both_versions_intact() {
    let mere = SyntheticMere::default();
    save(&open(&mere), &PersistedSession::default()).unwrap();
    let (mine, yours) = (open(&mere), open(&mere));
    let mut practice = session(&yours);
    practice.retained_sets.save_snapshot(&practice.set, "Kept");
    save(&yours, &practice).unwrap();

    let held = mine.backend().practice();
    assert!(held.waiting().unwrap());
    let refused = held.admit(&mut || Err("unreadable".into()));
    assert_eq!(refused, Err("unreadable".into()));
    assert!(session(&mine).retained_sets.entries.is_empty());
    assert!(held.waiting().unwrap());

    rename(&mine, "Mine");
    let opened = session(&open(&mere));
    assert_eq!(opened.working_sets.active_name, "Mine");
    assert_eq!(opened.retained_sets.entries[0].name, "Kept");
    assert!(held.waiting().unwrap());
    held.admit(&mut || Ok(())).unwrap();
    assert_eq!(session(&mine).retained_sets.entries[0].name, "Kept");
    assert!(!held.waiting().unwrap());
}

fn record(store: &Store, id: LoopSegmentId, sound: f32) -> TakeLinks {
    let mut practice = session(store);
    let mut recorder =
        HostedRecorder::open(store.backend(), practice.recorder_links.clone()).unwrap();
    let timing = TakeTiming {
        bpm: 120.0,
        beats: 4,
        bars: 1,
        seconds: None,
        clock: None,
    };
    let samples = vec![sound; 96_000];
    recorder
        .accept_take(id, "Card", &samples, 48_000, timing, 10)
        .unwrap();
    let ops = recorder
        .plan_commit(store.backend(), &Default::default())
        .unwrap();
    practice.recorder_links = recorder.links().clone();
    let text = practice.into_local_checkpoint().unwrap();
    store.try_save_batch(&text, ops).unwrap();
    recorder.links().clone()
}

fn heard(store: &Store, id: LoopSegmentId) -> Option<f32> {
    let recorder = HostedRecorder::open(store.backend(), session(store).recorder_links).unwrap();
    recorder.active(id).map(|(samples, ..)| samples[0])
}

#[test]
fn takes_recorded_on_two_devices_open_on_both_once_fetched() {
    let mere = SyntheticMere::default();
    save(&open(&mere), &PersistedSession::default()).unwrap();
    let shared = mere.head();
    let (here, there) = mere.part();
    let (mine, yours) = (open(&here), open(&there));
    let set = session(&mine).working_sets.active_id;
    let card = || LoopSegmentId {
        set,
        card: woodshedding::identity::CardId::fresh(),
    };
    let (first, second) = (card(), card());
    record(&mine, first, 0.25);
    record(&yours, second, 0.5);
    assert_eq!(heard(&mine, first), Some(0.25));
    here.meet(&there, vec![shared]);

    for (store, own, other, sound) in [(&mine, first, second, 0.5), (&yours, second, first, 0.25)] {
        let practice = store.backend().practice();
        assert!(practice.waiting().unwrap());
        practice.admit(&mut || Ok(())).unwrap();
        assert_eq!(practice.difference(), None);
        assert!(heard(store, own).is_some());
        assert_eq!(heard(store, other), None);
        assert!(practice.waiting().unwrap(), "the other take was fetched");
        let mut reloaded = 0;
        practice
            .admit(&mut || {
                reloaded += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(reloaded, 1);
        assert_eq!(heard(store, other), Some(sound));
        assert!(!practice.waiting().unwrap());
    }
    record(&mine, second, 0.75);
    assert_eq!(heard(&mine, second), Some(0.75));
    assert_eq!(heard(&mine, first), Some(0.25));
}

#[test]
fn a_changed_action_meaning_arrives_on_the_other_device() {
    let mere = SyntheticMere::default();
    save(&open(&mere), &PersistedSession::default()).unwrap();
    let shared = mere.head();
    let (here, there) = mere.part();
    let (mine, yours) = (open(&here), open(&there));
    let play = ringdown_model::ActionId::new("loop-play-stop").unwrap();
    let mut settings = AppSettings::default();
    let events = &mut settings.looper.guitar_events;
    events.set(&play, Some(LooperTransport::Rewind));
    let text = settings.into_local_checkpoint().unwrap();
    yours.try_save_settings(&text).unwrap();
    rename(&mine, "Mine");
    here.meet(&there, vec![shared]);
    let practice = mine.backend().practice();
    practice.admit(&mut || Ok(())).unwrap();
    assert_eq!(practice.difference(), None);
    assert_eq!(active(&mine), "Mine");
    let arrived: AppSettings = serde_json::from_str(&mine.load_settings().unwrap()).unwrap();
    assert_eq!(
        arrived.looper.guitar_events.transport(&play),
        Some(LooperTransport::Rewind)
    );
}

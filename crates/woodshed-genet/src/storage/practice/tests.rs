use super::*;
use muniment::MemoryBackend;
use std::sync::Arc;
use woodshed_core::settings::AppSettings;
use woodshed_core::storage::{PersistedSession, SessionStore, decode_session};

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Records>>);

impl PracticeMere for Shared {
    fn heads(&self) -> Result<Vec<Records>, String> {
        Ok(vec![self.0.lock().unwrap().clone()])
    }

    fn update(&self, change: Change) -> Result<(), String> {
        let mut held = self.0.lock().unwrap();
        let next = change(std::slice::from_ref(&*held))?;
        *held = next;
        Ok(())
    }
}

type Store = SessionStore<PracticeBackend<MemoryBackend, Shared>>;

fn open(mere: &Shared) -> Store {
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
    let mere = Shared::default();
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
    let mere = Shared::default();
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

#[test]
fn edits_to_one_set_are_refused_and_reported() {
    let mere = Shared::default();
    let first = open(&mere);
    let practice = PersistedSession::default();
    save(&first, &practice).unwrap();
    let second = open(&mere);
    let (mut ours, mut theirs) = (practice, session(&second));
    ours.working_sets.active_name = "Ours".into();
    theirs.working_sets.active_name = "Theirs".into();
    save(&first, &ours).unwrap();
    assert!(save(&second, &theirs).is_err());
    assert!(second.save_problem().unwrap().contains("another device"));
    assert_eq!(session(&open(&mere)).working_sets.active_name, "Ours");
}

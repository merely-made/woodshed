use super::*;
use domain_store::test_support::SyntheticMere;
use hocket_model::{Edit, History, Layer, Phrase, ProjectBundle, Session};

struct Device {
    library: Projects<SyntheticMere>,
    open: Option<Arc<dyn OpenProject>>,
    basis: Records,
    project: Project,
    store: InMemoryStore,
}

fn library(mere: &SyntheticMere) -> Projects<SyntheticMere> {
    Projects::new(mere.clone(), Arc::new(|| {}))
}

impl Device {
    fn new(mere: &SyntheticMere, name: &str) -> Self {
        Self {
            library: library(mere),
            open: None,
            basis: Records::default(),
            project: Project {
                title: Title {
                    name: name.into(),
                    named_at_ms: 1,
                },
                bundle: ProjectBundle::new(Session::new_default(), History::new()),
            },
            store: InMemoryStore::new(),
        }
    }

    fn opened(mere: &SyntheticMere, id: SessionId) -> Self {
        let mut library = library(mere);
        let open = library.open(id, "").unwrap();
        let (basis, title, loaded) = open.fetch().unwrap();
        Self {
            library,
            open: Some(open),
            basis,
            project: Project {
                title,
                bundle: loaded.bundle,
            },
            store: loaded.media,
        }
    }

    fn id(&self) -> SessionId {
        self.project.bundle.session.id
    }

    fn record(&mut self, sound: f32, at: u64) {
        let media = self.store.put(&[sound; 8], 48_000);
        let ProjectBundle {
            session, history, ..
        } = &mut self.project.bundle;
        let phrase = Phrase::new(media, 4, session.bpm, at);
        let edit = Edit::AppendLayer {
            track_id: session.tracks[0].id,
            layer: Layer::new(phrase.id),
            phrase,
        };
        history.commit(edit, session, at);
    }

    fn save(&mut self) -> bool {
        let id = self.id();
        let open = match self.open.take() {
            Some(open) => open,
            None => self.library.open(id, &self.project.title.name).unwrap(),
        };
        let (basis, behind) = open.keep(&self.basis, &self.project, &self.store).unwrap();
        self.basis = basis;
        self.open = Some(open);
        behind
    }

    fn show_changes(&mut self) {
        let open = self.open.as_ref().unwrap();
        open.admit(&mut || Ok(())).unwrap();
        let (basis, title, loaded) = open.fetch().unwrap();
        self.basis = basis;
        self.store = loaded.media;
        self.project = Project {
            title,
            bundle: loaded.bundle,
        };
    }

    fn sounds(&self) -> Vec<f32> {
        let session = &self.project.bundle.session;
        let phrases = session.tracks[0].layers.iter();
        let media = phrases.map(|layer| session.phrases[&layer.phrase_id].media);
        let mut sounds: Vec<f32> = media
            .map(|media| self.store.get(&media).unwrap().samples[0])
            .collect();
        sounds.sort_by(f32::total_cmp);
        sounds
    }
}

#[test]
fn listing_another_library_preserves_the_open_projects_watch_and_write_address() {
    let first = SyntheticMere::default();
    let second = SyntheticMere::default();
    let personal = Location::personal(PersonaId::for_master(&[7; 32]));
    let mut here = Device::new(&first, "Original");
    here.library.location = Some(personal);
    here.record(0.25, 1);
    here.save();
    let mut there = Device::new(&second, "Other");
    there.project.bundle.session.id = here.id();
    there.record(0.50, 1);
    there.save();
    here.library = library(&second);
    assert_eq!(here.library.list().unwrap()[0].title.name, "Other");
    assert_eq!(here.open.as_ref().unwrap().location(), Some(personal));
    here.record(0.75, 2);
    here.save();
    assert_eq!(Device::opened(&first, here.id()).sounds(), [0.25, 0.75]);
    assert_eq!(Device::opened(&second, here.id()).sounds(), [0.50]);
}

#[test]
fn projects_are_listed_opened_and_removed_apart() {
    let mere = SyntheticMere::default();
    let mut first = Device::new(&mere, "First");
    first.record(0.25, 10);
    first.save();
    let mut second = Device::new(&mere, "Second");
    second.record(0.5, 20);
    second.save();
    let names = |library: &Projects<SyntheticMere>| -> Vec<String> {
        let listed = library.list().unwrap();
        listed.into_iter().map(|held| held.title.name).collect()
    };
    assert_eq!(names(&first.library), ["Second", "First"]);
    let again = Device::opened(&mere, first.id());
    assert_eq!(again.project.bundle, first.project.bundle);
    assert_eq!(again.sounds(), [0.25]);
    first.library.remove(second.id()).unwrap();
    assert_eq!(names(&first.library), ["First"]);
}

#[test]
fn layers_from_two_open_copies_both_stay() {
    let mere = SyntheticMere::default();
    let mut here = Device::new(&mere, "Shared");
    here.save();
    let mut there = Device::opened(&mere, here.id());
    here.record(0.25, 10);
    there.record(0.5, 20);
    assert!(!here.save());
    assert!(there.save(), "the other copy's layer is waiting");
    there.record(0.75, 30);
    assert!(there.save());
    there.show_changes();
    assert_eq!(there.sounds(), [0.25, 0.5, 0.75]);
    here.open.as_ref().unwrap().waiting().unwrap();
    assert!(here.open.as_ref().unwrap().arrived());
    here.show_changes();
    assert_eq!(here.sounds(), [0.25, 0.5, 0.75]);
}

#[test]
fn an_older_file_copy_does_not_remove_newer_layers() {
    let mere = SyntheticMere::default();
    let mut device = Device::new(&mere, "Shared");
    device.record(0.25, 10);
    let older = device.project.clone();
    device.record(0.5, 20);
    device.save();
    let mut file = Device::new(&mere, "Shared");
    file.project = older;
    file.store = device.store.clone();
    assert!(file.save());
    file.show_changes();
    assert_eq!(file.sounds(), [0.25, 0.5]);
}

#[test]
fn a_layer_without_audio_is_not_saved_silently() {
    let mere = SyntheticMere::default();
    let mut device = Device::new(&mere, "Shared");
    device.record(0.25, 10);
    device.store = InMemoryStore::new();
    let open = device.library.open(device.id(), "Shared").unwrap();
    assert!(
        open.keep(&device.basis, &device.project, &device.store)
            .is_err()
    );
    assert!(mere.versions().is_empty());
}

#[test]
fn a_library_requires_the_media_offer_even_when_graphs_are_available() {
    let graph = mere_overmap::wire::MERE_GRAPH;
    let refusal = check_media_offer([graph]).unwrap_err();
    assert!(refusal.contains("cannot store audio"));
    check_media_offer([graph, MERE_MEDIA]).unwrap();
}

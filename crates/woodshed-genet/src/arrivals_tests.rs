use std::sync::atomic::{AtomicUsize, Ordering};

use muniment::{Backend, MemoryBackend};
use woodshed_core::storage::SessionStore;
use woodshed_views::persona::PracticeSeal;
use woodshed_views::stage::ToolPage;

use super::*;
use crate::storage::HostBackend;

struct Arriving {
    backend: Arc<MemoryBackend>,
    incoming: Vec<(String, Vec<u8>)>,
}

impl OtherDevices for Arriving {
    fn difference(&self) -> Option<String> {
        None
    }

    fn waiting(&self) -> Result<bool, String> {
        Ok(true)
    }

    fn admit(&self, reload: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
        for (key, bytes) in &self.incoming {
            pollster::block_on(self.backend.put(key, bytes)).unwrap();
        }
        reload()
    }

    fn choose(
        &self,
        _: Side,
        reload: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        self.admit(reload)
    }
}

fn store(backend: &Arc<MemoryBackend>) -> SessionStore<HostBackend> {
    SessionStore::new(Box::new(backend.clone()) as HostBackend)
}

fn opened(backend: &Arc<MemoryBackend>) -> (std::rc::Rc<std::cell::RefCell<Shared>>, UiState) {
    let seal = PracticeSeal::Sealed {
        persona: "player".into(),
        protection: "a test".into(),
    };
    let shared = Shared::with_store(Some(store(backend)), Some(seal.clone()), None);
    let mut ui = UiState::new();
    ui.seal = Some(seal);
    shared.borrow_mut().last_audio_session = Some(ui.audio_session.clone());
    (shared, ui)
}

fn renamed(name: &str) -> Vec<(String, Vec<u8>)> {
    let backend = Arc::new(MemoryBackend::new());
    let (shared, mut ui) = opened(&backend);
    ui.working_sets.active_name = name.into();
    assert_eq!(
        preserve_request(&mut shared.borrow_mut(), &mut ui),
        Preservation::Ready
    );
    let keys = pollster::block_on(backend.list("")).unwrap();
    keys.into_iter()
        .map(|key| {
            let bytes = pollster::block_on(backend.get(&key)).unwrap().unwrap();
            (key, bytes)
        })
        .collect()
}

#[test]
fn an_arrival_replaces_the_practice_and_keeps_the_place() {
    let backend = Arc::new(MemoryBackend::new());
    let (shared, mut ui) = opened(&backend);
    let others = Arriving {
        backend,
        incoming: renamed("From the other device"),
    };
    let _ = ui.set_viewport_width(733.0);
    ui.tool_page = ToolPage::Tuner;
    crate::hocket::tests::dirty_hidden(&mut ui);
    let project = ui.hocket.as_ref().unwrap().recorder.project_bundle();
    let shown = ui.audio_session.clone();
    let seal = ui.seal.clone();

    let taken = take(&mut shared.borrow_mut(), &mut ui, &others, None);
    assert_eq!(taken, Ok(true));
    assert_eq!(ui.working_sets.active_name, "From the other device");
    assert_eq!(
        ui.hocket.as_ref().unwrap().recorder.project_bundle(),
        project
    );
    assert_eq!((ui.viewport_width, ui.tool_page), (733.0, ToolPage::Tuner));
    assert_eq!(ui.seal, seal);
    assert!(ui.practice_saved);
    assert!(!Arc::ptr_eq(&shown, &ui.audio_session));
}

#[test]
fn an_unreadable_arrival_leaves_the_window_alone() {
    let backend = Arc::new(MemoryBackend::new());
    let (shared, mut ui) = opened(&backend);
    ui.working_sets.active_name = "Mine".into();
    let incoming = renamed("Theirs").into_iter();
    let others = Arriving {
        backend,
        incoming: incoming.map(|(key, _)| (key, b"{".to_vec())).collect(),
    };
    let shown = ui.audio_session.clone();
    let choice = Some(PracticeSide::Other);
    assert!(take(&mut shared.borrow_mut(), &mut ui, &others, choice).is_err());
    assert_eq!(ui.working_sets.active_name, "Mine");
    assert!(Arc::ptr_eq(&shown, &ui.audio_session));
}

#[test]
fn an_arrival_waits_while_someone_is_playing_or_typing() {
    let (shared, mut ui) = opened(&Arc::new(MemoryBackend::new()));
    let shared = shared.borrow();
    assert!(idle(&shared, &ui));
    ui.rehearsal_running = true;
    assert!(!idle(&shared, &ui));
    ui.rehearsal_running = false;
    ui.personal_relation_note = cambium::TextInput::new("half a tho".to_owned());
    assert!(!idle(&shared, &ui));
}

#[test]
fn an_arrival_wakes_the_window_until_it_is_taken() {
    let others = Arc::new(Arriving {
        backend: Arc::default(),
        incoming: Vec::new(),
    });
    let woken = Arc::new(AtomicUsize::new(0));
    let seen = woken.clone();
    let wake: Wake = Arc::new(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    let watch = Watch::start(others, wake, Duration::from_millis(1)).unwrap();
    while woken.load(Ordering::SeqCst) < 2 {
        std::thread::yield_now();
    }
    assert!(watch.arrived());
    drop(watch);
    let stopped = woken.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(woken.load(Ordering::SeqCst), stopped);
}

//! Execute the shipped suggestion scripts against the windowless desktop host.
//! Captures are portable paint, independent of compositor presentation.
use super::{Probe, Snapshot, note_events};
use crate::{
    shared::Shared,
    storage::{FsBackend, HostBackend},
    sync::{Ctx, Logic},
};
use cambium_genet_winit_host::{Harness, HostHooks, Init, WindowFrame};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};
use taproot::{Automatable, Driveable, ProbeSnapshot, ProbeSurface, Progress, Scenario, Selector};
use woodshed_core::{sealed_backend::SealedBackend, storage::SessionStore};
use woodshed_views::{
    persona::PracticeSeal,
    stage::{UiChild, UiState},
};

const RULES: &str = include_str!("../../../../scenarios/practice_suggestions.scn");
const REOPEN: &str = include_str!("../../../../scenarios/practice_suggestions_reopen.scn");

#[derive(Default)]
struct Readback {
    command: Option<String>,
    command_result: bool,
    snapshot: ProbeSnapshot,
}

struct Mounted {
    host: Harness<UiState, Logic, UiChild>,
    observed: Rc<RefCell<Readback>>,
    shared: Rc<RefCell<Shared>>,
    output: Option<PathBuf>,
}

impl Mounted {
    fn open(store_directory: &Path) -> Self {
        let (store, seal, binding) = if std::env::var_os("WOODSHED_SUGGEST_TEST_KEEPER").is_some() {
            let endpoint =
                std::env::var_os("GRAPHSHELL_APP_ENDPOINT").expect("explicit keeper endpoint");
            assert!(!endpoint.is_empty(), "keeper endpoint must be explicit");
            let opened = crate::storage::open_store_at(store_directory, None);
            let binding = opened
                .binding
                .expect("supplier keeper must admit a persona store");
            assert!(
                matches!(&opened.seal, PracticeSeal::Sealed { .. }),
                "{:?}",
                opened.seal
            );
            assert!(
                binding.is_unlocked(),
                "supplier keeper locked before session restore"
            );
            if let Ok(expected) = std::env::var("WOODSHED_SUGGEST_EXPECT_OWNER") {
                assert_eq!(
                    binding.owner(),
                    expected,
                    "cold reopen must use the same cryptographic owner"
                );
            }
            println!(
                "supplier keeper opened {} for {}",
                binding.owner(),
                opened.seal.summary()
            );
            (opened.storage, opened.seal, Some(binding))
        } else {
            let backend: HostBackend =
                Box::new(SealedBackend::new(FsBackend::at(store_directory), [31; 32]));
            (
                SessionStore::new(backend),
                PracticeSeal::Sealed {
                    persona: "scenario".into(),
                    protection: "test key".into(),
                },
                None,
            )
        };
        let mut ui = UiState::new();
        crate::session::restore(&store, &mut ui);
        ui.seal = Some(seal.clone());
        let shared = Shared::with_store(Some(store), Some(seal), None);
        shared.borrow_mut().store_binding = binding;
        let observed = Rc::new(RefCell::new(Readback::default()));
        let mut hooks: HostHooks<UiState, Logic, UiChild> = HostHooks::inert();
        let dispatch = shared.clone();
        hooks.after_dispatch =
            Box::new(move |ctx| crate::sync::after_dispatch(&mut dispatch.borrow_mut(), ctx));
        let wake = shared.clone();
        hooks.after_wake = Box::new(move |ctx| crate::suggest::poll(&mut wake.borrow_mut(), ctx));
        let frame = shared.clone();
        hooks.frame = Box::new(move |ctx| {
            crate::sync_viewport(ctx);
            woodshed_views::leaf_sync::sync_all(&mut frame.borrow_mut().leaf_sync, ctx.runner.state(), ctx.leaves);
            false
        });
        let state = shared.clone();
        let readback = observed.clone();
        hooks.after_frame = Box::new(move |ctx: &mut Ctx<'_>| {
            let mut state = state.borrow_mut();
            let mut read = readback.borrow_mut();
            if let Some(command) = read.command.take() {
                read.command_result = Probe {
                    ctx,
                    shared: &mut state,
                    clicks: &mut Default::default(),
                }
                .act(&command);
            }
            note_events(&mut state, ctx.runner.state());
            read.snapshot = Snapshot {
                ctx,
                shared: &state,
            }
            .snapshot();
        });
        let mut host = Harness::with_command_init(
            |commands| {
                let commands = commands.clone();
                let logic: Logic = Box::new(move |ui| {
                    crate::render::desktop_root(ui, &commands, WindowFrame::Host)
                });
                Init {
                    sheet: shared.borrow().accessible_sheet(),
                    state: ui,
                    logic,
                    fonts: crate::fonts::bundled_fonts(),
                    images: vec![],
                }
            },
            hooks,
            Default::default(),
        );
        shared.borrow_mut().suggest.set_wake(host.wake().callback());
        host.layout_at(1440., 960.);
        host.after_dispatch();
        Self {
            host,
            shared,
            observed,
            output: std::env::var_os("WOODSHED_SUGGEST_MOUNTED_OUTPUT").map(PathBuf::from),
        }
    }

    fn run(&mut self, source: &str) {
        let mut script = Scenario::parse(source).unwrap();
        let start = Instant::now();
        loop {
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "scenario timeout: {:?}",
                script.finish().log
            );
            self.host.process_wake();
            self.host.prepare_frame();
            self.host.relayout();
            self.host.after_frame();
            if script.tick(self) == Progress::Done {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let result = script.finish();
        for line in &result.log {
            println!("{line}");
        }
        assert!(result.ok, "{:#?}", result.log);
        assert!(
            !result
                .log
                .iter()
                .any(|line| line.contains("interaction-missed")),
            "{:#?}",
            result.log
        );
    }
}

impl Automatable for Mounted {
    fn with_surfaces<R>(&self, f: impl FnOnce(&[ProbeSurface<'_>]) -> R) -> R {
        self.host.with_surfaces(f)
    }
    fn snapshot(&self) -> ProbeSnapshot {
        self.observed.borrow().snapshot.clone()
    }
    fn act(&mut self, label: &str) -> bool {
        self.observed.borrow_mut().command = Some(label.into());
        self.host.after_frame();
        self.host.relayout();
        self.observed.borrow().command_result
    }
    fn click_target(&mut self, sel: &Selector) -> Option<bool> {
        Some(self.host.click_on(sel))
    }
    fn press(&mut self, x: f32, y: f32) {
        self.host.press_at(x, y);
    }
    fn moved(&mut self, x: f32, y: f32) {
        self.host.move_to(x, y);
    }
    fn release(&mut self, x: f32, y: f32) {
        self.host.release_at(x, y);
    }
    fn drain_events(&mut self) -> Vec<String> {
        std::mem::take(&mut self.shared.borrow_mut().events)
    }
    fn busy(&mut self) -> Option<bool> {
        Some(self.host.state().suggestions.busy)
    }
}

impl Driveable for Mounted {
    fn capture(&mut self, name: &str) -> bool {
        let frame = self
            .host
            .capture_portable()
            .expect("capture mounted desktop paint");
        assert!(!frame.envelope.commands.is_empty());
        if let Some(output) = &self.output {
            // Font resources repeat across frames. Stream the portable bundle to
            // gzip only for an explicit retained receipt.
            use std::{
                io::{BufWriter, Write},
                process::{Command, Stdio},
            };
            std::fs::create_dir_all(output).unwrap();
            let destination = output.join(format!("{name}.paint.json.gz"));
            let file = std::fs::File::create_new(&destination).unwrap();
            let mut gzip = Command::new("gzip")
                .arg("-1c")
                .stdin(Stdio::piped())
                .stdout(file)
                .spawn()
                .expect("gzip required for a retained portable-paint receipt");
            let mut sink = BufWriter::new(gzip.stdin.take().unwrap());
            serde_json::to_writer(&mut sink, &frame).unwrap();
            sink.flush().unwrap();
            drop(sink);
            assert!(gzip.wait().unwrap().success());
            println!(
                "mounted paint {} ({} commands)",
                destination.display(),
                frame.envelope.commands.len()
            );
        }
        true
    }
    fn app_step(&mut self, line: &str) -> Result<(), String> {
        let value = line
            .strip_prefix("ui-zoom ")
            .ok_or_else(|| format!("unsupported mounted command {line}"))?
            .parse::<f32>()
            .map_err(|e| e.to_string())?;
        self.host.set_ui_zoom(value);
        Ok(())
    }
}

#[test]
fn mounted_suggestion_script_and_fresh_process_reopen() {
    let profile = tempfile::tempdir().unwrap();
    let mut mounted = Mounted::open(profile.path());
    mounted.run(RULES);
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    if let Some(binding) = &mounted.shared.borrow().store_binding {
        command.env("WOODSHED_SUGGEST_EXPECT_OWNER", binding.owner());
    }
    drop(mounted);
    let child = command
        .args([
            "--exact",
            "scenario::mounted_suggestions::reopen_mounted_suggestions_child",
            "--ignored",
            "--nocapture",
        ])
        .env("WOODSHED_SUGGEST_TEST_REOPEN", profile.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&child.stdout);
    println!("{stdout}");
    assert!(
        child.status.success() && stdout.contains("1 passed"),
        "{}\n{stdout}",
        String::from_utf8_lossy(&child.stderr)
    );
}

#[test]
#[ignore = "launched by the mounted scenario after its sealed checkpoint was saved"]
fn reopen_mounted_suggestions_child() {
    let path =
        PathBuf::from(std::env::var_os("WOODSHED_SUGGEST_TEST_REOPEN").expect("scenario profile"));
    Mounted::open(&path).run(REOPEN);
}

#[cfg(feature = "model-suggestions")]
#[test]
#[ignore = "requires the integrated GPU host and WOODSHED_SUGGEST_MODEL_DIR decoder fixture"]
fn mounted_suggestion_script_with_real_adapter_refusal() {
    let profile = tempfile::tempdir().unwrap();
    Mounted::open(profile.path()).run(include_str!(
        "../../../../scenarios/practice_suggestions_model_fallback.scn"
    ));
}

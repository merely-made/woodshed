mod bridge;
mod stems;

use std::path::PathBuf;
use std::time::Instant;

use armillary::ActorHandle;
use audio_primitives::MeterBallistics;
use cambium::SelectState;
use genet_clipboard::{Clipboard, SystemClipboard};
use hocket_app::{HocketApp, Services, Ticket};
use hocket_engine::{AudioDeviceSelection, AudioDevices, EngineAudio, available_audio_devices};

use crate::identity::LocalIdentity;
use crate::project_io::ProjectRequest;
use hocket_host::{connections as shared, dialogs, shared::worker::JoinedWorker};

#[derive(Clone, Debug)]
pub struct PersonaSwitch {
    pub profile: String,
    pub losing_token: String,
    pub gaining_token: String,
}

pub struct AppState {
    pub app: HocketApp,
    pub appearance: crate::appearance::AppearanceState,
    pub window_commands: cambium_genet_winit_host::WindowCommands,
    audio: EngineAudio,
    last_meter_tick: Instant,
    stems_worker: ActorHandle<crate::stems_io::StemRequest>,
    stems_path: PathBuf,
    project_worker: JoinedWorker<ProjectRequest>,
    sources: shared::Connections,
    _imports: Option<hocket_host::shared::imports::Service>,
    signing: Option<(Ticket, PathBuf)>,
    choose: Box<dyn FnMut(dialogs::Dialog) -> Option<PathBuf>>,
    restart: bool,
    update_status: crate::update::UpdateStatus,
    update_settings: crate::update::UpdateSettings,
    update_worker: ActorHandle<crate::update::worker::UpdateCommand>,
    identity: Result<LocalIdentity, String>,
    clipboard: Option<Box<dyn Clipboard>>,
    persona_switch: Option<PersonaSwitch>,
    reshare_notice: bool,
    audio_devices: AudioDevices,
    pub(crate) audio_input_select: SelectState,
    pub(crate) audio_output_select: SelectState,
    applied_audio_input: usize,
    applied_audio_output: usize,
    audio_status: String,
}

impl AppState {
    pub fn new(
        project_worker: ActorHandle<ProjectRequest>,
        stems_worker: ActorHandle<crate::stems_io::StemRequest>,
        update_worker: ActorHandle<crate::update::worker::UpdateCommand>,
        update_settings: crate::update::UpdateSettings,
        identity: Result<LocalIdentity, String>,
        receipt: bool,
    ) -> Self {
        let audio_devices = if receipt {
            AudioDevices::default()
        } else {
            available_audio_devices()
        };
        let audio = if receipt {
            EngineAudio::from_owned(Err("audio inactive in appearance receipt".into()))
        } else {
            EngineAudio::owned(&AudioDeviceSelection::default())
        };
        let audio_status = if receipt {
            "appearance receipt · audio inactive"
        } else {
            "system audio"
        }
        .to_string();
        let services = Services {
            files: true,
            library: !receipt && crate::project_io::wanted(),
            mix_export: true,
            clipboard: true,
            packs: true,
            stems: true,
            handoff: true,
        };
        let mut app = HocketApp::new(crate::leaves::STANDALONE_MOUNT, services);
        let imports = if services.library {
            hocket_host::shared::imports::serve(
                crate::identity::CUSTODY_APP,
                crate::identity::app_declaration(),
            )
            .map_err(|reason| {
                app.report_host_error(format!("Project imports unavailable: {reason}"))
            })
            .ok()
        } else {
            None
        };
        app.recorder
            .set_meter_ballistics(MeterBallistics::default());
        Self {
            app,
            appearance: crate::appearance::AppearanceState::default(),
            window_commands: cambium_genet_winit_host::WindowCommands::new(),
            audio,
            last_meter_tick: Instant::now(),
            stems_worker,
            stems_path: crate::stems_io::settings_path(),
            project_worker: JoinedWorker::new(project_worker),
            sources: shared::Connections::default(),
            _imports: imports,
            signing: None,
            choose: Box::new(dialogs::choose),
            restart: false,
            update_status: crate::update::UpdateStatus::Idle,
            update_settings,
            update_worker,
            identity,
            clipboard: if receipt && std::env::var("HOCKET_RECEIPT_CLIPBOARD").as_deref() != Ok("1")
            {
                None
            } else {
                SystemClipboard::new()
                    .ok()
                    .map(|c| Box::new(c) as Box<dyn Clipboard>)
            },
            persona_switch: None,
            reshare_notice: false,
            audio_devices,
            audio_input_select: SelectState::default(),
            audio_output_select: SelectState::default(),
            applied_audio_input: 0,
            applied_audio_output: 0,
            audio_status,
        }
    }

    pub fn protect_appearance_exports(&mut self) {
        let mut paths = vec![crate::update::settings_path(), self.stems_path.clone()];
        paths.extend(self.app.project_path().map(PathBuf::from));
        self.appearance.protect_media(paths);
        self.appearance
            .workshop
            .set_protected_export_directories(crate::identity::protected_data_directories());
    }

    pub(crate) fn audio_probe(&self) -> serde_json::Value {
        match self.audio.engine() {
            Ok(engine) => serde_json::json!({
                "assigned": engine.voice_count(),
                "queued": engine.pending_layer_count(),
                "bar_phase": engine.click_in_bar_phase(),
                "sample_rate": engine.sample_rate(),
                "meter_active": engine.peak_db()[0].is_finite(),
                "input_frames": engine.recent_input().len(),
            }),
            Err(error) => serde_json::json!({"error": error}),
        }
    }

    pub fn identity_status_label(&self) -> String {
        match &self.identity {
            Ok(identity) => format!("local session · {}", identity.fingerprint()),
            Err(_) => "local session · identity unavailable".to_string(),
        }
    }

    pub fn identity_home_label(&self) -> String {
        match &self.identity {
            Ok(identity) => identity.home().summary(),
            Err(error) => format!("Identity unavailable: {error}"),
        }
    }

    pub fn contact_token(&self) -> Option<String> {
        self.identity
            .as_ref()
            .ok()
            .map(LocalIdentity::contact_token)
    }

    pub fn offer_persona_switch(&mut self) {
        let (profile, gaining_token, losing_token) = match self.identity.as_ref() {
            Ok(identity) => match identity.family_offer() {
                Ok((profile, gaining_token)) => (profile, gaining_token, identity.contact_token()),
                Err(error) => {
                    self.persona_switch = None;
                    self.app
                        .report_host_error(format!("persona offer unavailable: {error}"));
                    return;
                },
            },
            Err(error) => {
                self.persona_switch = None;
                self.app
                    .report_host_error(format!("persona offer unavailable: {error}"));
                return;
            },
        };
        self.persona_switch = Some(PersonaSwitch {
            profile,
            losing_token,
            gaining_token,
        });
    }

    pub fn family_to_join(&self) -> Option<String> {
        self.identity
            .as_ref()
            .ok()
            .and_then(|identity| identity.family_to_join().map(str::to_string))
    }

    pub fn persona_switch(&self) -> Option<&PersonaSwitch> {
        self.persona_switch.as_ref()
    }

    pub fn decline_persona_switch(&mut self) {
        self.persona_switch = None;
    }

    pub fn confirm_persona_switch(&mut self) {
        let Some(staged) = self.persona_switch.as_ref() else {
            return;
        };
        let result = match self.identity.as_mut() {
            Ok(identity) => {
                identity.join_family(&staged.profile, &staged.gaining_token, &staged.losing_token)
            },
            Err(error) => Err(personae::IdentityError::Backend(error.clone())),
        };
        match result {
            Ok(()) => {
                self.persona_switch = None;
                self.app.identity_changed();
                self.signing = None;
                self.reshare_notice = true;
            },
            Err(error) => {
                self.app
                    .report_host_error(format!("persona offer expired: {error}"));
                eprintln!("[hocket] could not join the family persona: {error}");
            },
        }
    }

    pub fn needs_reshare(&self) -> bool {
        self.reshare_notice
    }

    pub fn update_status(&self) -> &crate::update::UpdateStatus {
        &self.update_status
    }

    pub fn apply_update_status(&mut self, status: crate::update::UpdateStatus) {
        self.update_status = status;
    }

    pub fn advance_update(&mut self) {
        use crate::update::UpdateStatus;
        use crate::update::worker::UpdateCommand;

        let command = match &self.update_status {
            UpdateStatus::Available { version } => Some(UpdateCommand::Download {
                version: version.clone(),
                settings: self.update_settings,
            }),
            UpdateStatus::ReadyToRestart { .. } => {
                if !self.app.preservation_pending() {
                    self.restart = true;
                    self.app.request_close();
                }
                None
            },
            UpdateStatus::Failed { .. } | UpdateStatus::Idle | UpdateStatus::UpToDate { .. } => {
                Some(UpdateCommand::Check {
                    settings: self.update_settings,
                    user_asked: true,
                })
            },
            UpdateStatus::Checking
            | UpdateStatus::Downloading { .. }
            | UpdateStatus::Disabled
            | UpdateStatus::Unsupported(_) => None,
        };
        if let Some(command) = command {
            self.update_worker.command(command);
        }
    }

    pub fn update_action_label(&self) -> Option<&'static str> {
        self.update_status.action_label()
    }

    pub fn apply_restart_after_close_guard(&mut self) -> bool {
        if self.restart && self.app.may_close() {
            self.restart = false;
            self.app.cancel_preservation();
            self.update_worker
                .command(crate::update::worker::UpdateCommand::ApplyAndRestart);
            return true;
        }
        false
    }

    pub(crate) fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    pub fn input_device_options(&self) -> Vec<String> {
        audio_device_options(&self.audio_devices.inputs)
    }

    pub fn output_device_options(&self) -> Vec<String> {
        audio_device_options(&self.audio_devices.outputs)
    }

    pub fn enable_places(&mut self, wake: armillary::Wake) {
        self.sources.enable_places(
            crate::identity::CUSTODY_APP,
            crate::identity::app_declaration(),
            wake,
        );
        self.sources.poll(&mut self.app);
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        let delta = now
            .duration_since(self.last_meter_tick)
            .as_secs_f32()
            .clamp(0.0, 0.25);
        self.last_meter_tick = now;
        self.apply_audio_device_selection();
        self.app.tick(&mut self.audio, Self::now_ms(), delta);
        self.dispatch_requests();
        self.sources.poll(&mut self.app);
        if !self.app.preservation_pending() && !self.app.may_close() {
            self.restart = false;
        }
        if let Some(error) = self.audio.take_device_failure() {
            self.restart_audio_devices(self.applied_audio_input, self.applied_audio_output);
            self.audio_status = format!("{error}; {}", self.audio_status);
            self.app
                .recorder
                .report_audio_status(self.audio_status.clone());
        }
    }

    fn apply_audio_device_selection(&mut self) {
        let input = self.audio_input_select.selected;
        let output = self.audio_output_select.selected;
        if input == self.applied_audio_input && output == self.applied_audio_output {
            return;
        }
        if self.app.recorder.is_recording() {
            self.audio_input_select.selected = self.applied_audio_input;
            self.audio_output_select.selected = self.applied_audio_output;
            self.audio_status = "stop capture before changing audio".to_string();
            self.app
                .recorder
                .report_audio_status(self.audio_status.clone());
            return;
        }

        self.app.recorder.stop_all();
        self.restart_audio_devices(input, output);
    }

    fn restart_audio_devices(&mut self, input: usize, output: usize) {
        self.app.recorder.audio_restarted();
        let selection = AudioDeviceSelection {
            input_id: selected_device_id(&self.audio_devices.inputs, input),
            output_id: selected_device_id(&self.audio_devices.outputs, output),
        };
        match self.audio.restart(&selection) {
            Ok(()) => {
                self.applied_audio_input = input;
                self.applied_audio_output = output;
                self.audio_status = "audio switched".into();
            },
            Err(error) => {
                self.audio_input_select.selected = 0;
                self.audio_output_select.selected = 0;
                self.applied_audio_input = 0;
                self.applied_audio_output = 0;
                match self.audio.restart(&AudioDeviceSelection::default()) {
                    Ok(()) => {
                        self.audio_status =
                            format!("audio switch failed: {error}; restored default");
                    },
                    Err(fallback) => {
                        self.audio_status = format!("audio unavailable: {error}; {fallback}")
                    },
                }
            },
        }
        self.app
            .recorder
            .report_audio_status(self.audio_status.clone());
    }
}

fn audio_device_options(devices: &[hocket_engine::AudioDevice]) -> Vec<String> {
    std::iter::once("System default".to_string())
        .chain(devices.iter().map(|device| {
            if device.is_default {
                format!("{} (default)", device.name)
            } else {
                device.name.clone()
            }
        }))
        .collect()
}

fn selected_device_id(devices: &[hocket_engine::AudioDevice], selected: usize) -> Option<String> {
    devices
        .get(selected.checked_sub(1)?)
        .map(|device| device.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_highlight_moves_without_switching_the_input_device() {
        use cambium_genet_winit_host::{KeyPress, NamedKey};
        use taproot::Selector;

        let dir = tempfile::tempdir().unwrap();
        let mut host = crate::appearance_tests::mounted(&dir);
        host.update(|state| {
            state.audio_input_select.label = "Microphone".into();
            state.audio_devices.inputs.push(hocket_engine::AudioDevice {
                id: "input-1".into(),
                name: "Studio input".into(),
                is_default: false,
            });
        });
        assert!(
            host.click_on(&Selector::class("select-box").with_attr("aria-label", "Microphone"))
        );
        host.press_key(&KeyPress::named(NamedKey::ArrowDown));
        assert_eq!(host.state().audio_input_select.selected, 0);
        assert_eq!(host.state().audio_input_select.highlighted(), Some(1));
        let rows =
            host.with_dom(|dom| taproot::matching_classes(dom, &Selector::class("select-option")));
        let background = |i: usize| host.computed_value(rows[i], "background-color").unwrap();
        assert_ne!(background(0), background(1));
    }

    #[test]
    fn device_options_reserve_zero_for_the_system_default() {
        let devices = vec![hocket_engine::AudioDevice {
            id: "input-1".to_string(),
            name: "Studio input".to_string(),
            is_default: true,
        }];
        assert_eq!(
            audio_device_options(&devices),
            vec!["System default", "Studio input (default)"]
        );
        assert_eq!(selected_device_id(&devices, 0), None);
        assert_eq!(selected_device_id(&devices, 1).as_deref(), Some("input-1"));
    }
}

#[cfg(test)]
#[path = "project_correlation_tests.rs"]
mod project_correlation_tests;

#[cfg(test)]
#[path = "native_lifecycle_tests.rs"]
mod native_lifecycle_tests;

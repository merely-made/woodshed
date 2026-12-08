//! The one struct the surface reads. Built on demand; views never reach past it.
use super::*;
use ringdown_model::{DiagnosticsView, PadView, Phase, Route, RouteState};

impl Inner {
    pub(crate) fn snapshot(&self) -> Snapshot {
        let pedal_route = self.pedal.route();
        let app_route = if self.app_link.is_some() {
            RouteState::off(Route::App)
        } else {
            RouteState {
                detail: "No app link in this build".into(),
                ..RouteState::off(Route::App)
            }
        };
        let usb_route = RouteState {
            detail: "Not supported yet".into(),
            ..RouteState::off(Route::Usb)
        };
        let pads = self
            .actions()
            .iter()
            .filter(|action| !action.hidden)
            .map(|action| self.pad(action, &pedal_route))
            .collect();
        let diagnostics = self.pedal.diagnostics_status();
        Snapshot {
            routes: vec![pedal_route, app_route, usb_route],
            armed: self.armed,
            battery: None,
            profile_names: self
                .settings
                .profiles
                .iter()
                .map(|profile| profile.name.clone())
                .collect(),
            active_profile: self.settings.active_profile,
            pads,
            last_report: self.last_report.clone(),
            notice: self.notice.clone(),
            setups: self
                .settings
                .setups
                .iter()
                .map(|setup| (setup.id.clone(), setup.name.clone()))
                .collect(),
            app_link_present: self.app_link.is_some(),
            effect_catalog: self
                .app_link
                .as_ref()
                .map(|link| link.effect_catalog())
                .unwrap_or_default(),
            host_events: self.host_events.clone(),
            actions: self.actions().to_vec(),
            learning: self.learning.clone(),
            input_notice: self.input_notice.clone(),
            input_connected: self.pedal.input_connected(),
            diagnostics: DiagnosticsView {
                available: diagnostics.available,
                recording: diagnostics.recording,
                history_available: diagnostics.history_available,
                retained_events: diagnostics.retained_events,
                capacity: diagnostics.capacity,
                overwritten: diagnostics.overwritten,
                truncated_events: diagnostics.truncated_events,
                recent_events: diagnostics.recent_events,
                export_busy: self.export_busy,
                notice: self.diagnostics_notice.clone(),
            },
            link_policy: self.settings.link_policy,
            pairing: self.settings.pairing,
            evidence: self
                .actions()
                .iter()
                .map(|action| (action.id.clone(), self.evidence(&action.id)))
                .collect(),
            current_setup: self.current_setup.clone(),
            script_channel: self.pedal.scripts_enabled(),
            settings_problem: self.file.problem(),
            ..Snapshot::default()
        }
    }

    fn pad(&self, action: &ActionDef, pedal: &RouteState) -> PadView {
        let mut mappings = Vec::new();
        if let Some(key) = &action.mapping.keyboard {
            mappings.push(format!("Key {}", key.label()));
        }
        if let Some(controller) = action.mapping.controller {
            mappings.push(format!("MIDI {}", controller.label()));
        }
        let unavailable = match action.route() {
            Route::Pedal => match action.binding().map(|binding| binding.messages()) {
                Some(Err(error)) => Some(error),
                _ if pedal.phase != Phase::Ready => Some("MIDI output is not ready".into()),
                _ => None,
            },
            Route::App if self.app_link.is_none() => Some("No app link in this build".into()),
            Route::App | Route::Usb => Some("Not available on this route yet".into()),
        };
        PadView {
            action: action.id.clone(),
            label: action.label.clone(),
            route: action.route(),
            risk: action.risk,
            mappings,
            last_outcome: self.outcomes.get(&action.id).copied(),
            unavailable,
        }
    }
}

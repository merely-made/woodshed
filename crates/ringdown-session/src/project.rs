//! The one struct the surface reads. Built on demand; views never reach past it.
use super::*;
use ringdown_model::{DiagnosticsView, PadView, Phase, Route, RouteState};

impl Inner {
    pub(crate) fn snapshot(&self) -> Snapshot {
        let pedal_route = self.pedal.route();
        let linked = self.app.link.is_some();
        let app_route = self.app.route.clone();
        // App-link actions exist as data in every profile once a link was
        // installed; a build without one shows none of them.
        let shown = |action: &&ActionDef| linked || action.route() != Route::App;
        let usb_route = self.usb_state();
        let pads = self
            .actions()
            .iter()
            .filter(|action| !action.hidden)
            .filter(shown)
            .map(|action| self.pad(action, &pedal_route))
            .collect();
        let diagnostics = self.pedal.diagnostics_status();
        Snapshot {
            routes: vec![pedal_route, app_route, usb_route],
            armed: self.armed,
            battery: self.app.status.as_ref().and_then(|status| status.battery),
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
            setups: self.settings.setups.clone(),
            app_link_present: linked,
            effect_catalog: self
                .app
                .link
                .as_ref()
                .map(|link| link.effect_catalog())
                .unwrap_or_default(),
            tone_slots: if linked {
                self.app.tones.view()
            } else {
                Vec::new()
            },
            tone_notice: self.app.tones.notice.clone(),
            live_apply: self.settings.live_apply_tone_edits,
            guitar_status: self.app.status.as_ref().map(|status| {
                let mut line = format!("{} · firmware {}", status.identity, status.firmware);
                if let Some(battery) = status.battery {
                    line.push_str(&format!(" · battery {battery}%"));
                }
                if let Some(storage) = status.storage_gb {
                    line.push_str(&format!(" · {storage:.1} GB free"));
                }
                line
            }),
            link_notice: self.app.link_notice.clone(),
            host_events: self.host_events.clone(),
            actions: self.actions().iter().filter(shown).cloned().collect(),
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
            firmware: self.app.firmware.clone(),
            evidence: self
                .actions()
                .iter()
                .filter(shown)
                .map(|action| (action.id.clone(), self.evidence(&action.id)))
                .collect(),
            current_setup: self.current_setup.clone(),
            script_channel: self.pedal.scripts_enabled(),
            settings_problem: self.file.problem(),
            drum_files: self.drum_files(),
            patterns: self.patterns_view(),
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
            Route::App if self.app.link.is_none() => Some("No app link in this build".into()),
            Route::App if !self.app_ready() => Some("App link not connected".into()),
            Route::App => None,
            Route::Usb => Some("Not available on this route yet".into()),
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

//! The Guitar section: Ringdown's shared screens docked in Woodshed (GUI
//! plan R3). The host fills [`GuitarUi::snapshot`] from its one session and
//! hands [`GuitarUi::commands`] back to it after each dispatch. Nothing here
//! sends MIDI or touches a file.

use super::{UiChild, UiState};
use cambium::el;
use ringdown_model::{Command, Snapshot};
use ringdown_views::ViewState;

/// Transient: the projection, the surface's own view state and the queue of
/// commands for the session. Never persisted.
#[derive(Default)]
pub struct GuitarUi {
    pub snapshot: Snapshot,
    pub view: ViewState,
    pub commands: Vec<Command>,
}

pub(super) fn screen(ui: &UiState) -> UiChild {
    let surface = ringdown_views::surface(
        &ui.guitar.snapshot,
        &ui.guitar.view,
        |ui: &mut UiState| &mut ui.guitar.view,
        |ui: &mut UiState, command| ui.guitar.commands.push(command),
    );
    Box::new(el("div", surface).attr("class", "guitar-screen"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cambium_genet_winit_host::Harness;
    use ringdown_model::{ActionId, Phase, Profile, Route, RouteState, Source};
    use taproot::Selector;
    use woodshed_core::settings::SettingsPage;
    use woodshed_core::storage::AppSection;

    fn harness(ui: UiState) -> Harness<UiState, fn(&UiState) -> UiChild, UiChild> {
        let sheet = crate::theme::slate_stage_css();
        let mut host = Harness::new(
            &sheet,
            ui,
            super::super::stage_root as fn(&UiState) -> UiChild,
        );
        host.layout_at(1180.0, 1400.0);
        host
    }
    fn count(host: &Harness<UiState, fn(&UiState) -> UiChild, UiChild>, s: &Selector) -> usize {
        host.with_dom(|dom| taproot::matching_classes(dom, s).len())
    }

    #[test]
    fn guitar_section_mounts_the_surface_and_queues_pad_commands() {
        let mut ui = UiState::new();
        ui.select_app_section(AppSection::Guitar);
        assert_eq!(ui.section, AppSection::Guitar);
        let profile = Profile::seed();
        let mut snapshot = Snapshot {
            routes: vec![RouteState {
                route: Route::Pedal,
                phase: Phase::Ready,
                detail: String::new(),
            }],
            ..Snapshot::default()
        };
        snapshot.pads = profile
            .actions
            .iter()
            .map(|action| ringdown_model::PadView {
                action: action.id.clone(),
                label: action.label.clone(),
                route: action.route(),
                risk: action.risk,
                mappings: Vec::new(),
                last_outcome: None,
                unavailable: None,
            })
            .collect();
        ui.guitar.snapshot = snapshot;
        let mut host = harness(ui);
        assert_eq!(
            count(
                &host,
                &Selector::class("ringdown").with_attr("data-ringdown-surface", "true")
            ),
            1
        );
        assert_eq!(count(&host, &Selector::class("rd-pad")), 11);
        assert!(
            host.click_on(
                &Selector::class("rd-pad").with_attr("aria-label", "Trigger Effect Next")
            )
        );
        assert_eq!(
            host.state().guitar.commands,
            [Command::Trigger {
                action: ActionId::new("effect-next").unwrap(),
                source: Source::Pad,
            }]
        );
        assert!(host.click_on(&Selector::class("rd-tab").containing("Inputs")));
        assert_eq!(host.state().guitar.view.tab, ringdown_views::Tab::Inputs);
    }

    #[test]
    fn settings_midi_page_no_longer_carries_pedal_controls() {
        let mut ui = UiState::new();
        ui.section = AppSection::Settings;
        ui.app_settings.page = SettingsPage::AudioMidi;
        let host = harness(ui);
        assert!(
            count(
                &host,
                &Selector::class("settings-heading").containing("MIDI")
            ) >= 1
        );
        for selector in [
            Selector::class("t-btn").with_attr("data-midi-pedal-trigger", "true"),
            Selector::class("rd-pad").with_attr("data-midi-pedal-trigger", "true"),
            Selector::class("t-btn").containing("Arm pedal inputs"),
            Selector::class("t-btn").containing("Record MIDI diagnostics"),
            Selector::class("neck-step").containing("Number"),
        ] {
            assert_eq!(count(&host, &selector), 0, "{selector:?}");
        }
    }
}

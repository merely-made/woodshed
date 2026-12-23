use super::{UiChild, UiState};
use cambium::{clickable, el, text};
use ringdown_model::{ActionId, Command, Snapshot};
use ringdown_views::ViewState;
use woodshed_core::guitar_links::SetupRef;
use woodshed_core::saved_arrangements::SessionSet;

#[derive(Default)]
pub struct GuitarUi {
    pub snapshot: Snapshot,
    pub view: ViewState,
    pub commands: Vec<Command>,
    pub session: bool,
    pub fetch_loop: bool,
    pub loop_notice: Option<String>,
}

pub(super) fn screen(ui: &UiState) -> UiChild {
    let surface = ringdown_views::surface(
        &ui.guitar.snapshot,
        &ui.guitar.view,
        |ui: &mut UiState| &mut ui.guitar.view,
        |ui: &mut UiState, command| ui.guitar.commands.push(command),
    );
    Box::new(el("div", (loop_row(ui), surface)).attr("class", "guitar-screen"))
}

fn loop_row(ui: &UiState) -> Option<UiChild> {
    if !ui.guitar.session {
        return None;
    }
    let notice = ui.guitar.loop_notice.as_ref().map(|notice| {
        el("div", text(notice.as_str()))
            .attr("class", "guitar-loop-notice")
            .attr("aria-live", "polite")
    });
    Some(Box::new(
        el(
            "div",
            (
                el("div", text("Guitar loop")).attr("class", "settings-heading"),
                clickable(
                    el("button", text("Fetch latest guitar loop"))
                        .attr("class", "t-btn guitar-loop-fetch")
                        .attr("aria-label", "Fetch latest guitar loop"),
                    |ui: &mut UiState, _| ui.guitar.fetch_loop = true,
                ),
                notice,
            ),
        )
        .attr("class", "guitar-loop"),
    ))
}

pub(super) fn card_setup(ui: &UiState, cursor: usize) -> Option<UiChild> {
    let card = ui.set.cards.get(cursor)?;
    let setups = &ui.guitar.snapshot.setups;
    let working = ui.working_sets.active_id;
    let owner = SessionSet::Working(working);
    let linked = ui.guitar_links.get(owner, card.id);
    if !ui.guitar.session || (linked.is_none() && setups.is_empty()) {
        return None;
    }
    let card_id = card.id;
    let link = move |setup: Option<SetupRef>| {
        move |ui: &mut UiState, _| {
            if ui.working_sets.active_id == working && ui.set.id_at(cursor) == Some(card_id) {
                ui.guitar_links.set(owner, card_id, setup.clone());
            }
        }
    };
    let matches = &ui.setup_matches;
    let foreign = linked.filter(|setup| !matches.is_ours(setup));
    let local = linked.and_then(|setup| matches.local(setup));
    let found = local.and_then(|id| setups.iter().find(|setup| setup.id.as_str() == id));
    let mut row: Vec<UiChild> = vec![Box::new(
        el("div", text("Guitar setup")).attr("class", "set-editor-label"),
    )];
    match (linked, found) {
        (Some(_), Some(setup)) => {
            let id = setup.id.clone();
            row.push(Box::new(
                el("div", text(setup.name.as_str())).attr("class", "t-readout"),
            ));
            row.push(Box::new(clickable(
                el("button", text("Load on guitar"))
                    .attr("class", "t-btn card-guitar-load")
                    .attr("aria-label", format!("Load {} on guitar", setup.name)),
                move |ui: &mut UiState, _| ui.guitar.commands.push(Command::LoadSetup(id.clone())),
            )));
            let snapshot = &ui.guitar.snapshot;
            if snapshot.current_setup.as_ref() == Some(&setup.id) {
                if let Some(notice) = &snapshot.notice {
                    row.push(Box::new(
                        el("div", text(notice.as_str()))
                            .attr("class", "t-readout card-guitar-result")
                            .attr("aria-live", "polite"),
                    ));
                }
            }
        },
        (Some(setup), None) => row.push(Box::new(
            el(
                "div",
                text(match local {
                    Some(id) => format!("Setup {id} is missing"),
                    None => format!(
                        "{} is a setup on another device. Choose the setup it means here.",
                        setup.name
                    ),
                }),
            )
                .attr("class", "t-readout card-guitar-missing")
                .attr("aria-live", "polite"),
        )),
        (None, _) => row.push(Box::new(el("div", text("None")).attr("class", "t-readout"))),
    }
    for setup in setups {
        let pressed = local == Some(setup.id.as_str());
        if let Some(foreign) = foreign.cloned() {
            let id = setup.id.clone();
            row.push(Box::new(clickable(
                el("button", text(format!("Match to {}", setup.name)))
                    .attr("class", "t-btn card-guitar-match")
                    .attr("aria-pressed", if pressed { "true" } else { "false" }),
                move |ui: &mut UiState, _| ui.setup_matches.match_to(&foreign, id.as_str()),
            )));
            continue;
        }
        row.push(Box::new(clickable(
            el("button", text(format!("Use {}", setup.name)))
                .attr("class", "t-btn card-guitar-link")
                .attr("aria-pressed", if pressed { "true" } else { "false" }),
            link(Some(matches.reference(setup.id.as_str(), &setup.name))),
        )));
    }
    if linked.is_some() {
        row.push(Box::new(clickable(
            el("button", text("No guitar setup")).attr("class", "t-btn card-guitar-unlink"),
            link(None),
        )));
    }
    Some(Box::new(
        el("div", row).attr("class", "card-control-row card-guitar"),
    ))
}

pub fn route_host_events(ui: &mut UiState, events: &[ActionId]) {
    for id in events {
        match ui.app_settings.looper.guitar_events.transport(id) {
            Some(transport) => super::looper::recorder::transport(ui, transport),
            None => {
                ui.loop_notice = Some(format!(
                    "Guitar press {id} does nothing yet; choose its Looper action in Settings, Looper"
                ));
            },
        }
    }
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

    fn setup(id: &str, name: &str) -> ringdown_model::Setup {
        ringdown_model::Setup {
            id: ringdown_model::SetupId::new(id).unwrap(),
            name: name.into(),
            tone_slot: Some(2),
            bpm: None,
            meter: None,
            pattern: None,
            note: String::new(),
        }
    }
    fn rehearsal_with_card(link: Option<&str>) -> UiState {
        let mut ui = UiState::new();
        ui.set.push(ui.stage.card_from_lens().unwrap());
        let owner = SessionSet::Working(ui.working_sets.active_id);
        ui.guitar_links.set(owner, ui.set.cards[0].id, link.map(|id| ui.setup_matches.reference(id, id)));
        ui.select_app_section(AppSection::Rehearsal);
        ui.guitar.session = true;
        ui.guitar.snapshot.setups = vec![setup("clean", "Clean"), setup("lead", "Lead")];
        ui
    }

    #[test]
    fn copying_a_card_or_a_working_set_copies_the_links_to_new_ids() {
        let mut ui = rehearsal_with_card(Some("lead"));
        let first = SessionSet::Working(ui.working_sets.active_id);
        let original = ui.set.cards[0].id;
        ui.duplicate_selected_card();
        let card_copy = ui.set.cards[1].id;
        assert_ne!(card_copy, original);
        assert_eq!(ui.guitar_links.get(first, card_copy).map(|link| link.setup.as_str()), Some("lead"));

        let clean = ui.setup_matches.reference("clean", "Clean");
        ui.guitar_links.set(first, card_copy, Some(clean));
        let second = SessionSet::Working(ui.duplicate_working_set());
        assert_ne!(first, second);
        assert_eq!(ui.set.cards.len(), 2);
        assert_ne!(ui.set.cards[0].id, original);
        assert_ne!(ui.set.cards[1].id, card_copy);
        assert_eq!(ui.guitar_links.get(second, ui.set.cards[0].id).map(|link| link.setup.as_str()), Some("lead"));
        assert_eq!(ui.guitar_links.get(second, ui.set.cards[1].id).map(|link| link.setup.as_str()), Some("clean"));
        assert_eq!(ui.guitar_links.get(first, original).map(|link| link.setup.as_str()), Some("lead"));
    }

    #[test]
    fn removed_links_are_omitted_from_a_save_but_survive_same_id_restore() {
        let mut ui = rehearsal_with_card(Some("lead"));
        let owner = SessionSet::Working(ui.working_sets.active_id);
        let removed = ui.set.cards[0].clone();
        ui.set.remove(0);
        assert!(ui.to_persisted().guitar_links.is_empty());
        assert_eq!(ui.guitar_links.get(owner, removed.id).map(|link| link.setup.as_str()), Some("lead"));

        let id = removed.id;
        ui.set.cards.insert(0, removed);
        assert_eq!(ui.to_persisted().guitar_links.get(owner, id).map(|link| link.setup.as_str()), Some("lead"));
    }

    #[test]
    fn a_retained_snapshot_keeps_its_own_link_and_opens_a_linked_copy() {
        let mut ui = rehearsal_with_card(Some("lead"));
        let working = SessionSet::Working(ui.working_sets.active_id);
        let card = ui.set.cards[0].id;
        let saved = ui.save_working_set().unwrap();
        let retained = SessionSet::Retained(saved);
        assert_eq!(ui.retained_sets.get(saved).unwrap().set.cards[0].id, card);
        let clean = ui.setup_matches.reference("clean", "Clean");
        ui.guitar_links.set(working, card, Some(clean));

        let persisted = ui.to_persisted();
        let mut reopened = UiState::new();
        reopened.apply_persisted(&persisted, Default::default());
        assert_eq!(reopened.guitar_links.get(working, card).map(|link| link.setup.as_str()), Some("clean"));
        assert_eq!(reopened.guitar_links.get(retained, card).map(|link| link.setup.as_str()), Some("lead"));
        assert!(reopened.open_retained_set(saved));
        let copy = reopened.set.cards[0].id;
        let copy_owner = SessionSet::Working(reopened.working_sets.active_id);
        assert_ne!(copy, card);
        assert_eq!(reopened.guitar_links.get(copy_owner, copy).map(|link| link.setup.as_str()), Some("lead"));
    }

    #[test]
    fn a_link_from_another_device_waits_for_an_explicit_match() {
        let mut ui = rehearsal_with_card(None);
        let owner = SessionSet::Working(ui.working_sets.active_id);
        let card = ui.set.cards[0].id;
        let there = woodshed_core::guitar_links::SetupMatches::fresh();
        let theirs = there.reference("lead", "Their lead");
        ui.guitar_links.set(owner, card, Some(theirs.clone()));
        let mut host = harness(ui);
        let load = Selector::class("card-guitar-load");
        assert_eq!(count(&host, &load), 0);
        let told = Selector::class("card-guitar-missing").containing("Their lead");
        assert_eq!(count(&host, &told), 1);
        assert!(host.click_on(&Selector::class("card-guitar-match").containing("Match to Clean")));
        assert_eq!(host.state().guitar_links.get(owner, card), Some(&theirs));
        assert_eq!(count(&host, &load), 1);

        let saved = host.state().to_persisted();
        let mut reopened = UiState::new();
        reopened.apply_persisted(&saved, Default::default());
        assert_eq!(reopened.setup_matches.local(&theirs), Some("clean"));
        reopened.select_app_section(AppSection::Rehearsal);
        reopened.guitar.session = true;
        reopened.guitar.snapshot.setups = vec![setup("lead", "Lead")];
        let host = harness(reopened);
        assert_eq!(count(&host, &load), 0, "a deleted setup is not replaced");
        let missing = Selector::class("card-guitar-missing").containing("Setup clean is missing");
        assert_eq!(count(&host, &missing), 1);
    }

    #[test]
    fn a_linked_card_loads_its_setup_and_a_dangling_link_shows_as_missing() {
        let mut host = harness(rehearsal_with_card(Some("lead")));
        let load = Selector::class("card-guitar-load");
        assert_eq!(count(&host, &load), 1);
        assert!(host.click_on(&load.with_attr("aria-label", "Load Lead on guitar")));
        assert_eq!(
            host.state().guitar.commands,
            [Command::LoadSetup(
                ringdown_model::SetupId::new("lead").unwrap()
            )]
        );
        let owner = SessionSet::Working(host.state().working_sets.active_id);
        let card = host.state().set.cards[0].id;
        assert!(host.click_on(&Selector::class("card-guitar-link").containing("Use Clean")));
        assert_eq!(
            host.state().guitar_links.get(owner, card).map(|link| link.setup.as_str()),
            Some("clean")
        );
        assert!(host.click_on(&Selector::class("card-guitar-unlink")));
        assert_eq!(host.state().guitar_links.get(owner, card).map(|link| link.setup.as_str()), None);

        let mut dangling = rehearsal_with_card(Some("gone"));
        dangling.guitar.snapshot.setups.clear();
        let host = harness(dangling);
        assert_eq!(count(&host, &Selector::class("card-guitar-load")), 0);
        assert_eq!(
            count(
                &host,
                &Selector::class("card-guitar-missing").containing("Setup gone is missing")
            ),
            1
        );
        assert_eq!(
            count(
                &host,
                &Selector::class("card-guitar").with_attr("role", "alert")
            ),
            0
        );

        let mut none = rehearsal_with_card(Some("lead"));
        none.guitar.session = false;
        assert_eq!(count(&harness(none), &Selector::class("card-guitar")), 0);
    }

    #[test]
    fn the_guitar_section_offers_the_loop_fetch_and_queues_it_for_the_host() {
        let mut ui = UiState::new();
        ui.select_app_section(AppSection::Guitar);
        ui.guitar.session = true;
        ui.guitar.loop_notice = Some("Guitar loop in Hocket".into());
        let mut host = harness(ui);
        assert_eq!(
            count(
                &host,
                &Selector::class("settings-heading").containing("Guitar loop")
            ),
            1
        );
        assert!(host.click_on(&Selector::class("guitar-loop-fetch")));
        assert!(host.state().guitar.fetch_loop);
        assert_eq!(count(&host, &Selector::class("guitar-loop")), 1);
        for word in ["ynchron", "sync", "Sync"] {
            assert_eq!(
                count(&host, &Selector::class("guitar-loop").containing(word)),
                0
            );
        }
    }

    #[test]
    fn looper_settings_edit_which_transport_a_host_press_drives() {
        let mut ui = UiState::new();
        ui.section = AppSection::Settings;
        ui.app_settings.page = SettingsPage::Looper;
        let mut actions = Profile::seed().actions;
        let pedal = actions
            .iter_mut()
            .find(|a| a.id.as_str() == "effect-on-off")
            .unwrap();
        pedal.mapping_target = ringdown_model::MappingTarget::Host;
        ui.guitar.snapshot.actions = actions;
        let mut host = harness(ui);
        assert_eq!(count(&host, &Selector::class("guitar-event")), 3);
        assert!(
            host.click_on(
                &Selector::class("guitar-event-choice")
                    .with_attr("aria-label", "Effect On/Off: Rewind")
            )
        );
        let id = ActionId::new("effect-on-off").unwrap();
        let events = &host.state().app_settings.looper.guitar_events;
        assert_eq!(
            events.transport(&id),
            Some(woodshed_core::settings::LooperTransport::Rewind)
        );
        assert!(
            host.click_on(
                &Selector::class("guitar-event-choice")
                    .with_attr("aria-label", "Loop Play Stop: Nothing")
            )
        );
        let play = ActionId::new("loop-play-stop").unwrap();
        assert_eq!(
            host.state()
                .app_settings
                .looper
                .guitar_events
                .transport(&play),
            None
        );
    }
}

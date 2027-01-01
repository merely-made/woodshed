use cambium::persona_picker::PickerEvent;
use castellan_client::custody_client::BlockingCustodyClient;
use dramatis::roster::Roster;
use ostiary::app_admission::AppId;
use woodshed_views::persona::{PendingSwitch, PersonaPick, PickPurpose, SwitchDecision};

use crate::shared::Shared;
use crate::storage::{CUSTODY_APP, OpenedStore, open_store_as, open_store_at};
use crate::sync::Ctx;

pub fn pending_roster() -> Option<Roster> {
    startup_question(roster_now().ok())
}

pub fn startup_question(roster: Option<Roster>) -> Option<Roster> {
    let roster = roster?;
    (roster.entries.len() > 1 && !roster.entries.iter().any(|entry| entry.chosen)).then_some(roster)
}

pub fn roster_now() -> Result<Roster, String> {
    std::thread::spawn(|| {
        BlockingCustodyClient::open_declared(
            AppId::new(CUSTODY_APP),
            crate::storage::app_declaration(),
        )
        .and_then(|mut client| client.roster())
        .map_err(|error| error.to_string())
    })
    .join()
    .unwrap_or_else(|_| Err("the roster request panicked".into()))
}

pub fn after_dispatch(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    if ctx.runner.state().hocket_exit == Some(woodshed_views::stage::hocket::Exit::Window) {
        return;
    }
    if ctx.runner.state().pending_persona_switch.is_some() {
        resume_switch(shared, ctx);
        return;
    }
    let has_work = {
        let ui = ctx.runner.state();
        ui.persona_switch_requested
            || ui
                .persona
                .as_ref()
                .is_some_and(|pick| pick.outcome.is_some())
    };
    if !has_work {
        return;
    }

    let mut answer = None;
    let mut purpose = PickPurpose::Startup;
    let mut requested = false;
    let mut already_chosen = false;
    ctx.runner.update(|ui| {
        requested = std::mem::take(&mut ui.persona_switch_requested);
        if let Some(pick) = ui.persona.as_mut() {
            answer = pick.outcome.take();
            purpose = pick.purpose;
            already_chosen = matches!(answer.as_ref(), Some(PickerEvent::Chose(id))
                if pick.roster.entries.iter().any(|entry| entry.chosen && &entry.id == id));
        }
    });
    if requested {
        raise_switch(ctx);
        return;
    }
    let Some(answer) = answer else {
        return;
    };
    let chosen = match answer {
        PickerEvent::Chose(id) => Some(id),
        PickerEvent::Dismissed => match purpose {
            PickPurpose::Startup => {
                decline(ctx);
                return;
            },
            PickPurpose::Switch => {
                ctx.runner.update(|ui| ui.persona = None);
                return;
            },
        },
        PickerEvent::CreateRequested => return,
    };
    if purpose == PickPurpose::Switch {
        let Some(profile) = chosen else {
            return;
        };
        if already_chosen
            && shared.store_binding.as_ref().is_some_and(|binding| {
                shared.data_root.as_deref() == Some(binding.root())
                    && binding.matches_current(&profile).unwrap_or(false)
            })
            && shared.storage.is_some()
            && matches!(shared.seal.as_ref(),
                Some(woodshed_views::persona::PracticeSeal::Sealed { persona, .. })
                    if persona == &profile.0)
        {
            ctx.runner.update(|ui| ui.persona = None);
            return;
        }
        ctx.runner.update(|ui| {
            ui.persona = None;
            ui.practice_close_pending = false;
            ui.practice_discard_close = false;
            ui.pending_persona_switch = Some(PendingSwitch {
                profile: profile.clone(),
                decision: Some(SwitchDecision::Retry),
                waiting: false,
                notice: "Saving outgoing practice before switching…".into(),
            });
        });
        resume_switch(shared, ctx);
    } else {
        settle(shared, ctx, chosen.as_ref(), purpose);
    }
}

pub(crate) fn resume_switch(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    let Some(pending) = ctx.runner.state().pending_persona_switch.as_ref() else {
        return;
    };
    if pending.decision.is_none() && !pending.waiting {
        return;
    }
    let root = shared.data_root.clone();
    if let Some(location) = shared.places.pending {
        let binding = shared.store_binding.clone();
        resume_switch_with(shared, ctx, |_| {
            crate::places::open(binding.as_ref(), root.as_deref(), location)
                .unwrap_or_else(crate::storage::pending_store)
        });
        return;
    }
    resume_switch_with(shared, ctx, |profile| match &root {
        Some(root) => open_store_at(root, Some(profile)),
        None => open_store_as(Some(profile)),
    });
}

fn resume_switch_with(
    shared: &mut Shared,
    ctx: &mut Ctx<'_>,
    mut open: impl FnMut(&personae::ProfileId) -> OpenedStore,
) {
    let mut chosen = None;
    ctx.runner
        .update(|ui| chosen = preserve_pending_switch(shared, ui));
    if let Some(profile) = chosen {
        let mut opened = open(&profile);
        opened.seal = match opened.seal {
            woodshed_views::persona::PracticeSeal::Sealed { ref persona, .. }
                if persona != &profile.0 =>
            {
                woodshed_views::persona::PracticeSeal::Pending {
                    reason: format!(
                        "djinn opened persona {persona:?} instead of the selected persona {:?}",
                        profile.0
                    ),
                }
            },
            seal => seal,
        };
        install_store(shared, ctx, opened, PickPurpose::Switch);
    }
}

fn preserve_pending_switch(
    shared: &mut Shared,
    ui: &mut woodshed_views::stage::UiState,
) -> Option<personae::ProfileId> {
    let pending = ui.pending_persona_switch.as_mut()?;
    if pending.decision.is_none() && !pending.waiting {
        return None;
    }
    let decision = pending.decision.take();
    let profile = pending.profile.clone();
    if decision == Some(SwitchDecision::Cancel) {
        shared.places.pending = None;
        crate::hocket::cancel(ui);
        ui.pending_persona_switch = None;
        return None;
    }
    if ui.hocket_exit == Some(woodshed_views::stage::hocket::Exit::Persona) {
        let app = ui.hocket.as_ref()?;
        if app.preservation_pending() {
            pending.decision = decision;
            return None;
        }
        if !app.may_close() {
            crate::hocket::cancel(ui);
            return None;
        }
    }
    let mut outcome = crate::capture_persistence::Preservation::Ready;
    if decision != Some(SwitchDecision::Discard) {
        outcome = crate::capture_persistence::preserve_request(shared, ui);
        if outcome == crate::capture_persistence::Preservation::Ready
            && shared.wav_export.is_finishing()
        {
            outcome = crate::capture_persistence::Preservation::Preparing;
        }
    }
    match outcome {
        crate::capture_persistence::Preservation::Ready => {
            if let Some(pending) = &mut ui.pending_persona_switch {
                pending.waiting = false;
            }
            if crate::hocket::admit(ui, woodshed_views::stage::hocket::Exit::Persona) {
                Some(profile)
            } else {
                if let Some(pending) = &mut ui.pending_persona_switch {
                    pending.waiting = true;
                    pending.decision = decision;
                }
                None
            }
        },
        crate::capture_persistence::Preservation::Preparing => {
            if let Some(pending) = &mut ui.pending_persona_switch {
                pending.waiting = true;
                pending.notice = "Finishing outgoing media work before switching…".into();
            }
            None
        },
        crate::capture_persistence::Preservation::Blocked(reason) => {
            // A failed practice save ends this attempt, including any discard approval.
            if ui.hocket_exit.take().is_some() {
                if let Some(app) = ui.hocket.as_mut() {
                    app.cancel_preservation();
                }
            }
            if let Some(pending) = &mut ui.pending_persona_switch {
                pending.waiting = false;
                pending.notice = reason;
            }
            None
        },
    }
}

fn raise_switch(ctx: &mut Ctx<'_>) {
    let pick = match roster_now() {
        Ok(roster) => PersonaPick::switch(roster),
        Err(error) => {
            eprintln!("[woodshed] cannot read the persona roster: {error}");
            PersonaPick::switch(Roster {
                entries: Vec::new(),
                chosen: personae::ProfileId(String::new()),
                description: "djinn did not answer".into(),
            })
            .with_notice(format!(
                "djinn would not answer ({error}). Practice continues \
                 as the current persona."
            ))
        },
    };
    let mut pick = Some(pick);
    ctx.runner.update(move |ui| ui.persona = pick.take());
}

fn decline(ctx: &mut Ctx<'_>) {
    eprintln!("[woodshed] no persona chosen; this session is not saved");
    ctx.runner.update(woodshed_views::persona::practise_unsaved);
}

fn settle(
    shared: &mut Shared,
    ctx: &mut Ctx<'_>,
    chosen: Option<&personae::ProfileId>,
    purpose: PickPurpose,
) {
    let opened = match shared.data_root.as_deref() {
        Some(root) => open_store_at(root, chosen),
        None => open_store_as(chosen),
    };
    install_store(shared, ctx, opened, purpose);
}

fn install_store(
    shared: &mut Shared,
    ctx: &mut Ctx<'_>,
    opened: OpenedStore,
    purpose: PickPurpose,
) {
    let OpenedStore {
        storage,
        seal,
        binding,
    } = opened;
    let candidate = if purpose == PickPurpose::Switch || binding.is_some() {
        let admitted = (|| {
            if let woodshed_views::persona::PracticeSeal::Pending { reason } = &seal {
                return Err(reason.clone());
            }
            let candidate = crate::session::admit(&storage)?;
            let binding = binding
                .as_ref()
                .ok_or("Incoming store has no admitted owner.")?;
            let profile = shared_pending_profile(ctx)
                .or_else(|| match &seal {
                    woodshed_views::persona::PracticeSeal::Sealed { persona, .. } => {
                        Some(personae::ProfileId(persona.clone()))
                    },
                    _ => None,
                })
                .ok_or("The persona switch is no longer pending.")?;
            if let Some(location) = shared.places.pending {
                binding.confirm(&profile, location)?;
            } else {
                binding.choose_profile(&profile)?;
            }
            binding.remember()?;
            Ok(candidate)
        })();
        match admitted {
            Ok(candidate) => Some(candidate),
            Err(reason) => {
                ctx.runner.update(|ui| {
                    if let Some(pick) = &mut ui.persona {
                        pick.notice = Some(format!("Practice could not open: {reason}. Choose another persona or continue unsaved."));
                    }
                    if let Some(pending) = &mut ui.pending_persona_switch {
                        pending.decision = None;
                        pending.waiting = false;
                        pending.notice = format!("Incoming practice could not open ({reason}). Outgoing practice remains active. Retry or cancel the switch.");
                    }
                });
                return;
            },
        }
    } else {
        None
    };
    let mut candidate = candidate;
    shared.hocket.retire();
    shared.wav_export.revoke_session();
    ctx.runner.update(|ui| {
        if let Some(incoming) = candidate.take() {
            install_persona_state(ui, incoming);
        } else {
            crate::session::restore(&storage, ui);
        }
        ui.persona = None;
        ui.practice_saved = !matches!(seal, woodshed_views::persona::PracticeSeal::Pending { .. });
        ui.seal = Some(seal.clone());
        crate::session::refresh_save_status(&storage, ui);
    });
    ctx.runner.update(|ui| {
        crate::session::ensure_personal_relation_source(&storage, ui);
    });
    let others = binding.as_ref().and_then(|held| held.others());
    shared.arrivals.follow(others);
    shared.seal = Some(seal);
    shared.storage = Some(storage);
    shared.store_binding = binding;
    crate::places::installed(shared, ctx);
    crate::guitar::import_legacy(shared);
}

fn shared_pending_profile(ctx: &Ctx<'_>) -> Option<personae::ProfileId> {
    ctx.runner
        .state()
        .pending_persona_switch
        .as_ref()
        .map(|pending| pending.profile.clone())
}

fn reset_for_persona(ui: &mut woodshed_views::stage::UiState) {
    install_persona_state(ui, woodshed_views::stage::UiState::new());
}

pub(crate) fn install_persona_state(
    ui: &mut woodshed_views::stage::UiState,
    incoming: woodshed_views::stage::UiState,
) {
    let practice_clock_managed = ui.practice_clock_managed;
    let event_clock = ui.event_clock;
    let audio_availability = ui.audio_availability.clone();
    let audio_error = ui.audio_error.clone();
    let system_preferences = ui.system_preferences;
    let appearance = std::mem::take(&mut ui.appearance);
    let midi = std::mem::take(&mut ui.midi);
    let authoring_available = ui.appearance_authoring_available;
    let library_notice = if authoring_available {
        None
    } else {
        ui.appearance_notice.take()
    };
    *ui = incoming;
    ui.practice_clock_managed = practice_clock_managed;
    ui.event_clock = event_clock;
    ui.audio_availability = audio_availability;
    ui.audio_error = audio_error;
    ui.system_preferences = system_preferences;
    ui.appearance = appearance;
    ui.appearance.reset_active();
    ui.appearance.reset_font_editor(&ui.app_settings.appearance);
    ui.midi = midi;
    ui.appearance_authoring_available = authoring_available;
    ui.appearance_notice = library_notice;
}

pub fn seed(shared: &mut Shared, ui: &mut woodshed_views::stage::UiState) {
    ui.persona = shared.pending_roster.take().map(PersonaPick::new);
}

#[cfg(test)]
#[path = "persona/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "persona_preservation_tests.rs"]
mod preservation_tests;

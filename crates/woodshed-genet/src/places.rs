use crate::{
    persona,
    shared::Shared,
    storage::{self, OpenedStore, StoreBinding},
    sync::Ctx,
};
use domain_store::{
    Resident,
    choices::Location,
    places::{Action, Event, Panel},
};
use woodshed_views::{
    persona::{PendingSwitch, PracticeSeal, SwitchDecision},
    stage::{UiState, places::Request},
};

#[derive(Default)]
pub(crate) struct Places {
    pub panel: Panel,
    pub pending: Option<Location>,
    pub imports: Option<domain_store::imports::Service>,
}

fn enabled(shared: &Shared) -> bool {
    shared
        .data_root
        .as_deref()
        .is_some_and(storage::follows_the_persona)
}

pub(crate) fn boot(shared: &mut Shared, ui: &mut UiState, receipt: bool) {
    ui.places.enabled = enabled(shared);
    if ui.places.enabled && !receipt && shared.places.imports.is_none() {
        match storage::imports::serve() {
            Ok(owner) => shared.places.imports = Some(owner),
            Err(reason) => eprintln!("Practice imports unavailable: {reason}"),
        }
    }
    let (Some(storage), Some(binding)) = (&shared.storage, &shared.store_binding) else {
        return;
    };
    if ui.places.enabled {
        if let Err(reason) = crate::session::check_restored(storage, ui) {
            storage.refuse_writes(reason);
            crate::session::refresh_save_status(storage, ui);
            return;
        }
        if let Err(reason) = binding.remember() {
            ui.practice_save_notice = Some(format!("Could not remember this Mere: {reason}"));
        }
    }
}

pub(crate) fn installed(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    shared.places.pending = None;
    shared.places.panel.act(Action::Close);
    let enabled = enabled(shared);
    ctx.runner.update(|ui| {
        ui.places = Default::default();
        ui.places.enabled = enabled;
    });
}

fn focus(ui: &UiState) -> Option<String> {
    if ui.hocket_visible() {
        return ui
            .hocket
            .as_ref()?
            .open_source()
            .map(|(_, source)| music_records::recording::project_node(source.id));
    }
    music_records::practice::working_node(ui.working_sets.active_id)
}

pub(crate) fn poll(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    if shared.places.panel.poll() {
        ctx.runner
            .update(|ui| ui.places.panel = shared.places.panel.model().clone());
    }
}

pub(crate) fn after_dispatch(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    poll(shared, ctx);
    if ctx.runner.state().places.request.is_none() {
        return;
    }
    let mut request = None;
    ctx.runner.update(|ui| request = ui.places.request.take());
    let ui = ctx.runner.state();
    if !enabled(shared)
        || ui.pending_persona_switch.is_some()
        || ui.persona.is_some()
        || ui.practice_close_pending
    {
        return;
    }
    let active = match shared
        .store_binding
        .as_ref()
        .map(StoreBinding::workspace)
        .transpose()
    {
        Ok(current) => current.flatten(),
        Err(reason) => {
            ctx.runner
                .update(|ui| ui.practice_save_notice = Some(reason.clone()));
            return;
        },
    };
    match request {
        Some(Request::Show) => {
            shared.places.panel.open(
                storage::CUSTODY_APP,
                storage::app_declaration(),
                Resident::configured().endpoint,
                storage::WORKSPACE,
                active,
                active.and_then(|_| focus(ui)),
            );
        },
        Some(Request::Act(action)) => {
            if let Some(Event::Open(location)) = shared.places.panel.act(action) {
                shared.places.panel.act(Action::Close);
                if Some(location) != active {
                    if let Err(reason) = switch(shared, ctx, location) {
                        ctx.runner.update(|ui| {
                            ui.practice_save_notice =
                                Some(format!("Could not switch Mere: {reason}"))
                        });
                    }
                }
            }
        },
        None => return,
    }
    ctx.runner
        .update(|ui| ui.places.panel = shared.places.panel.model().clone());
}

pub(crate) fn open(
    binding: Option<&StoreBinding>,
    root: Option<&std::path::Path>,
    location: Location,
) -> Result<OpenedStore, String> {
    match binding {
        Some(binding) => binding.reopen(location),
        None => storage::recover(
            root.ok_or("The practice directory is unavailable.")?,
            location,
        ),
    }
}

fn switch(shared: &mut Shared, ctx: &mut Ctx<'_>, location: Location) -> Result<(), String> {
    let profile = match &shared.seal {
        Some(PracticeSeal::Sealed { persona, .. }) => persona.clone(),
        _ => {
            let recovered = open(None, shared.data_root.as_deref(), location)?;
            let PracticeSeal::Sealed { persona, .. } = recovered.seal else {
                return Err("Unlock the practice persona first.".into());
            };
            persona
        },
    };
    shared.places.pending = Some(location);
    ctx.runner.update(|ui| {
        ui.pending_persona_switch = Some(PendingSwitch {
            profile: personae::ProfileId(profile.clone()),
            decision: Some(SwitchDecision::Retry),
            waiting: false,
            notice: "Saving practice before switching Meres…".into(),
        });
    });
    persona::resume_switch(shared, ctx);
    Ok(())
}

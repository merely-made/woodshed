use cambium_genet_winit_host::AppCtx;
use woodshed_core::audio::{AudioBackend, AudioRequest, CalibrationStatus};
use woodshed_core::loop_plan::{LoopPlan, LooperSource};
use woodshed_core::song::SongDoc;
use woodshed_playback::{admit_playback, publish_state, push_continuous, realize_request};
use woodshed_views::stage::{UiChild, UiState};

use crate::shared::Shared;

pub type Logic = Box<dyn FnMut(&UiState) -> UiChild>;
pub type Ctx<'a> = AppCtx<'a, UiState, Logic, UiChild>;

pub fn after_dispatch(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    crate::guitar::after_dispatch(shared, ctx);
    crate::persona::after_dispatch(shared, ctx);
    crate::places::after_dispatch(shared, ctx);
    crate::arrivals::settle(shared, ctx);
    crate::appearance::after_dispatch(ctx);
    if ctx.runner.state().set_graph_drag_active {
        shared.view_only_dispatches = shared.view_only_dispatches.saturating_add(1);
        return;
    }
    shared.full_dispatch_syncs = shared.full_dispatch_syncs.saturating_add(1);
    crate::pack_io::after_dispatch(shared, ctx);
    crate::suggest::after_dispatch(shared, ctx);
    push_backend(shared, ctx);
    crate::wav_export::after_dispatch(shared, ctx);
    crate::music_export::after_dispatch(shared, ctx);
    crate::arrangement_tool::after_dispatch(shared, ctx);
    crate::hocket_export::after_dispatch(shared, ctx);
    crate::practice_clip::after_dispatch(ctx);
    crate::practice_wav::after_dispatch(shared, ctx);
    midi_devices(shared, ctx);
}

fn commit_personal_relation_intents(
    ui: &mut UiState,
    storage: &mut Option<woodshed_core::storage::SessionStore<crate::storage::HostBackend>>,
) {
    use woodshed_core::personal_relations::{
        AssertionBasis, Author, EdgeId, PersonalRelationSource, Relation, RelationClass,
    };
    use woodshed_views::stage::PersonalRelationIntent;

    if !ui.practice_saved {
        ui.personal_relation_intents.clear();
        return;
    }
    let intents = std::mem::take(&mut ui.personal_relation_intents);
    for intent in intents {
        let Some(store) = storage.as_ref() else {
            ui.personal_relation_notice =
                Some("Personal relation changes are unavailable without a saved session.".into());
            continue;
        };
        let Some(actor) = (match ui.seal.as_ref() {
            Some(woodshed_views::persona::PracticeSeal::Sealed { persona, .. })
                if ui.practice_saved && !persona.trim().is_empty() && persona == persona.trim() =>
            {
                Some(Author::new(persona.clone()))
            },
            _ => None,
        }) else {
            ui.personal_relation_notice = Some(
                "Personal relation changes require a saved session with a sealed persona.".into(),
            );
            continue;
        };
        let Some(current) = ui.personal_relations.as_ref() else {
            ui.personal_relation_notice =
                Some("The personal assertion source is unavailable; no change was saved.".into());
            continue;
        };
        let expected_source_id = match &intent {
            PersonalRelationIntent::Assert {
                expected_source_id, ..
            }
            | PersonalRelationIntent::Confirm {
                expected_source_id, ..
            }
            | PersonalRelationIntent::Withdraw {
                expected_source_id, ..
            } => expected_source_id,
        };
        if current.source_id() != expected_source_id {
            ui.personal_relation_notice = Some(
                "This relation action belongs to a different saved source; reopen the current source before acting.".into(),
            );
            continue;
        }
        let mut candidate = PersonalRelationSource::restore(current.persisted());
        let result = match intent {
            PersonalRelationIntent::Assert {
                expected_source_id: _,
                expected_revision,
                from,
                to,
                note,
                at_ms,
            } => candidate
                .assert_relation(
                    &actor,
                    expected_revision,
                    &from,
                    &to,
                    Relation::new(RelationClass::app("woodshed", 3)).with_label("related"),
                    at_ms,
                    AssertionBasis {
                        note,
                        ..Default::default()
                    },
                )
                .map(|id| Some(id)),
            PersonalRelationIntent::Confirm {
                expected_source_id: _,
                expected_revision,
                id,
                from,
                to,
                at_ms,
            } => serde_json::from_str::<EdgeId>(&id)
                .map_err(|error| {
                    woodshed_core::personal_relations::PersonalRelationError::Commit(
                        error.to_string(),
                    )
                })
                .and_then(|id| {
                    candidate
                        .confirm_exact(&actor, expected_revision, id, &from, &to, at_ms)
                        .map(|()| None)
                }),
            PersonalRelationIntent::Withdraw {
                expected_source_id: _,
                expected_revision,
                id,
                from,
                to,
                at_ms,
            } => serde_json::from_str::<EdgeId>(&id)
                .map_err(|error| {
                    woodshed_core::personal_relations::PersonalRelationError::Commit(
                        error.to_string(),
                    )
                })
                .and_then(|id| {
                    candidate
                        .withdraw_exact(&actor, expected_revision, id, &from, &to, at_ms)
                        .map(|()| None)
                }),
        };
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                ui.personal_relation_notice = Some(error.to_string());
                continue;
            },
        };
        let mut persisted = ui.to_persisted();
        persisted.personal_relations = Some(candidate.persisted());
        let encoded = match persisted.into_local_checkpoint() {
            Ok(encoded) => encoded,
            Err(error) => {
                ui.personal_relation_notice = Some(format!(
                    "Personal relation change could not be encoded; nothing changed: {error}"
                ));
                continue;
            },
        };
        if let Err(error) = store.try_save(&encoded) {
            *storage = None;
            ui.practice_saved = false;
            ui.personal_relation_notice = Some(format!(
                "Session write was not confirmed. This session is now read-only; reopen or switch persona to reconcile stored state. Error: {error}"
            ));
            return;
        }
        ui.personal_relations = Some(candidate);
        ui.personal_relation_notice = Some(match result {
            Some(id) => format!("Personal assertion saved: {id:?}"),
            None => "Personal assertion lifecycle change saved.".into(),
        });
    }
}

pub(crate) fn execute_recorder_request(
    request: &woodshed_core::audio::RecorderRequest,
    session: &std::sync::Arc<()>,
    backend: &mut woodshed_playback::CpalBackend,
    persistence: &mut crate::capture_persistence::CapturePersistence,
    song: Option<&SongDoc>,
    plan: Option<&LoopPlan>,
) -> Result<bool, String> {
    use woodshed_core::audio::{RecorderBacking, RecorderCommand};
    if !request.is_current(session, song, plan) {
        return Err(
            "This queued recorder source or session has changed. Use its current controls.".into(),
        );
    }
    match (&request.backing, &request.command) {
        (RecorderBacking::Set(plan), RecorderCommand::RecordCard(id)) => {
            if plan.index_of(*id).is_none() {
                return Err("That Card is not in the admitted backing.".into());
            }
            persistence.permit_record(
                plan,
                backend
                    .output_sample_rate()
                    .ok_or("Audio output is unavailable.")?,
                backend.capture_snapshot(),
            )?;
            backend.loop_arm_record(*id)?;
            Ok(false)
        },
        (RecorderBacking::Set(plan), RecorderCommand::ClearCard(id)) => {
            if plan.index_of(*id).is_none() {
                return Err("That Card is not in the admitted backing.".into());
            }
            backend.clear_stored_capture(*id)?;
            persistence.forget(*id);
            Ok(true)
        },
        (RecorderBacking::Saved(song), RecorderCommand::RecordSavedBar(id)) => {
            let index = song
                .index_of(*id)
                .ok_or("That bar is absent from the admitted song.")?;
            backend.recorder_arm_saved(index)?;
            Ok(false)
        },
        (RecorderBacking::Saved(song), RecorderCommand::ClearSavedBar(id)) => {
            let index = song
                .index_of(*id)
                .ok_or("That bar is absent from the admitted song.")?;
            backend.recorder_clear_saved(index)?;
            Ok(true)
        },
        (
            _,
            RecorderCommand::StopCapture {
                start_bar,
                capture_epoch,
            },
        ) => {
            backend.recorder_stop_capture(*start_bar, *capture_epoch)?;
            Ok(true)
        },
        _ => Err("The queued recorder target does not match its admitted backing.".into()),
    }
}

fn midi_devices(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    ctx.runner
        .update(|ui| sync_midi_devices(ui, &mut shared.midi));
}

fn sync_midi_devices(ui: &mut UiState, midi: &mut impl woodshed_core::midi::MidiBackend) {
    if std::mem::take(&mut ui.midi.refresh_requested) {
        ui.midi
            .refresh_ports(midi.input_ports(), midi.output_ports());
    }
    let input = ui.midi.selected_input().map(str::to_string);
    midi.connect_input(input.as_deref());
    let output = ui.midi.selected_output().map(str::to_string);
    midi.connect_output(output.as_deref());
    poll_midi_state(ui, midi);
}

pub(crate) fn poll_midi_state(
    ui: &mut UiState,
    midi: &mut impl woodshed_core::midi::MidiBackend,
) -> bool {
    midi.poll();
    copy_midi_state(ui, midi);
    midi.needs_service()
}

pub(crate) fn service_midi(
    runner: &mut cambium::GenetAppRunner<UiState, Logic, UiChild, ()>,
    midi: &mut impl woodshed_core::midi::MidiBackend,
) -> bool {
    midi.poll();
    let shown = &runner.state().midi;
    let current = shown.connected_in.as_deref() == midi.connected_input()
        && shown.connected_out.as_deref() == midi.connected_output()
        && shown.error.as_deref() == midi.error()
        && shown.output_notice.as_deref() == midi.output_status();
    if !current {
        runner.update(|ui| copy_midi_state(ui, midi));
    }
    midi.needs_service()
}

fn copy_midi_state(ui: &mut UiState, midi: &impl woodshed_core::midi::MidiBackend) {
    ui.midi.connected_in = midi.connected_input().map(str::to_string);
    ui.midi.connected_out = midi.connected_output().map(str::to_string);
    ui.midi.error = midi.error().map(str::to_string);
    ui.midi.output_notice = midi.output_status().map(str::to_string);
}

#[cfg(test)]
#[path = "sync/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sync/midi_selection_tests.rs"]
mod midi_selection_tests;

#[path = "sync/backend.rs"]
mod backend;

use backend::push_backend;

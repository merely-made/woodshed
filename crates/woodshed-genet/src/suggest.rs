//! Event-loop ownership of suggestion jobs, reviewed proposals, and acceptance.
mod sources;
mod worker;

use crate::{shared::Shared, storage::HostBackend, sync::Ctx};
use std::sync::{Arc, mpsc};
use woodshed_core::{
    settings::SuggestionSettings,
    storage::SessionStore,
    suggestions::{self, Admitted, Ask, PracticeContext, Sourced},
};
use woodshed_views::{
    persona::PracticeSeal,
    stage::{
        UiState,
        suggestions::{Action, SuggestionRow},
    },
};
use woodshedding::suggestion::Proposal;
use worker::{Pending, Worker};

struct Review {
    admitted: Admitted,
    sourced: Sourced,
    context: PracticeContext,
}

enum Outcome {
    Proposal {
        row: SuggestionRow,
        review: Option<Review>,
        notice: String,
    },
    Directory(Option<std::path::PathBuf>),
    Verification(String),
}

#[derive(Default)]
pub struct SuggestHost {
    worker: Option<Worker>,
    pending: Option<Pending<Result<Outcome, String>>>,
    review: Option<Review>,
    binding: Option<(Arc<()>, SuggestionSettings)>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl SuggestHost {
    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }

    fn worker(&mut self) -> Result<&Worker, String> {
        if self.worker.is_none() {
            self.worker = Some(Worker::start()?);
        }
        Ok(self.worker.as_ref().expect("started above"))
    }

    fn bound(&self, ui: &UiState) -> bool {
        self.binding.as_ref().is_some_and(|(session, settings)| {
            Arc::ptr_eq(session, &ui.audio_session) && settings == &ui.app_settings.suggestions
        })
    }

    fn bind(&mut self, ui: &mut UiState) {
        if self.bound(ui) {
            return;
        }
        self.pending = None;
        self.review = None;
        if let Some(worker) = &self.worker {
            worker.reset_model();
        }
        self.binding = Some((
            ui.audio_session.clone(),
            ui.app_settings.suggestions.clone(),
        ));
        ui.suggestions.row = None;
        ui.suggestions.notice.clear();
        ui.suggestions.busy = false;
    }

    fn ask(&mut self, ui: &mut UiState) -> Result<(), String> {
        self.pending = None;
        self.review = None;
        ui.suggestions.row = None;
        ui.refresh_event_time();
        let settings = ui.app_settings.suggestions.clone();
        let context = suggestions::context(
            &ui.practice_history,
            &ui.set,
            &ui.stage,
            settings.suggestion_context_subjects,
            &ui.suggestions.declined,
            ui.now_ms,
        );
        let session = ui.to_persisted();
        let menu = suggestions::menu(
            &session,
            &ui.stage,
            settings
                .suggestion_menu_size
                .clamp(1, woodshedding::suggestion::MAX_MENU),
            ui.now_ms,
            u32::try_from(settings.suggestion_stale_after_days).unwrap_or(u32::MAX),
        );
        let context = context.for_menu(&menu, &ui.suggestions.declined);
        let tuning = ui.stage.tuning();
        let owner = ui.working_sets.active_id;
        let wake = self.wake.clone();
        self.pending = Some(self.worker()?.submit(wake, move |sources, cancelled| {
            let ask = Ask {
                context: &context,
                menu: &menu,
                compose: settings.suggestion_compose,
                cancelled,
            };
            let (sourced, notice) = sources
                .suggest(&settings, &ask)
                .map_err(|error| error.to_string())?;
            let mut row = SuggestionRow {
                owner,
                source: sourced.origin.label().into(),
                reason: sourced.suggestion.reason.clone(),
                label: String::new(),
                refusal: None,
                preview: None,
            };
            let review = match suggestions::admit(&sourced.suggestion, &menu, &session, &tuning) {
                Ok(admitted) => {
                    row.label = admitted.label().into();
                    row.preview = admitted.cards().first().cloned();
                    Some(Review {
                        admitted,
                        sourced,
                        context,
                    })
                },
                Err(error) => {
                    row.label = match &sourced.suggestion.proposal {
                        Proposal::Pick { choice } => menu
                            .get(usize::from(*choice))
                            .map(|entry| entry.card.label.clone())
                            .unwrap_or_else(|| format!("Choice {choice}")),
                        Proposal::Progression {
                            key, scale, roles, ..
                        } => format!(
                            "{}-chord progression in {scale}, pitch class {}",
                            roles.len(),
                            key.value()
                        ),
                    };
                    row.refusal = Some(error.to_string());
                    None
                },
            };
            Ok(Outcome::Proposal {
                row,
                review,
                notice,
            })
        }));
        ui.suggestions.notice = "Finding practice material…".into();
        ui.suggestions.busy = true;
        Ok(())
    }

    fn accept(
        &mut self,
        ui: &mut UiState,
        store: Option<&SessionStore<HostBackend>>,
    ) -> Result<(), String> {
        let review = self.review.as_ref().ok_or("Ask for a suggestion first.")?;
        ui.refresh_event_time();
        // Check the current Set before writing any private companion. Publish
        // authored fields together after the companion's checked write.
        let mut session = ui.to_persisted();
        suggestions::accept(
            &mut session,
            &review.admitted,
            &review.sourced,
            &review.context,
            ui.now_ms,
        )
        .map_err(|error| error.to_string())?;
        if let Some(bytes) = review.sourced.origin.replay() {
            let reference = store
                .ok_or("An unlocked persona is required to keep a model replay.")?
                .try_write_suggestion_replay(bytes)?;
            if session
                .suggestions
                .accepted
                .last()
                .and_then(|record| record.replay.as_ref())
                != Some(&reference)
            {
                return Err("The stored replay differs from the accepted suggestion.".into());
            }
        }
        ui.set = session.set;
        ui.practice_history = session.practice_history;
        ui.suggestions.ledger = session.suggestions;
        ui.suggestions.notice = format!("Added {} to the Set.", review.admitted.label());
        ui.suggestions.row = None;
        self.review = None;
        Ok(())
    }

    fn action(
        &mut self,
        ui: &mut UiState,
        action: Action,
        store: Option<&SessionStore<HostBackend>>,
    ) -> Result<(), String> {
        if !ui.app_settings.suggestions.suggestions_enabled
            && !matches!(action, Action::ChooseDirectory | Action::Verify)
        {
            return Ok(());
        }
        match action {
            Action::Ask => return self.ask(ui),
            Action::Accept => return self.accept(ui, store),
            Action::Decline | Action::Next => {
                if let Some(row) = ui.suggestions.row.take() {
                    if !row.label.is_empty() && !ui.suggestions.declined.contains(&row.label) {
                        ui.suggestions.declined.push(row.label);
                    }
                }
                self.review = None;
                if action == Action::Next {
                    return self.ask(ui);
                }
                ui.suggestions.notice = "Suggestion declined.".into();
            },
            Action::ChooseDirectory => {
                self.pending = None;
                let wake = self.wake.clone();
                self.pending = Some(self.worker()?.submit(wake, |_, _| {
                    Ok(Outcome::Directory(
                        rfd::FileDialog::new()
                            .set_title("Choose a local suggestion model")
                            .pick_folder(),
                    ))
                }));
                ui.suggestions.busy = true;
            },
            Action::Verify => {
                let (reference, expected) = ui
                    .suggestions
                    .ledger
                    .accepted
                    .iter()
                    .rev()
                    .find_map(|record| Some((record.replay.as_ref()?, record.suggestion.clone())))
                    .ok_or("No accepted model replay is available.")?;
                let bytes = store
                    .ok_or("An unlocked persona is required to read a model replay.")?
                    .try_read_suggestion_replay(reference)?;
                let settings = ui.app_settings.suggestions.clone();
                let wake = self.wake.clone();
                self.pending = None;
                self.pending = Some(self.worker()?.submit(wake, move |sources, _| {
                    let notice = match sources.verify(&settings, &bytes) {
                        Ok(replayed) if replayed == expected => {
                            "Accepted suggestion replay verified.".into()
                        },
                        Ok(_) => "The replay differs from the accepted suggestion.".into(),
                        Err(error) => error,
                    };
                    Ok(Outcome::Verification(notice))
                }));
                ui.suggestions.notice = "Verifying accepted replay…".into();
                ui.suggestions.busy = true;
            },
        }
        Ok(())
    }

    fn refuse(&mut self, ui: &mut UiState, reason: String) {
        self.review = None;
        ui.suggestions.notice.clear();
        if let Some(row) = ui.suggestions.row.as_mut() {
            row.refusal = Some(reason);
            row.preview = None;
        } else {
            ui.suggestions.row = Some(SuggestionRow {
                label: String::new(),
                refusal: Some(reason),
                reason: String::new(),
                source: format!("{:?}", ui.app_settings.suggestions.suggestion_source),
                preview: None,
                owner: ui.working_sets.active_id,
            });
        }
    }

    fn finish(&mut self, ui: &mut UiState, result: Result<Outcome, String>) {
        ui.suggestions.busy = false;
        match result {
            Ok(Outcome::Proposal {
                row,
                review,
                notice,
            }) => {
                let stale = review.as_ref().and_then(|review| {
                    review
                        .admitted
                        .check_set(ui.working_sets.active_id, &ui.set)
                        .err()
                });
                ui.suggestions.row = Some(row);
                ui.suggestions.notice = notice;
                self.review = review;
                if let Some(reason) = stale {
                    self.refuse(ui, reason.to_string());
                }
            },
            Ok(Outcome::Directory(Some(dir))) => {
                ui.app_settings.suggestions.suggestion_model_dir = Some(dir)
            },
            Ok(Outcome::Directory(None)) => {},
            Ok(Outcome::Verification(note)) => ui.suggestions.notice = note,
            Err(error) => self.refuse(ui, error),
        }
    }
}

pub fn poll(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    let host = &mut shared.suggest;
    let Some(job) = &host.pending else {
        return;
    };
    let result = match job.receiver.try_recv() {
        Ok(result) => result,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(mpsc::TryRecvError::Disconnected) => Err("The suggestion worker stopped.".into()),
    };
    host.pending = None;
    ctx.runner.update(|ui| {
        if host.bound(ui) {
            host.finish(ui, result);
        } else {
            host.bind(ui);
        }
    });
    crate::sync::after_dispatch(shared, ctx);
}

pub fn after_dispatch(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    let host = &mut shared.suggest;
    let state = ctx.runner.state();
    if host.bound(state) && state.suggestions.action.is_none() {
        return;
    }
    let needs_store = match state.suggestions.action {
        Some(Action::Verify) => true,
        Some(Action::Accept) => host
            .review
            .as_ref()
            .is_some_and(|review| review.sourced.origin.replay().is_some()),
        _ => false,
    };
    let sealed = needs_store
        && matches!(shared.seal, Some(PracticeSeal::Sealed { .. }))
        && shared
            .store_binding
            .as_ref()
            .is_some_and(|binding| binding.is_unlocked());
    let store = shared.storage.as_ref().filter(|_| sealed);
    ctx.runner.update(|ui| {
        host.bind(ui);
        let Some(action) = ui.suggestions.action.take() else {
            return;
        };
        if let Err(error) = host.action(ui, action, store) {
            if matches!(action, Action::Verify | Action::ChooseDirectory) {
                ui.suggestions.notice = error;
            } else {
                host.refuse(ui, error);
            }
        }
    });
}

#[cfg(test)]
mod tests;

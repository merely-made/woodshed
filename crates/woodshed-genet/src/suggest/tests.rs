use super::*;
use std::time::Duration;
use woodshed_core::{audio::AudioRequest, settings::SuggestionSourceChoice};

fn review(host: &mut SuggestHost, ui: &mut UiState) {
    host.bind(ui);
    host.action(ui, Action::Ask, None).unwrap();
    let job = host.pending.take().unwrap();
    let result = job.receiver.recv_timeout(Duration::from_secs(10)).unwrap();
    host.finish(ui, result);
    assert!(
        ui.suggestions
            .row
            .as_ref()
            .is_some_and(|r| r.refusal.is_none())
    );
}

#[test]
fn worker_preview_decline_and_late_accept_preserve_current_set_and_ledger() {
    let mut ui = UiState::new();
    let mut host = SuggestHost::default();
    review(&mut host, &mut ui);
    let old_cursor = ui.set.cursor;
    let label = ui.suggestions.row.as_ref().unwrap().label.clone();
    ui.preview_suggestion();
    assert!(matches!(
        ui.audio_requests.last(),
        Some(AudioRequest::Audition(_))
    ));
    assert_eq!(ui.set.cursor, old_cursor);
    assert!(ui.set.cards.is_empty());
    assert!(ui.practice_history.is_empty());
    host.action(&mut ui, Action::Decline, None).unwrap();
    assert_eq!(ui.suggestions.declined, [label.clone()]);
    review(&mut host, &mut ui);
    assert_ne!(ui.suggestions.row.as_ref().unwrap().label, label);
    ui.create_working_set();
    assert!(
        host.action(&mut ui, Action::Accept, None)
            .unwrap_err()
            .contains("working Set changed")
    );
    assert!(ui.set.cards.is_empty());
    assert!(ui.suggestions.ledger.accepted.is_empty());
    review(&mut host, &mut ui);
    host.action(&mut ui, Action::Accept, None).unwrap();
    assert_eq!(ui.set.cards.len(), 1);
    assert_eq!(ui.suggestions.ledger.accepted.len(), 1);
}

#[test]
fn delivery_refuses_a_result_checked_before_a_same_owner_edit() {
    let mut ui = UiState::new();
    let mut host = SuggestHost::default();
    host.bind(&mut ui);
    host.action(&mut ui, Action::Ask, None).unwrap();
    let job = host.pending.take().unwrap();
    let result = job.receiver.recv_timeout(Duration::from_secs(10)).unwrap();
    ui.stage_current(None);
    host.finish(&mut ui, result);
    let row = ui.suggestions.row.as_ref().unwrap();
    assert!(
        row.refusal
            .as_deref()
            .unwrap()
            .contains("working Set changed")
    );
    assert!(row.preview.is_none());
    assert!(host.review.is_none());
    assert_eq!(ui.set.cards.len(), 1);
    assert!(ui.suggestions.ledger.accepted.is_empty());
}

#[test]
fn restored_persona_drops_declined_labels_and_cannot_accept_an_old_review() {
    let mut ui = UiState::new();
    let mut host = SuggestHost::default();
    review(&mut host, &mut ui);
    ui.suggestions
        .declined
        .push("Private earlier choice".into());
    let empty = woodshed_core::storage::PersistedSession::default();
    ui.apply_persisted(&empty, Default::default());
    host.bind(&mut ui);
    assert!(ui.suggestions.declined.is_empty());
    assert!(ui.suggestions.row.is_none());
    assert!(host.action(&mut ui, Action::Accept, None).is_err());
    assert!(ui.set.cards.is_empty());
}

#[test]
fn missing_model_falls_back_and_names_the_actual_source() {
    let mut ui = UiState::new();
    ui.app_settings.suggestions.suggestion_source = SuggestionSourceChoice::Model;
    let mut host = SuggestHost::default();
    review(&mut host, &mut ui);
    assert_eq!(ui.suggestions.row.as_ref().unwrap().source, "Rules");
    assert!(ui.suggestions.notice.contains("Model unavailable:"));
    assert!(ui.suggestions.notice.contains("Using Rules."));
}

#[test]
fn a_second_job_cancels_running_work_and_only_wakes_for_the_current_answer() {
    let worker = Worker::start().unwrap();
    let (started, wait_started) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    let (notified, wakes) = mpsc::channel();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        notified.send(()).unwrap();
    });
    let old = worker.submit(Some(wake.clone()), move |_, stop| {
        started.send(()).unwrap();
        wait_release.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(stop());
        Ok(1)
    });
    wait_started.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(old);
    let new = worker.submit(Some(wake), |_, _| Ok(2));
    release.send(()).unwrap();
    assert_eq!(
        new.receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
        Ok(2)
    );
    wakes.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(wakes.try_recv().is_err());
}

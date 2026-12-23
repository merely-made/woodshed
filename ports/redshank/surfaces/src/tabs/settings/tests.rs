use super::*;
use crate::tabs::tests_support::{click, commands, markup, runner};

fn settings_state() -> RedshankSurfaceState {
    RedshankSurfaceState {
        cache_used_bytes: 1_412 * 1024 * 1024,
        microphone_label: Some("System default · 48 kHz mono WAV".into()),
        ..Default::default()
    }
}

#[test]
fn every_section_and_control_kind_is_present() {
    let markup = markup(settings_state(), panel);
    for word in ["PLAYBACK", "CAPTURE", "STORAGE", "FEEDS · APPEARANCE"] {
        assert!(markup.contains(word), "missing section {word}");
    }
    assert!(markup.contains("rs-stepper"));
    assert!(markup.contains("rs-segment-on"));
    assert!(markup.contains("role=\"switch\""));
    assert!(markup.contains("rs-readout"));
    assert!(markup.contains("1.4 GiB"));
    assert!(markup.contains("System default · 48 kHz mono WAV"));
    assert!(markup.contains("rs-settings-swatch"));
}

#[test]
fn skip_steppers_emit_update_settings_with_the_changed_field() {
    let mut runner = runner(settings_state(), panel);
    click(&mut runner, "Increase Skip forward");
    click(&mut runner, "Decrease Skip back");
    let commands = commands(&mut runner);
    assert!(matches!(
        &commands[0],
        CompactCommand::UpdateSettings(settings) if settings.skip_forward_ms == 35_000
    ));
    assert!(matches!(
        &commands[1],
        CompactCommand::UpdateSettings(settings) if settings.skip_backward_ms == 10_000
    ));
}

#[test]
fn cache_budget_stepper_moves_by_256_mib() {
    let mut runner = runner(settings_state(), panel);
    click(&mut runner, "Increase Offline cache budget");
    assert!(matches!(
        &commands(&mut runner)[0],
        CompactCommand::UpdateSettings(settings)
            if settings.cache_budget_bytes == 2304 * 1024 * 1024
    ));
}

#[test]
fn feed_limit_steps_by_one_mib_and_stays_bounded() {
    for (initial, label, expected) in [
        (8, "Increase Feed size limit", 9),
        (8, "Decrease Feed size limit", 7),
        (1, "Decrease Feed size limit", 1),
        (32, "Increase Feed size limit", 32),
    ] {
        let mut state = settings_state();
        state.settings.feed_max_bytes = initial * 1024 * 1024;
        let mut runner = runner(state, panel);
        click(&mut runner, label);
        assert!(matches!(
            &commands(&mut runner)[0],
            CompactCommand::UpdateSettings(settings)
                if settings.feed_max_bytes == expected * 1024 * 1024
        ));
    }
}

#[test]
fn reaction_offset_steps_by_one_second() {
    let mut runner = runner(settings_state(), panel);
    click(&mut runner, "Increase Reaction offset");
    assert!(matches!(
        &commands(&mut runner)[0],
        CompactCommand::UpdateSettings(settings) if settings.reaction_offset_ms == 1_000
    ));
}

fn changed_alignment_settings(settings: ListenerSettings, label: &str) -> ListenerSettings {
    let mut state = settings_state();
    state.settings = settings;
    let mut runner = runner(state, panel);
    click(&mut runner, label);
    let mut emitted = commands(&mut runner);
    assert_eq!(emitted.len(), 1);
    match emitted.remove(0) {
        CompactCommand::UpdateSettings(settings) => settings,
        other => panic!("expected persistent settings, got {other:?}"),
    }
}

#[test]
fn fingerprint_window_persists_disable_and_bounded_capture_choices() {
    let html = markup(settings_state(), panel);
    assert!(html.contains("0 disables capture"));
    for (before, label, after) in [
        (20_000, "Increase Audio fingerprint window", 25_000),
        (20_000, "Decrease Audio fingerprint window", 15_000),
        (5_000, "Decrease Audio fingerprint window", 0),
        (0, "Decrease Audio fingerprint window", 0),
        (0, "Increase Audio fingerprint window", 5_000),
        (60_000, "Increase Audio fingerprint window", 60_000),
    ] {
        let initial = ListenerSettings {
            alignment_window_ms: before,
            reaction_offset_ms: 3_000,
            ..Default::default()
        };
        let expected = ListenerSettings {
            alignment_window_ms: after,
            ..initial.clone()
        };
        assert_eq!(changed_alignment_settings(initial, label), expected);
    }
}

#[test]
fn alignment_score_persists_similarity_threshold_between_800_and_990() {
    assert!(
        markup(settings_state(), panel).contains("similarity threshold, not a probability")
    );
    for (before, label, after) in [
        (940, "Increase Minimum alignment score", 950),
        (940, "Decrease Minimum alignment score", 930),
        (800, "Decrease Minimum alignment score", 800),
        (990, "Increase Minimum alignment score", 990),
    ] {
        let initial = ListenerSettings {
            alignment_min_confidence_per_mille: before,
            reaction_offset_ms: 3_000,
            ..Default::default()
        };
        let expected = ListenerSettings {
            alignment_min_confidence_per_mille: after,
            ..initial.clone()
        };
        assert_eq!(changed_alignment_settings(initial, label), expected);
    }
}

#[test]
fn alignment_search_limit_persists_hour_steps_and_caps_at_one_day() {
    const HOUR: u64 = 3_600_000;
    for (before, label, after) in [
        (6 * HOUR, "Increase Alignment search limit", 7 * HOUR),
        (6 * HOUR, "Decrease Alignment search limit", 5 * HOUR),
        (HOUR, "Decrease Alignment search limit", HOUR),
        (24 * HOUR, "Increase Alignment search limit", 24 * HOUR),
    ] {
        let initial = ListenerSettings {
            alignment_max_search_ms: before,
            reaction_offset_ms: 3_000,
            ..Default::default()
        };
        let expected = ListenerSettings {
            alignment_max_search_ms: after,
            ..initial.clone()
        };
        assert_eq!(changed_alignment_settings(initial, label), expected);
    }
}

#[test]
fn duck_level_steps_by_five_percent_and_stops_at_the_ends() {
    let mut floor = settings_state();
    floor.settings.duck_volume_percent = 0;
    let mut at_floor = runner(floor, panel);
    let mut runner = runner(settings_state(), panel);
    click(&mut runner, "Increase Duck to");
    click(&mut runner, "Decrease Duck to");
    click(&mut at_floor, "Decrease Duck to");
    let stepped = commands(&mut runner);
    assert!(matches!(
        &stepped[0],
        CompactCommand::UpdateSettings(settings) if settings.duck_volume_percent == 15
    ));
    assert!(matches!(
        &stepped[1],
        CompactCommand::UpdateSettings(settings) if settings.duck_volume_percent == 5
    ));
    assert!(matches!(
        &commands(&mut at_floor)[0],
        CompactCommand::UpdateSettings(settings) if settings.duck_volume_percent == 0
    ));
}

#[test]
fn capture_behaviour_and_privacy_segments_emit_their_fields() {
    let mut runner = runner(settings_state(), panel);
    click(&mut runner, "While recording: duck");
    click(&mut runner, "New notes are: shareable");
    let commands = commands(&mut runner);
    assert!(matches!(
        &commands[0],
        CompactCommand::UpdateSettings(settings)
            if settings.capture_playback == CapturePlaybackBehavior::Duck
    ));
    assert!(matches!(
        &commands[1],
        CompactCommand::UpdateSettings(settings)
            if settings.note_privacy == NotePrivacy::Shareable
    ));
}

#[test]
fn toggles_flip_their_field() {
    let mut runner = runner(settings_state(), panel);
    click(&mut runner, "Automatic download of new episodes");
    click(&mut runner, "Reclaim least-recent downloads automatically");
    click(&mut runner, "Resume playback after capture");
    let commands = commands(&mut runner);
    assert!(matches!(
        &commands[0],
        CompactCommand::UpdateSettings(settings) if settings.auto_download
    ));
    assert!(matches!(
        &commands[1],
        CompactCommand::UpdateSettings(settings) if settings.auto_reclaim
    ));
    assert!(matches!(
        &commands[2],
        CompactCommand::UpdateSettings(settings) if !settings.resume_after_capture
    ));
}

#[test]
fn rate_segment_sets_the_backend_and_the_store() {
    let mut runner = runner(settings_state(), panel);
    click(&mut runner, "Rate: 1.2×");
    let commands = commands(&mut runner);
    assert_eq!(commands[0], CompactCommand::SetRate(120));
    assert!(matches!(
        &commands[1],
        CompactCommand::UpdateSettings(settings) if settings.playback_rate_percent == 120
    ));
}

#[test]
fn refresh_seed_and_mode_segments_emit_their_fields() {
    let mut runner = runner(settings_state(), panel);
    click(&mut runner, "Refresh subscriptions: daily");
    click(&mut runner, "Seed: brand shell");
    click(&mut runner, "Mode: hc dark");
    let commands = commands(&mut runner);
    assert!(matches!(
        &commands[0],
        CompactCommand::UpdateSettings(settings)
            if settings.refresh_schedule == RefreshSchedule::Daily
    ));
    assert!(matches!(
        &commands[1],
        CompactCommand::UpdateSettings(settings) if settings.seed == ThemeSeed::BrandShell
    ));
    assert!(matches!(
        &commands[2],
        CompactCommand::UpdateSettings(settings) if settings.mode == ThemeMode::HcDark
    ));
}

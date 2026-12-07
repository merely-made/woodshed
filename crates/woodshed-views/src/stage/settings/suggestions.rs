use crate::stage::{
    UiChild, UiState,
    suggestions::{Action, button},
};
use cambium::{clickable, el, text};
use woodshed_core::settings::{SuggestionPlacement, SuggestionSettings, SuggestionSourceChoice};
use woodshedding::suggestion::MAX_MENU;

fn edit(
    label: String,
    class: &'static str,
    change: impl Fn(&mut SuggestionSettings) + 'static,
) -> UiChild {
    Box::new(clickable(
        el("button", text(label.clone()))
            .attr("class", format!("t-btn {class}"))
            .attr("aria-label", label),
        move |ui: &mut UiState, _| change(&mut ui.app_settings.suggestions),
    ))
}

fn amount(
    label: &'static str,
    value: usize,
    field: fn(&mut SuggestionSettings) -> &mut usize,
    step: usize,
    minimum: usize,
    maximum: usize,
) -> UiChild {
    let adjust = |increase: bool| {
        let name = if increase { "Increase" } else { "Decrease" };
        Box::new(clickable(
            el("button", text(if increase { "+" } else { "−" }))
                .attr("class", "t-btn t-narrow")
                .attr("aria-label", format!("{name} {label}")),
            move |ui: &mut UiState, _| {
                let current = field(&mut ui.app_settings.suggestions);
                *current = (if increase {
                    current.saturating_add(step)
                } else {
                    current.saturating_sub(step)
                })
                .clamp(minimum, maximum);
            },
        )) as UiChild
    };
    Box::new(
        el(
            "div",
            (
                el("span", text(format!("{label}: {value}"))),
                adjust(false),
                adjust(true),
            ),
        )
        .attr("class", "set-toolbar"),
    )
}

pub(super) fn page(ui: &UiState) -> UiChild {
    let s = &ui.app_settings.suggestions;
    let on = |enabled| if enabled { "on" } else { "off" };
    let mut controls: Vec<UiChild> = vec![
        Box::new(el("div", text("Suggestions")).attr("class", "settings-heading")),
        edit(
            format!("Practice suggestions: {}", on(s.suggestions_enabled)),
            "suggest-settings-enabled",
            |s| s.suggestions_enabled = !s.suggestions_enabled,
        ),
        edit(
            format!("Source: {:?}", s.suggestion_source),
            "suggest-source",
            |s| {
                s.suggestion_source = match s.suggestion_source {
                    SuggestionSourceChoice::Rules => SuggestionSourceChoice::Model,
                    SuggestionSourceChoice::Model => SuggestionSourceChoice::Rules,
                }
            },
        ),
        amount(
            "Menu size",
            s.suggestion_menu_size,
            |s| &mut s.suggestion_menu_size,
            1,
            1,
            MAX_MENU,
        ),
        edit(
            format!("Compose progressions: {}", on(s.suggestion_compose)),
            "suggest-settings-compose",
            |s| s.suggestion_compose = !s.suggestion_compose,
        ),
        amount(
            "History subjects",
            s.suggestion_context_subjects,
            |s| &mut s.suggestion_context_subjects,
            1,
            0,
            woodshed_core::suggestions::MAX_CONTEXT_SUBJECTS,
        ),
        amount(
            "Days before material counts as stale",
            s.suggestion_stale_after_days,
            |s| &mut s.suggestion_stale_after_days,
            1,
            0,
            365,
        ),
        Box::new(
            el(
                "div",
                text(s.suggestion_model_dir.as_ref().map_or_else(
                    || "No model folder selected".into(),
                    |path| path.display().to_string(),
                )),
            )
            .attr("class", "settings-line"),
        ),
        button(
            "Choose model folder…",
            "Choose local model folder",
            "suggest-settings-dir",
            Action::ChooseDirectory,
        ),
        edit(
            format!("Model placement: {:?}", s.suggestion_model_placement),
            "suggest-settings-placement",
            |s| {
                s.suggestion_model_placement = match s.suggestion_model_placement {
                    SuggestionPlacement::ResidentQ8 => SuggestionPlacement::ResidentF32,
                    SuggestionPlacement::ResidentF32 => SuggestionPlacement::StreamedF32,
                    SuggestionPlacement::StreamedF32 => SuggestionPlacement::ResidentQ8,
                }
            },
        ),
        edit(
            format!(
                "Integrated GPU when there is no discrete one: {}",
                on(s.suggestion_allow_integrated_gpu)
            ),
            "suggest-settings-integrated",
            |s| s.suggestion_allow_integrated_gpu = !s.suggestion_allow_integrated_gpu,
        ),
        amount(
            "Decision token limit",
            s.suggestion_max_tokens,
            |s| &mut s.suggestion_max_tokens,
            32,
            1,
            usize::MAX,
        ),
        edit(
            format!("Keep accepted replays: {}", on(s.suggestion_keep_replay)),
            "suggest-settings-replay",
            |s| s.suggestion_keep_replay = !s.suggestion_keep_replay,
        ),
    ];
    if s.suggestion_model_dir.is_some() {
        controls.push(edit(
            "Clear model folder".into(),
            "suggest-settings-clear-dir",
            |s| s.suggestion_model_dir = None,
        ));
    }
    if ui
        .suggestions
        .ledger
        .accepted
        .iter()
        .any(|record| record.replay.is_some())
    {
        controls.push(button(
            "Verify latest replay",
            "Verify latest accepted model replay",
            "suggest-settings-verify",
            Action::Verify,
        ));
    }
    if !ui.suggestions.notice.is_empty() {
        controls.push(Box::new(
            el("div", text(ui.suggestions.notice.clone())).attr("role", "status"),
        ));
    }
    Box::new(el("div", controls).attr("class", "board settings-page"))
}

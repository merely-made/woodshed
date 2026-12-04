//! Transient suggestion tray. Only its accepted ledger enters a checkpoint.
use super::{UiChild, UiState};
use cambium::{FocusEvent, FocusPhase, clickable, el, on_focus, text};
use woodshed_core::suggestions::SuggestionLedger;
use woodshedding::{identity::WorkingSetId, rehearsal::Card};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Ask,
    Accept,
    Decline,
    Next,
    ChooseDirectory,
    Verify,
}

pub struct SuggestionRow {
    pub label: String,
    pub reason: String,
    pub source: String,
    pub refusal: Option<String>,
    pub preview: Option<Card>,
    pub owner: WorkingSetId,
}

#[derive(Default)]
pub struct SuggestionTray {
    pub ledger: SuggestionLedger,
    pub action: Option<Action>,
    pub busy: bool,
    pub notice: String,
    pub row: Option<SuggestionRow>,
    pub declined: Vec<String>,
}

pub(super) fn button(label: &str, name: &str, class: &'static str, action: Action) -> UiChild {
    Box::new(clickable(
        el("button", text(label.to_owned()))
            .attr("class", format!("t-btn {class}"))
            .attr("aria-label", name.to_owned()),
        move |ui: &mut UiState, _| ui.suggestions.action = Some(action),
    ))
}

pub(super) fn ask_button(ui: &UiState) -> Option<UiChild> {
    ui.app_settings.suggestions.suggestions_enabled.then(|| {
        button(
            "Suggest",
            "Suggest practice material",
            "suggest-ask",
            Action::Ask,
        )
    })
}

impl UiState {
    pub fn preview_suggestion(&mut self) {
        let Some(card) = self
            .suggestions
            .row
            .as_ref()
            .filter(|row| row.owner == self.working_sets.active_id)
            .and_then(|row| row.preview.as_ref())
        else {
            return;
        };
        match self
            .stage
            .card_sounding_pitches_at_tempo(card, self.transport.bpm)
        {
            Ok(preview) => self.request_observed_preview(preview, None, None, None),
            Err(error) => self.suggestions.notice = format!("Preview unavailable: {error}"),
        }
    }
}

pub(super) fn row(ui: &UiState) -> Option<UiChild> {
    if !ui.app_settings.suggestions.suggestions_enabled {
        return None;
    }
    let tray = &ui.suggestions;
    let mut children = Vec::<UiChild>::new();
    if !tray.notice.is_empty() {
        children.push(Box::new(
            el("div", text(tray.notice.clone())).attr("role", "status"),
        ));
    }
    if let Some(row) = &tray.row {
        if let Some(reason) = &row.refusal {
            children.push(Box::new(
                el("div", text(format!("Refused: {reason}"))).attr("role", "status"),
            ));
        } else {
            children.push(Box::new(cambium::focusable(on_focus(
                el("button", text(row.label.clone()))
                    .attr("class", "t-btn suggest-preview")
                    .attr("aria-label", format!("Preview {}", row.label)),
                |ui: &mut UiState, event: FocusEvent| {
                    if event.phase == FocusPhase::Gained {
                        ui.preview_suggestion();
                    }
                },
            ))));
        }
        children.push(Box::new(
            el("span", text(row.source.clone()))
                .attr("class", "set-card-kind suggest-source-badge"),
        ));
        if !row.reason.is_empty() {
            children.push(Box::new(
                el("span", text(row.reason.clone())).attr("class", "suggest-reason"),
            ));
        }
        if row.refusal.is_none() {
            children.push(button(
                "Accept",
                "Accept practice suggestion",
                "suggest-accept",
                Action::Accept,
            ));
            children.push(button(
                "Decline",
                "Decline practice suggestion",
                "suggest-decline",
                Action::Decline,
            ));
        }
        children.push(button(
            "Next",
            "Show next practice suggestion",
            "suggest-next",
            Action::Next,
        ));
    }
    (!children.is_empty())
        .then(|| Box::new(el("div", children).attr("class", "suggestion-row")) as UiChild)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cambium_genet_winit_host::{Harness, HostHooks, Init, KeyPress, NamedKey};
    use taproot::Selector;
    use woodshed_core::audio::AudioRequest;

    fn tray(ui: &UiState) -> UiChild {
        Box::new(el("section", (ask_button(ui), row(ui))))
    }

    #[test]
    fn keyboard_focus_previews_only_the_suggested_card_and_controls_have_names() {
        let mut ui = UiState::new();
        let card = ui.stage.card_from_lens().expect("catalog material");
        ui.suggestions.row = Some(SuggestionRow {
            owner: ui.working_sets.active_id,
            label: card.label.clone(),
            source: "Rules".into(),
            reason: "Test".into(),
            refusal: None,
            preview: Some(card),
        });
        let mut host = Harness::with_hooks(
            Init {
                sheet: crate::appearance::appearance_stylesheet(&ui),
                state: ui,
                logic: tray as fn(&UiState) -> UiChild,
                fonts: vec![],
                images: vec![],
            },
            HostHooks::inert(),
        );
        host.layout_at(960., 720.);
        let projection = host.a11y_projection();
        for name in [
            "Suggest practice material",
            "Accept practice suggestion",
            "Decline practice suggestion",
            "Show next practice suggestion",
        ] {
            assert!(
                host.with_dom(|dom| !taproot::matching_with_projection(
                    dom,
                    &Selector::role("button").with_attr("aria-label", name),
                    &projection
                )
                .is_empty()),
                "{name}"
            );
        }
        host.press_key(&KeyPress::named(NamedKey::Tab));
        host.press_key(&KeyPress::named(NamedKey::Tab));
        assert!(matches!(
            host.state().audio_requests.last(),
            Some(AudioRequest::Audition(_))
        ));
        assert!(host.state().set.cards.is_empty());
        assert_eq!(host.state().set.cursor, 0);
        assert!(host.state().suggestions.ledger.accepted.is_empty());
    }
}

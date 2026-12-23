use cambium::{el, lens, map_action, text, CommandState};
use cambium::persona_picker::{persona_picker_focused, picker_state, PickerEvent};
use dramatis::roster::Roster;

use crate::stage::{UiChild, UiState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickPurpose {
    Startup,
    Switch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchDecision {
    Retry,
    Discard,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PracticeSide {
    This,
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PracticeDifference {
    pub reason: Option<String>,
    pub chosen: Option<PracticeSide>,
    pub problem: Option<String>,
}

pub struct PendingSwitch {
    pub profile: personae::ProfileId,
    pub decision: Option<SwitchDecision>,
    pub waiting: bool,
    pub notice: String,
}

pub struct PersonaPick {
    pub purpose: PickPurpose,
    pub roster: Roster,
    pub picker: CommandState,
    pub outcome: Option<PickerEvent>,
    pub notice: Option<String>,
}

impl PersonaPick {
    pub fn new(roster: Roster) -> Self {
        Self::for_purpose(roster, PickPurpose::Startup)
    }

    pub fn switch(roster: Roster) -> Self {
        Self::for_purpose(roster, PickPurpose::Switch)
    }

    fn for_purpose(roster: Roster, purpose: PickPurpose) -> Self {
        Self {
            purpose,
            roster,
            picker: picker_state(),
            outcome: None,
            notice: None,
        }
    }

    pub fn with_notice(mut self, notice: impl Into<String>) -> Self {
        self.notice = Some(notice.into());
        self
    }

    pub fn record(&mut self, event: PickerEvent) {
        match event {
            PickerEvent::CreateRequested => {
                self.notice = Some(
                    "Woodshed cannot mint a persona yet. Create one with the \
                     personae-vault tool, or choose one below."
                        .into(),
                );
            }
            chosen_or_dismissed => {
                self.notice = None;
                self.outcome = Some(chosen_or_dismissed);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PracticeSeal {
    Sealed { persona: String, protection: String },
    Pending { reason: String },
}

impl PracticeSeal {
    pub fn summary(&self) -> String {
        match self {
            Self::Sealed {
                persona,
                protection,
            } => {
                format!("Practising as {persona}. Sealed with {protection}.")
            }
            Self::Pending { reason } => {
                format!("Identity pending: {reason}. Practice is not saved until djinn unlocks.")
            }
        }
    }
}

pub fn dismissed() -> PickerEvent {
    PickerEvent::Dismissed
}

pub fn practise_unsaved(ui: &mut UiState) {
    ui.persona = None;
    ui.practice_saved = false;
}

pub fn unsaved_notice(ui: &UiState) -> Option<UiChild> {
    if ui.practice_saved {
        return None;
    }
    let reason = ui.practice_save_notice.clone().unwrap_or_else(|| match &ui.seal {
        Some(PracticeSeal::Pending { reason }) => {
            format!("Practice is not being saved: {reason}.")
        },
        Some(PracticeSeal::Sealed { .. }) => "Practice save is unconfirmed.".into(),
        None => "Practice is not being saved: no persona was chosen.".into(),
    });
    Some(Box::new(
        el("div", text("Not saving"))
            .attr("class", "unsaved")
            .attr("role", "status")
            .attr(
                "aria-label",
                reason,
            ),
    ))
}

pub fn persona_gate(pick: &PersonaPick) -> UiChild {
    let roster = pick.roster.clone();
    let picker = map_action(
        lens(
            move |state: &mut CommandState| persona_picker_focused(state, &roster),
            |ui: &mut UiState| {
                &mut ui
                    .persona
                    .as_mut()
                    .expect("the persona gate renders only while a pick is open")
                    .picker
            },
        ),
        |ui: &mut UiState, event: PickerEvent| {
            if let Some(pick) = ui.persona.as_mut() {
                pick.record(event);
            }
        },
    );
    let notice = pick.notice.as_ref().map(|notice| {
        el("div", text(notice.clone()))
            .attr("class", "persona-notice")
            .attr("role", "status")
    });
    Box::new(
        el(
            "div",
            el(
                "div",
                (
                    el("div", text("Who is practising?")).attr("class", "persona-title"),
                    el("div", text(pick.roster.description.clone())).attr("class", "persona-vault"),
                    Box::new(picker) as UiChild,
                    notice,
                    el(
                        "div",
                        text(match pick.purpose {
                            PickPurpose::Startup => {
                                "Escape practises without a persona. Nothing is saved."
                            }
                            PickPurpose::Switch => {
                                "Escape keeps practising as the current persona."
                            }
                        }),
                    )
                    .attr("class", "persona-hint"),
                ),
            )
            .attr("class", "persona-card")
            .attr("role", "dialog")
            .attr("aria-label", "Choose a persona"),
        )
        .attr("class", "root persona-gate"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use dramatis::roster::RosterEntry;
    use personae::ProfileId;

    pub(crate) fn roster(entries: &[(&str, usize, bool)]) -> Roster {
        let entries: Vec<RosterEntry> = entries
            .iter()
            .map(|(id, slots, chosen)| RosterEntry {
                id: ProfileId((*id).into()),
                display_name: (*id).into(),
                slot_count: *slots,
                chosen: *chosen,
            })
            .collect();
        let chosen = entries
            .iter()
            .find(|entry| entry.chosen)
            .map(|entry| entry.id.clone())
            .unwrap_or(ProfileId("default".into()));
        Roster {
            entries,
            chosen,
            description: "test vault".into(),
        }
    }

    #[test]
    fn a_choice_is_recorded_for_the_host_to_act_on() {
        let mut pick = PersonaPick::new(roster(&[("work", 2, false), ("alt", 0, false)]));
        pick.record(PickerEvent::Chose(ProfileId("alt".into())));
        assert_eq!(
            pick.outcome,
            Some(PickerEvent::Chose(ProfileId("alt".into())))
        );
    }

    #[test]
    fn dismissal_is_an_answer_too_so_the_host_can_proceed_unblocked() {
        let mut pick = PersonaPick::new(roster(&[("work", 2, false), ("alt", 0, false)]));
        pick.record(PickerEvent::Dismissed);
        assert_eq!(pick.outcome, Some(PickerEvent::Dismissed));
    }

    #[test]
    fn asking_for_a_new_persona_says_what_to_do_instead_of_nothing() {
        let mut pick = PersonaPick::new(roster(&[("work", 2, false), ("alt", 0, false)]));
        pick.record(PickerEvent::CreateRequested);
        assert!(pick.outcome.is_none(), "the gate stays open");
        assert!(pick
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("personae-vault")));
    }

    #[test]
    fn a_switch_gate_says_that_declining_keeps_the_current_persona() {
        let entries = [("work", 2, true), ("alt", 0, false)];
        let startup = PersonaPick::new(roster(&entries));
        let switch = PersonaPick::switch(roster(&entries));
        assert_eq!(startup.purpose, PickPurpose::Startup);
        assert_eq!(switch.purpose, PickPurpose::Switch);
    }

    #[test]
    fn a_vault_that_will_not_answer_still_puts_its_reason_on_the_gate() {
        let pick = PersonaPick::switch(roster(&[])).with_notice("the vault would not open");
        assert!(pick
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("would not open")));
    }

    #[test]
    fn declining_takes_the_gate_down_and_stops_saving() {
        let mut ui = UiState::new();
        ui.persona = Some(PersonaPick::new(roster(&[
            ("work", 2, false),
            ("alt", 0, false),
        ])));
        assert!(ui.practice_saved, "an ordinary session saves");
        practise_unsaved(&mut ui);
        assert!(ui.persona.is_none(), "the gate does not stay up");
        assert!(!ui.practice_saved);
    }

    #[test]
    fn the_notice_appears_only_for_a_session_nobody_is_saving() {
        let mut ui = UiState::new();
        assert!(
            unsaved_notice(&ui).is_none(),
            "an ordinary session says nothing"
        );
        practise_unsaved(&mut ui);
        assert!(unsaved_notice(&ui).is_some());
    }

    #[test]
    fn unsaved_accessibility_notice_reports_actual_save_failure_and_pending_reason() {
        let mut ui = UiState::new();
        ui.practice_saved = false;
        ui.seal = Some(PracticeSeal::Sealed {
            persona: "test".into(),
            protection: "test".into(),
        });
        ui.practice_save_notice = Some("Practice write could not be verified.".into());
        let mut host = cambium_genet_winit_host::Harness::new(
            "",
            ui,
            |ui: &UiState| unsaved_notice(ui).unwrap(),
        );
        host.layout_at(800.0, 600.0);
        let notice = |reason: &str| {
            taproot::Selector::class("unsaved").with_attr("aria-label", reason)
        };
        assert!(
            host.resolve(&notice("Practice write could not be verified.")).is_some()
        );
        host.update(|ui| {
            ui.practice_save_notice = None;
            ui.seal = Some(PracticeSeal::Pending {
                reason: "vault is locked".into(),
            });
        });
        host.relayout();
        assert!(
            host.resolve(&notice("Practice is not being saved: vault is locked.")).is_some()
        );
    }

    #[test]
    fn a_later_choice_clears_an_earlier_notice() {
        let mut pick = PersonaPick::new(roster(&[("work", 2, false), ("alt", 0, false)]));
        pick.record(PickerEvent::CreateRequested);
        pick.record(PickerEvent::Chose(ProfileId("work".into())));
        assert!(pick.notice.is_none());
    }
}

use super::*;

pub(super) struct Prompt {
    start: Option<Offer>,
    pub(super) message: String,
    pub(super) accept: Option<&'static str>,
    accepted: bool,
}

impl UiState {
    pub fn share_timing(&mut self, key: &str) -> Result<(), String> {
        if !self.places.enabled
            || self
                .arrangement_editor
                .surfaces
                .borrow()
                .primary
                .as_ref()
                .and_then(|p| p.selected())
                != Some(key)
        {
            return Err("Select a saved workspace and an occurrence first.".into());
        }
        let start = self.offer_selected_timing("Local handoff".into())?;
        self.arrangement_editor.timing.live = Some(Prompt {
            start: Some(start),
            message: "Offering the selection to local tools. Reading still requires approval."
                .into(),
            accept: None,
            accepted: false,
        });
        self.arrangement_editor.notice = None;
        Ok(())
    }

    pub fn current_shared_timing(&self, target: &Target) -> bool {
        let timing = &self.arrangement_editor.timing;
        timing.live.is_some()
            && timing.grant.as_ref().is_some_and(|g| {
                g.target == *target
                    && self.current_timing_grant(g, &self.arrangement_observation())
                    && self
                        .arrangement_editor
                        .surfaces
                        .borrow()
                        .primary
                        .as_ref()
                        .and_then(|s| s.selected())
                        == g.slots.first().map(String::as_str)
            })
    }
}

impl Timing {
    pub fn sharing(&self) -> bool {
        self.live.is_some()
    }
    pub fn take_share(&mut self) -> Option<Offer> {
        self.live.as_mut()?.start.take()
    }
    pub fn bind_tool(&mut self, target: &Target, author: &str) -> bool {
        if !self.sharing() || !self.awaiting(target) {
            return false;
        }
        let Some(grant) = &mut self.grant else {
            return false;
        };
        if grant.author != "Local handoff" {
            return false;
        }
        grant.author = author.to_owned();
        true
    }
    pub fn live_prompt(&mut self, message: String, accept: Option<&'static str>) {
        if let Some(prompt) = &mut self.live {
            prompt.message = message;
            prompt.accept = accept;
            prompt.accepted = false;
        }
    }
    pub fn answer_live(&mut self, target: &Target, label: &'static str) {
        let Some(live) = &mut self.live else {
            return;
        };
        if self.grant.as_ref().is_some_and(|g| g.target == *target) && live.accept == Some(label) {
            live.accepted = true;
            live.accept = None;
        }
    }
    pub fn take_consent(&mut self) -> bool {
        self.live
            .as_mut()
            .is_some_and(|p| std::mem::take(&mut p.accepted))
    }
}

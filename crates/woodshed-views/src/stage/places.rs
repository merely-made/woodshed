use super::{UiChild, UiState};
use mere_places::{Action, Model};

#[derive(Clone, Debug)]
pub enum Request {
    Show,
    Act(Action),
}

#[derive(Clone, Default, Debug)]
pub struct Places {
    pub enabled: bool,
    pub panel: Model,
    pub request: Option<Request>,
}

pub(super) fn button(ui: &UiState) -> Option<UiChild> {
    (ui.places.enabled && ui.pending_persona_switch.is_none()).then(|| {
        Box::new(
            cambium::button("Meres", |s: &mut UiState, _| {
                s.places.request = Some(Request::Show);
            })
            .attr("aria-label", "View or change the practice Mere"),
        ) as UiChild
    })
}

pub(super) fn view(ui: &UiState) -> Option<UiChild> {
    ui.places.panel.visible().then(|| {
        let mut panel = ui.places.panel.clone();
        if panel.current.is_some() && !panel.invited && !panel.temporary && panel.together.is_empty() {
            panel.coverage.push("Recordings on this device? Open in Mere viewer → Import copies… to review portable passages and individual takes. Originals stay here.".into());
        }
        mere_places::view(&panel, |s: &mut UiState, a| {
            s.places.request = Some(Request::Act(a))
        })
    })
}

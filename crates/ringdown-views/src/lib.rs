// SPDX-License-Identifier: MPL-2.0
//! Ringdown's screens, shared by every host (GUI plan R3).
//!
//! A plain [`Snapshot`] in, session [`Command`]s out, and host-owned
//! [`ViewState`] for tabs, open editors and text drafts. Views do no I/O and
//! hold no device state. Woodshed docks this as its Guitar section; the
//! Ringdown app hosts it in its own window. `theme::sheet()` is the CSS.

use cambium::{AnyView, GenetCtx, GenetElement, SelectState, TextInput, clickable, el, text};
use ringdown_model::{ActionDef, ActionId, Command, MessageKind, Snapshot};

mod connection;
mod editor;
mod inputs;
mod play;
mod strip;
pub mod theme;

pub type Child<S> = Box<dyn AnyView<S, (), GenetCtx, GenetElement>>;

/// The screens in this build. Tones and Patterns join them later.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Play,
    Inputs,
    Connection,
}
impl Tab {
    pub const ALL: [Self; 3] = [Self::Play, Self::Inputs, Self::Connection];
    pub fn label(self) -> &'static str {
        match self {
            Self::Play => "Play",
            Self::Inputs => "Inputs",
            Self::Connection => "Connection",
        }
    }
}

/// Text drafts. A field's key is its `data-ringdown-field` attribute, which a
/// host's text seam uses to find the focused draft.
#[derive(Clone, Debug, Default)]
pub struct Fields {
    pub label: TextInput,
    pub new_action: TextInput,
    pub profile_name: TextInput,
    pub channel: TextInput,
    pub number: TextInput,
    pub value: TextInput,
    pub release: TextInput,
    pub release_ms: TextInput,
}
impl Fields {
    pub const KEYS: [&'static str; 8] = [
        "label",
        "new-action",
        "profile-name",
        "channel",
        "number",
        "press-value",
        "release-value",
        "release-ms",
    ];
}

/// Host-owned UI state: selected tab, the open binding editor and drafts.
#[derive(Clone, Debug)]
pub struct ViewState {
    pub tab: Tab,
    /// The action whose binding editor is open.
    pub editing: Option<ActionId>,
    pub fields: Fields,
    pub kind: SelectState,
    /// A draft refused on commit, shown beside the editor.
    pub error: Option<String>,
    pub show_history: bool,
}
impl Default for ViewState {
    fn default() -> Self {
        Self {
            tab: Tab::Play,
            editing: None,
            fields: Fields::default(),
            kind: SelectState::new(0).with_label("Message type"),
            error: None,
            show_history: false,
        }
    }
}
impl ViewState {
    pub fn text_field(&self, key: &str) -> Option<&TextInput> {
        let f = &self.fields;
        Some(match key {
            "label" => &f.label,
            "new-action" => &f.new_action,
            "profile-name" => &f.profile_name,
            "channel" => &f.channel,
            "number" => &f.number,
            "press-value" => &f.value,
            "release-value" => &f.release,
            "release-ms" => &f.release_ms,
            _ => return None,
        })
    }
    pub fn text_field_mut(&mut self, key: &str) -> Option<&mut TextInput> {
        let f = &mut self.fields;
        Some(match key {
            "label" => &mut f.label,
            "new-action" => &mut f.new_action,
            "profile-name" => &mut f.profile_name,
            "channel" => &mut f.channel,
            "number" => &mut f.number,
            "press-value" => &mut f.value,
            "release-value" => &mut f.release,
            "release-ms" => &mut f.release_ms,
            _ => return None,
        })
    }
    /// Open the editor on an action, seeding every draft from it.
    pub fn open_editor(&mut self, action: &ActionDef) {
        self.editing = Some(action.id.clone());
        self.error = None;
        self.fields.label = TextInput::new(action.label.clone());
        if let Some(binding) = action.binding() {
            self.fields.channel = TextInput::new(binding.channel.to_string());
            self.fields.number = TextInput::new(binding.number.to_string());
            self.fields.value = TextInput::new(binding.value.to_string());
            self.fields.release =
                TextInput::new(binding.release.map(|v| v.to_string()).unwrap_or_default());
            self.fields.release_ms = TextInput::new(binding.release_ms.to_string());
            self.kind.selected = MessageKind::ALL
                .iter()
                .position(|kind| *kind == binding.kind)
                .unwrap_or(0);
            self.kind.open = false;
        }
    }
}

/// What every control needs: how to reach the view state and how to send.
pub(crate) struct Ctx<S, F> {
    pub lens: fn(&mut S) -> &mut ViewState,
    pub dispatch: F,
}
impl<S, F: Clone> Clone for Ctx<S, F> {
    fn clone(&self) -> Self {
        Self {
            lens: self.lens,
            dispatch: self.dispatch.clone(),
        }
    }
}
impl<S: 'static, F> Ctx<S, F>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    /// A button that sends `command`; disabled buttons do nothing.
    pub fn send(&self, label: &str, aria: &str, enabled: bool, command: Command) -> Child<S> {
        let dispatch = self.dispatch.clone();
        let element = button(label, aria, "rd-btn", enabled);
        Box::new(clickable(element, move |state: &mut S, _| {
            if enabled {
                dispatch(state, command.clone());
            }
        }))
    }
    /// A button that changes only the view state.
    pub fn view(
        &self,
        label: &str,
        aria: &str,
        class: &str,
        change: impl Fn(&mut ViewState) + 'static,
    ) -> Child<S> {
        let lens = self.lens;
        Box::new(clickable(
            button(label, aria, class, true),
            move |state: &mut S, _| change(lens(state)),
        ))
    }
    /// A labelled draft field the host's text seam can find by `key`.
    pub fn field(&self, key: &'static str, label: &str, input: &TextInput) -> Child<S> {
        let lens = self.lens;
        let field = cambium::map_state(cambium::text_field(input), move |state: &mut S| {
            lens(state)
                .text_field_mut(key)
                .expect("a known draft field")
        });
        Box::new(
            el(
                "label",
                (
                    el("span", text(label.to_string())).attr("class", "rd-field-label"),
                    el("div", field)
                        .attr("class", "rd-field")
                        .attr("data-ringdown-field", key)
                        .attr("aria-label", label.to_string()),
                ),
            )
            .attr("class", "rd-field-row"),
        )
    }
}

pub(crate) fn button<S: 'static>(
    label: &str,
    aria: &str,
    class: &str,
    enabled: bool,
) -> cambium::El<String, S, ()> {
    let mut element = el("button", text(label.to_string()))
        .attr("class", class.to_string())
        .attr("type", "button")
        .attr("aria-label", aria.to_string());
    if !enabled {
        element = element.attr("disabled", "").attr("aria-disabled", "true");
    }
    element
}

pub(crate) fn line<S: 'static>(content: String, class: &str) -> Child<S> {
    Box::new(el("div", text(content)).attr("class", class.to_string()))
}
pub(crate) fn live<S: 'static>(content: String) -> Child<S> {
    Box::new(
        el("div", text(content))
            .attr("class", "rd-line")
            .attr("aria-live", "polite"),
    )
}

/// The whole surface: route strip, tab row and the selected screen.
pub fn surface<S: 'static, F>(
    snapshot: &Snapshot,
    view: &ViewState,
    lens: fn(&mut S) -> &mut ViewState,
    dispatch: F,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let ctx = Ctx { lens, dispatch };
    let tabs: Vec<Child<S>> = Tab::ALL
        .into_iter()
        .map(|tab| {
            let lens = ctx.lens;
            let selected = view.tab == tab;
            Box::new(clickable(
                button(
                    tab.label(),
                    tab.label(),
                    if selected {
                        "rd-tab rd-tab-on"
                    } else {
                        "rd-tab"
                    },
                    true,
                )
                .attr("role", "tab")
                .attr("aria-selected", selected.to_string()),
                move |state: &mut S, _| lens(state).tab = tab,
            )) as Child<S>
        })
        .collect();
    let screen = match view.tab {
        Tab::Play => play::screen(snapshot, &ctx),
        Tab::Inputs => inputs::screen(snapshot, view, &ctx),
        Tab::Connection => connection::screen(snapshot, view, &ctx),
    };
    Box::new(
        el(
            "div",
            (
                strip::strip(snapshot, &ctx),
                el("div", tabs)
                    .attr("class", "rd-tabs")
                    .attr("role", "tablist"),
                el("div", screen).attr("class", "rd-screen"),
            ),
        )
        .attr("class", "ringdown")
        .attr("data-ringdown-surface", "true"),
    )
}

#[cfg(test)]
mod tests;

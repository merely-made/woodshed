use cambium::{AnyView, GenetCtx, GenetElement, SelectState, TextInput, clickable, el, text};
use ringdown_model::{ActionDef, ActionId, Command, MessageKind, Screen, SetupId, Snapshot};

mod connection;
mod editor;
mod inputs;
mod patterns;
mod play;
mod setups;
mod strip;
pub mod theme;
mod tones;

pub use patterns::PatternRequest;

pub type Child<S> = Box<dyn AnyView<S, (), GenetCtx, GenetElement>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Play,
    Tones,
    Patterns,
    Inputs,
    Connection,
}
impl Tab {
    pub const ALL: [Self; 5] = [
        Self::Play,
        Self::Tones,
        Self::Patterns,
        Self::Inputs,
        Self::Connection,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Play => "Play",
            Self::Tones => "Tones",
            Self::Patterns => "Patterns",
            Self::Inputs => "Inputs",
            Self::Connection => "Connection",
        }
    }
    pub fn watches_usb(self) -> bool {
        matches!(self, Self::Patterns | Self::Connection)
    }
}

#[derive(Clone, Debug, Default)]
pub struct PatternsHost {
    pub enabled: bool,
    pub kit: Option<audio_packs::PackSelection>,
    pub auditioning: bool,
    pub audition_notice: Option<String>,
}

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
    pub pattern_name: TextInput,
    pub tone_name: TextInput,
    pub tone_gain: TextInput,
    pub tone_value: TextInput,
    pub setup_name: TextInput,
    pub setup_slot: TextInput,
    pub setup_bpm: TextInput,
    pub setup_beats: TextInput,
    pub setup_unit: TextInput,
    pub setup_pattern: TextInput,
    pub setup_note: TextInput,
}
impl Fields {
    pub const KEYS: [&'static str; 19] = [
        "label",
        "new-action",
        "profile-name",
        "channel",
        "number",
        "press-value",
        "release-value",
        "release-ms",
        "pattern-name",
        "tone-name",
        "tone-gain",
        "tone-value",
        "setup-name",
        "setup-slot",
        "setup-bpm",
        "setup-beats",
        "setup-unit",
        "setup-pattern",
        "setup-note",
    ];
}

#[derive(Clone, Debug)]
pub struct ViewState {
    pub tab: Tab,
    pub editing: Option<ActionId>,
    pub fields: Fields,
    pub kind: SelectState,
    pub error: Option<String>,
    pub show_history: bool,
    pub patterns: PatternsHost,
    pub pattern_requests: Vec<PatternRequest>,
    pub pattern_bar: usize,
    pub tone_slot: u8,
    pub tone_param: Option<(usize, String)>,
    pub show_setups: bool,
    pub editing_setup: Option<SetupId>,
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
            patterns: PatternsHost::default(),
            pattern_requests: Vec::new(),
            pattern_bar: 0,
            tone_slot: 0,
            tone_param: None,
            show_setups: false,
            editing_setup: None,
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
            "pattern-name" => &f.pattern_name,
            "tone-name" => &f.tone_name,
            "tone-gain" => &f.tone_gain,
            "tone-value" => &f.tone_value,
            "setup-name" => &f.setup_name,
            "setup-slot" => &f.setup_slot,
            "setup-bpm" => &f.setup_bpm,
            "setup-beats" => &f.setup_beats,
            "setup-unit" => &f.setup_unit,
            "setup-pattern" => &f.setup_pattern,
            "setup-note" => &f.setup_note,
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
            "pattern-name" => &mut f.pattern_name,
            "tone-name" => &mut f.tone_name,
            "tone-gain" => &mut f.tone_gain,
            "tone-value" => &mut f.tone_value,
            "setup-name" => &mut f.setup_name,
            "setup-slot" => &mut f.setup_slot,
            "setup-bpm" => &mut f.setup_bpm,
            "setup-beats" => &mut f.setup_beats,
            "setup-unit" => &mut f.setup_unit,
            "setup-pattern" => &mut f.setup_pattern,
            "setup-note" => &mut f.setup_note,
            _ => return None,
        })
    }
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
    pub fn send(&self, label: &str, aria: &str, enabled: bool, command: Command) -> Child<S> {
        let dispatch = self.dispatch.clone();
        let element = button(label, aria, "rd-btn", enabled);
        Box::new(clickable(element, move |state: &mut S, _| {
            if enabled {
                dispatch(state, command.clone());
            }
        }))
    }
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
    let linked = snapshot.app_link_present;
    let tabs: Vec<Child<S>> = Tab::ALL
        .into_iter()
        .filter(|tab| *tab != Tab::Patterns || view.patterns.enabled)
        .filter(|tab| *tab != Tab::Tones || linked)
        .map(|tab| {
            let lens = ctx.lens;
            let dispatch = ctx.dispatch.clone();
            let screen = match tab {
                Tab::Play if linked => Some(Screen::Play),
                Tab::Tones => Some(Screen::Tones),
                _ => None,
            };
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
                move |state: &mut S, _| {
                    lens(state).tab = tab;
                    if let Some(screen) = screen {
                        dispatch(state, Command::ScreenShown(screen));
                    }
                },
            )) as Child<S>
        })
        .collect();
    let screen = match view.tab {
        Tab::Tones if linked => tones::screen(snapshot, view, &ctx),
        Tab::Patterns if view.patterns.enabled => patterns::screen(snapshot, view, &ctx),
        Tab::Play | Tab::Tones | Tab::Patterns => play::screen(snapshot, view, &ctx),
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
#[cfg(test)]
mod tones_tests;

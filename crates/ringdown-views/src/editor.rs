//! The binding editor for one action: typed number fields validated on
//! commit, the message type, press mode, risk and learning from a pedal.
use crate::{Child, Ctx, ViewState, line, live};
use cambium::{clickable, el};
use ringdown_model::{
    ActionDef, Binding, Command, LearnKind, MessageKind, Press, RELEASE_MS, Risk, Snapshot,
};

fn number<T: std::str::FromStr + PartialOrd + std::fmt::Display>(
    text: &str,
    name: &str,
    min: T,
    max: T,
) -> Result<T, String> {
    text.trim()
        .parse::<T>()
        .ok()
        .filter(|value| *value >= min && *value <= max)
        .ok_or_else(|| format!("{name} must be {min}–{max}"))
}

/// The drafts as a binding, or the first field out of range.
///
/// # Errors
/// Names the first draft that does not parse within its range.
pub fn draft_binding(view: &ViewState, base: &Binding) -> Result<Binding, String> {
    let f = &view.fields;
    let kind = MessageKind::ALL
        .get(view.kind.selected)
        .copied()
        .unwrap_or_default();
    let release = if f.release.text().trim().is_empty() || !kind.supports_release() {
        None
    } else {
        Some(number(f.release.text(), "Release value", 0u8, 127)?)
    };
    let binding = Binding {
        channel: number(f.channel.text(), "Channel", 1u8, 16)?,
        kind,
        number: number(f.number.text(), "Number", 0u8, 127)?,
        value: number(f.value.text(), "Value", 0u8, 127)?,
        release,
        release_ms: number(
            f.release_ms.text(),
            "Release delay (ms)",
            *RELEASE_MS.start(),
            *RELEASE_MS.end(),
        )?,
        ..base.clone()
    };
    binding.validate()?;
    Ok(binding)
}

pub(crate) fn editor<S: 'static, F>(
    action: &ActionDef,
    snapshot: &Snapshot,
    view: &ViewState,
    ctx: &Ctx<S, F>,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let label = action.label.clone();
    let id = action.id.clone();
    let draft_label = view.fields.label.text().trim().to_string();
    let mut children: Vec<Child<S>> = vec![
        line(format!("Edit {label}"), "rd-heading"),
        Box::new(
            el(
                "div",
                (
                    ctx.field("label", "Label", &view.fields.label),
                    ctx.send(
                        "Rename",
                        &format!("{label} rename"),
                        !draft_label.is_empty() && draft_label != label,
                        Command::RenameAction {
                            action: id.clone(),
                            label: draft_label,
                        },
                    ),
                ),
            )
            .attr("class", "rd-row"),
        ),
        Box::new(
            el(
                "div",
                (
                    ctx.send(
                        match action.press {
                            Press::Tap => "Press: tap",
                            Press::Momentary => "Press: momentary",
                        },
                        &format!("{label} press mode"),
                        true,
                        Command::SetPress {
                            action: id.clone(),
                            press: match action.press {
                                Press::Tap => Press::Momentary,
                                Press::Momentary => Press::Tap,
                            },
                        },
                    ),
                    ctx.send(
                        match action.risk {
                            Risk::Plain => "Risk: plain",
                            Risk::CanEraseOrRecord => "Risk: can erase or record",
                        },
                        &format!("{label} risk"),
                        true,
                        Command::SetRisk {
                            action: id.clone(),
                            risk: match action.risk {
                                Risk::Plain => Risk::CanEraseOrRecord,
                                Risk::CanEraseOrRecord => Risk::Plain,
                            },
                        },
                    ),
                ),
            )
            .attr("class", "rd-row"),
        ),
    ];
    if let Some(binding) = action.binding() {
        children.push(binding_fields(action, binding, snapshot, view, ctx));
    }
    if let Some(error) = &view.error {
        children.push(Box::new(
            el("div", cambium::text(error.clone()))
                .attr("class", "rd-line rd-error")
                .attr("role", "alert"),
        ));
    }
    children.push(ctx.view("Close editor", "Close editor", "rd-btn", |view| {
        view.editing = None;
        view.error = None;
    }));
    Box::new(
        el("div", children)
            .attr("class", "rd-editor")
            .attr("aria-label", format!("{} binding editor", action.label)),
    )
}

// Every binding control in one row set, as the old panel had per action.
#[allow(clippy::too_many_lines)]
fn binding_fields<S: 'static, F>(
    action: &ActionDef,
    binding: &Binding,
    snapshot: &Snapshot,
    view: &ViewState,
    ctx: &Ctx<S, F>,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let label = action.label.clone();
    let lens = ctx.lens;
    let kinds: Vec<&str> = MessageKind::ALL.iter().map(|kind| kind.label()).collect();
    let kind = cambium::map_state(cambium::select(&view.kind, &kinds), move |s: &mut S| {
        &mut lens(s).kind
    });
    let f = &view.fields;
    let apply = {
        let dispatch = ctx.dispatch.clone();
        let base = binding.clone();
        let id = action.id.clone();
        clickable(
            crate::button(
                "Apply binding",
                &format!("{label} apply binding"),
                "rd-btn rd-primary",
                true,
            ),
            move |s: &mut S, _| {
                let view = lens(s);
                match draft_binding(view, &base) {
                    Err(error) => view.error = Some(error),
                    Ok(binding) => {
                        view.error = None;
                        dispatch(
                            s,
                            Command::SetBinding {
                                action: id.clone(),
                                binding,
                            },
                        );
                    },
                }
            },
        )
    };
    let id = action.id.clone();
    let def = action.clone();
    let saved = format!(
        "Saved: {} · ch {} · {} · value {} · release {} · {} ms",
        binding.kind.label(),
        binding.channel,
        binding.number,
        binding.value,
        binding
            .release
            .map_or("none".into(), |value| value.to_string()),
        binding.release_ms
    );
    Box::new(
        el(
            "div",
            (
                el(
                    "div",
                    (
                        ctx.send(
                            if binding.enabled { "Enabled" } else { "Disabled" },
                            &format!("{label} binding enabled"),
                            true,
                            Command::SetBinding {
                                action: id.clone(),
                                binding: Binding {
                                    enabled: !binding.enabled,
                                    ..binding.clone()
                                },
                            },
                        ),
                        el("span", kind).attr("class", "rd-select"),
                    ),
                )
                .attr("class", "rd-row"),
                el(
                    "div",
                    (
                        ctx.field("channel", "Channel (1–16)", &f.channel),
                        ctx.field("number", "Number (0–127)", &f.number),
                        ctx.field("press-value", "Value (0–127)", &f.value),
                        ctx.field("release-value", "Release value (blank: none)", &f.release),
                        ctx.field("release-ms", "Release delay (10–2000 ms)", &f.release_ms),
                    ),
                )
                .attr("class", "rd-row rd-fields"),
                el(
                    "div",
                    (
                        apply,
                        ctx.send(
                            "Learn from pedal",
                            &format!("{label} learn from pedal"),
                            snapshot.input_connected,
                            Command::Learn {
                                action: id,
                                kind: LearnKind::Binding,
                            },
                        ),
                    ),
                )
                .attr("class", "rd-row"),
                // Learning from a pedal changes the saved binding under open
                // drafts; the saved values are shown and can be reloaded.
                el(
                    "div",
                    (
                        line(saved, "rd-row-label rd-dim"),
                        ctx.view(
                            "Reload saved values",
                            &format!("{label} reload saved binding"),
                            "rd-btn",
                            move |view| view.open_editor(&def),
                        ),
                    ),
                )
                .attr("class", "rd-row"),
                live(
                    "Match the binding to your instrument's MIDI menu, then enable it. Configuration changes send nothing."
                        .into(),
                ),
            ),
        )
        .attr("class", "rd-binding"),
    )
}

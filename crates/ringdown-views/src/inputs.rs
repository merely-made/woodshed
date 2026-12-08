//! Inputs: profiles, the action list, mappings, arming and the editor.
use crate::{Child, Ctx, ViewState, line, live};
use cambium::el;
use ringdown_model::{ActionDef, Command, LearnKind, MappingTarget, Snapshot};

fn profiles<S: 'static, F>(snapshot: &Snapshot, view: &ViewState, ctx: &Ctx<S, F>) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let mut picker: Vec<Child<S>> = snapshot
        .profile_names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let active = index == snapshot.active_profile;
            let dispatch = ctx.dispatch.clone();
            Box::new(cambium::clickable(
                crate::button(
                    name,
                    &format!("Profile {name}"),
                    if active { "rd-btn rd-on" } else { "rd-btn" },
                    true,
                )
                .attr("aria-pressed", active.to_string()),
                move |s: &mut S, _| dispatch(s, Command::SelectProfile(index)),
            )) as Child<S>
        })
        .collect();
    let draft = view.fields.profile_name.text().trim().to_string();
    picker.push(ctx.field("profile-name", "Profile name", &view.fields.profile_name));
    picker.push(ctx.send(
        "Add profile",
        "Add profile",
        !draft.is_empty(),
        Command::AddProfile {
            name: draft.clone(),
        },
    ));
    picker.push(ctx.send(
        "Rename profile",
        "Rename active profile",
        !draft.is_empty(),
        Command::RenameProfile {
            index: snapshot.active_profile,
            name: draft,
        },
    ));
    picker.push(ctx.send(
        "Delete profile",
        "Delete active profile",
        snapshot.profile_names.len() > 1,
        Command::DeleteProfile(snapshot.active_profile),
    ));
    Box::new(el("div", picker).attr("class", "rd-row rd-profiles"))
}

// One row per action: every control the old pedal panel had, per action.
#[allow(clippy::too_many_lines)]
fn row<S: 'static, F>(
    action: &ActionDef,
    index: usize,
    count: usize,
    snapshot: &Snapshot,
    ctx: &Ctx<S, F>,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let label = &action.label;
    let id = || action.id.clone();
    let key = action
        .mapping
        .keyboard
        .as_ref()
        .map_or("Unassigned".into(), |key| key.label());
    let controller = action
        .mapping
        .controller
        .map_or("Unassigned".into(), |binding| binding.label());
    let route = crate::strip::route_name(action.route());
    let target = match action.mapping_target {
        MappingTarget::Ringdown => "Ringdown",
        MappingTarget::Host => "Host",
    };
    let def = action.clone();
    let controls: Vec<Child<S>> = vec![
        line(
            format!(
                "{label} · {route}{} · Key: {key} · MIDI: {controller}",
                if action.hidden { " · hidden" } else { "" }
            ),
            "rd-row-label",
        ),
        ctx.view("Edit", &format!("{label} edit"), "rd-btn", move |view| {
            view.open_editor(&def)
        }),
        ctx.send(
            "Up",
            &format!("{label} move up"),
            index > 0,
            Command::MoveAction {
                action: id(),
                to: index.saturating_sub(1),
            },
        ),
        ctx.send(
            "Down",
            &format!("{label} move down"),
            index + 1 < count,
            Command::MoveAction {
                action: id(),
                to: index + 1,
            },
        ),
        ctx.send(
            if action.hidden { "Show" } else { "Hide" },
            &format!("{label} {}", if action.hidden { "show" } else { "hide" }),
            true,
            Command::SetHidden {
                action: id(),
                hidden: !action.hidden,
            },
        ),
        ctx.send(
            "Remove",
            &format!("{label} remove"),
            true,
            Command::RemoveAction(id()),
        ),
        ctx.send(
            "Learn key",
            &format!("{label} learn keyboard"),
            true,
            Command::Learn {
                action: id(),
                kind: LearnKind::Key,
            },
        ),
        ctx.send(
            "Clear key",
            &format!("{label} clear keyboard"),
            action.mapping.keyboard.is_some(),
            Command::SetKeyboard {
                action: id(),
                key: None,
            },
        ),
        ctx.send(
            "Learn MIDI",
            &format!("{label} learn MIDI"),
            snapshot.input_connected,
            Command::Learn {
                action: id(),
                kind: LearnKind::Controller,
            },
        ),
        ctx.send(
            "Clear MIDI",
            &format!("{label} clear MIDI"),
            action.mapping.controller.is_some(),
            Command::SetController {
                action: id(),
                controller: None,
            },
        ),
        ctx.send(
            &format!("Target: {target}"),
            &format!("{label} mapping target"),
            true,
            Command::SetMappingTarget {
                action: id(),
                target: match action.mapping_target {
                    MappingTarget::Ringdown => MappingTarget::Host,
                    MappingTarget::Host => MappingTarget::Ringdown,
                },
            },
        ),
    ];
    Box::new(
        el("div", controls)
            .attr("class", "rd-row")
            .attr("data-ringdown-action", action.id.to_string()),
    )
}

pub(crate) fn screen<S: 'static, F>(
    snapshot: &Snapshot,
    view: &ViewState,
    ctx: &Ctx<S, F>,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let count = snapshot.actions.len();
    let rows: Vec<Child<S>> = snapshot
        .actions
        .iter()
        .enumerate()
        .map(|(index, action)| row(action, index, count, snapshot, ctx))
        .collect();
    let new_label = view.fields.new_action.text().trim().to_string();
    let editor = view
        .editing
        .as_ref()
        .and_then(|id| snapshot.actions.iter().find(|action| &action.id == id))
        .map(|action| crate::editor::editor(action, snapshot, view, ctx));
    let mut children: Vec<Child<S>> = vec![
        line("Profiles".into(), "rd-heading"),
        profiles(snapshot, view, ctx),
        line("Actions".into(), "rd-heading"),
        line(
            "Mappings are saved; arming is live only. Notes use Note Off/velocity 0 to release. CC uses 0–63 to release and 64–127 to press. Held controls do not repeat. Configuration changes send nothing.".into(),
            "rd-line rd-dim",
        ),
    ];
    if let Some(editor) = editor {
        children.push(editor);
    }
    children.push(Box::new(el("div", rows).attr("class", "rd-actions")));
    children.push(Box::new(
        el(
            "div",
            (
                ctx.field("new-action", "New action label", &view.fields.new_action),
                ctx.send(
                    "Add action",
                    "Add action",
                    !new_label.is_empty(),
                    Command::AddAction { label: new_label },
                ),
            ),
        )
        .attr("class", "rd-row"),
    ));
    children.push(Box::new(
        el(
            "div",
            (
                ctx.send(
                    if snapshot.armed {
                        "Disarm pedal inputs"
                    } else {
                        "Arm pedal inputs"
                    },
                    if snapshot.armed {
                        "Disarm pedal inputs"
                    } else {
                        "Arm pedal inputs"
                    },
                    true,
                    Command::Arm(!snapshot.armed),
                ),
                ctx.send(
                    "Cancel learning",
                    "Cancel learning",
                    true,
                    Command::CancelLearn,
                ),
            ),
        )
        .attr("class", "rd-row"),
    ));
    children.push(live(
        snapshot
            .input_notice
            .clone()
            .unwrap_or_else(|| "Pedal inputs disarmed".into()),
    ));
    Box::new(el("div", children).attr("class", "rd-inputs"))
}

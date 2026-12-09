//! Setups under Play: the list with Load, Edit and Delete, Add, and the
//! editor. Loading applies the tone slot and metronome over the app link
//! where one exists; the pattern is a reminder only.
use crate::{Child, Ctx, ViewState, line, live};
use cambium::{TextInput, el};
use ringdown_model::{Command, Setup, Snapshot};

fn summary(setup: &Setup) -> String {
    let mut parts = Vec::new();
    if let Some(slot) = setup.tone_slot {
        parts.push(format!("tone slot {}", slot + 1));
    }
    if let Some(bpm) = setup.bpm {
        parts.push(format!("{bpm:.0} BPM"));
    }
    if let Some((beats, unit)) = setup.meter {
        parts.push(format!("{beats}/{unit}"));
    }
    if let Some(pattern) = &setup.pattern {
        parts.push(format!("pattern {pattern}"));
    }
    if parts.is_empty() {
        "nothing to apply".into()
    } else {
        parts.join(" · ")
    }
}

/// Seed every draft from the setup being edited.
fn open(view: &mut ViewState, setup: &Setup) {
    let text = |value: Option<String>| TextInput::new(value.unwrap_or_default());
    let f = &mut view.fields;
    f.setup_name = TextInput::new(setup.name.clone());
    f.setup_slot = text(setup.tone_slot.map(|slot| (slot + 1).to_string()));
    f.setup_bpm = text(setup.bpm.map(|bpm| format!("{bpm}")));
    f.setup_beats = text(setup.meter.map(|(beats, _)| beats.to_string()));
    f.setup_unit = text(setup.meter.map(|(_, unit)| unit.to_string()));
    f.setup_pattern = text(setup.pattern.clone());
    f.setup_note = TextInput::new(setup.note.clone());
    view.editing_setup = Some(setup.id.clone());
}

/// The edited setup from the drafts; empty optional fields mean "none".
fn draft(base: &Setup, view: &ViewState) -> Result<Setup, String> {
    let f = &view.fields;
    let optional = |input: &TextInput| {
        let text = input.text().trim().to_string();
        (!text.is_empty()).then_some(text)
    };
    let number = |input: &TextInput, what: &str| -> Result<Option<f32>, String> {
        optional(input)
            .map(|text| {
                text.parse::<f32>()
                    .map_err(|_| format!("{what} must be a number"))
            })
            .transpose()
    };
    let slot = number(&f.setup_slot, "Tone slot")?
        .map(|slot| {
            (slot.fract() == 0.0 && (1.0..=9.0).contains(&slot))
                .then_some(slot as u8 - 1)
                .ok_or("Tone slot must be 1–9")
        })
        .transpose()?;
    let whole = |value: Option<f32>, what: &str| -> Result<Option<u8>, String> {
        value
            .map(|v| {
                (v.fract() == 0.0 && (1.0..=255.0).contains(&v))
                    .then_some(v as u8)
                    .ok_or_else(|| format!("{what} must be a whole number"))
            })
            .transpose()
    };
    let beats = whole(number(&f.setup_beats, "Beats")?, "Beats")?;
    let unit = whole(number(&f.setup_unit, "Beat unit")?, "Beat unit")?;
    let meter = match (beats, unit) {
        (Some(beats), Some(unit)) => Some((beats, unit)),
        (None, None) => None,
        _ => return Err("Meter needs both beats and a beat unit".into()),
    };
    let setup = Setup {
        id: base.id.clone(),
        name: f.setup_name.text().trim().to_string(),
        tone_slot: slot,
        bpm: number(&f.setup_bpm, "Tempo")?,
        meter,
        pattern: optional(&f.setup_pattern),
        note: f.setup_note.text().trim().to_string(),
    };
    if setup.name.is_empty() {
        return Err("Setup name must not be empty".into());
    }
    setup.validate()?;
    Ok(setup)
}

fn editor<S: 'static, F>(setup: &Setup, view: &ViewState, ctx: &Ctx<S, F>) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let f = &view.fields;
    let result = draft(setup, view);
    let mut children: Vec<Child<S>> = vec![
        line(format!("Edit {}", setup.name), "rd-heading"),
        Box::new(
            el(
                "div",
                (
                    ctx.field("setup-name", "Setup name", &f.setup_name),
                    ctx.field("setup-slot", "Tone slot (1–9)", &f.setup_slot),
                    ctx.field("setup-bpm", "Tempo (BPM)", &f.setup_bpm),
                    ctx.field("setup-beats", "Beats per bar", &f.setup_beats),
                    ctx.field("setup-unit", "Beat unit", &f.setup_unit),
                    ctx.field("setup-pattern", "Pattern reminder", &f.setup_pattern),
                    ctx.field("setup-note", "Note", &f.setup_note),
                ),
            )
            .attr("class", "rd-row"),
        ),
    ];
    let save = match &result {
        Ok(edited) => ctx.send(
            "Save setup",
            "Save setup",
            true,
            Command::EditSetup(edited.clone()),
        ),
        Err(_) => ctx.send(
            "Save setup",
            "Save setup",
            false,
            Command::EditSetup(setup.clone()),
        ),
    };
    children.push(Box::new(
        el(
            "div",
            (
                save,
                ctx.view("Close", "Close setup editor", "rd-btn", |view| {
                    view.editing_setup = None;
                }),
            ),
        )
        .attr("class", "rd-row"),
    ));
    if let Err(error) = result {
        children.push(live(error));
    }
    children.push(line(
        "The beat unit is kept for your reference; only tempo and beats per bar are sent.".into(),
        "rd-line rd-dim",
    ));
    Box::new(el("div", children).attr("class", "rd-editor"))
}

pub(crate) fn panel<S: 'static, F>(
    snapshot: &Snapshot,
    view: &ViewState,
    ctx: &Ctx<S, F>,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let mut children: Vec<Child<S>> = vec![line("Setups".into(), "rd-heading")];
    if !snapshot.app_link_present {
        children.push(line(
            "No app link in this build: loading a setup applies nothing on the guitar.".into(),
            "rd-line rd-dim",
        ));
    }
    for setup in &snapshot.setups {
        let current = snapshot.current_setup.as_ref() == Some(&setup.id);
        let edited = setup.clone();
        children.push(Box::new(
            el(
                "div",
                (
                    line(
                        format!(
                            "{}{} · {}",
                            if current { "▶ " } else { "" },
                            setup.name,
                            summary(setup)
                        ),
                        "rd-row-label",
                    ),
                    ctx.send(
                        "Load",
                        &format!("Load {}", setup.name),
                        true,
                        Command::LoadSetup(setup.id.clone()),
                    ),
                    ctx.view(
                        "Edit",
                        &format!("Edit {}", setup.name),
                        "rd-btn",
                        move |view| {
                            open(view, &edited);
                        },
                    ),
                    ctx.send(
                        "Delete",
                        &format!("Delete {}", setup.name),
                        true,
                        Command::DeleteSetup(setup.id.clone()),
                    ),
                ),
            )
            .attr("class", "rd-row rd-setup")
            .attr("data-ringdown-setup", setup.id.to_string()),
        ));
    }
    if let Some(setup) = view
        .editing_setup
        .as_ref()
        .and_then(|id| snapshot.setups.iter().find(|setup| &setup.id == id))
    {
        children.push(editor(setup, view, ctx));
    } else {
        let name = view.fields.setup_name.text().trim().to_string();
        children.push(Box::new(
            el(
                "div",
                (
                    ctx.field("setup-name", "New setup name", &view.fields.setup_name),
                    ctx.send(
                        "Add setup",
                        "Add setup",
                        !name.is_empty(),
                        Command::AddSetup { name },
                    ),
                ),
            )
            .attr("class", "rd-row"),
        ));
    }
    Box::new(el("div", children).attr("class", "rd-setup-list"))
}

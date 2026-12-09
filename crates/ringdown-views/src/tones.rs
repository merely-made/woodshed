//! Tones (R6, app link only): the 3 by 3 slot grid, the chain editor from
//! the link's effect catalog, slot gain, feedback suppression and sustain
//! kill, Apply, Snapshot, Restore and Import from USB. Every slot says what
//! Ringdown knows of it: local, sent or unknown. Nothing is read from the
//! guitar.
use crate::{Child, Ctx, ViewState, line, live};
use cambium::{TextInput, clickable, el};
use ringdown_model::{
    Command, EffectCatalog, Snapshot, ToneChange, ToneSlotView, ToneSpec, ToneState,
};

/// Shown on the screen at all times: the vendor app replaces the profile.
pub const VENDOR_WARNING: &str = "The vendor app replaces the guitar's whole tone profile \
    when it connects. Snapshot your slots first; Restore puts them back.";

fn state_name(state: ToneState) -> &'static str {
    match state {
        ToneState::Local => "Local",
        ToneState::Sent => "Sent",
        ToneState::Unknown => "Unknown",
    }
}

fn select(view: &mut ViewState, slot: u8, tone: Option<&ToneSpec>) {
    view.tone_slot = slot;
    view.tone_param = None;
    view.fields.tone_name = TextInput::new(tone.map(|t| t.name.clone()).unwrap_or_default());
    view.fields.tone_gain = TextInput::new(tone.map(|t| t.gain_db.to_string()).unwrap_or_default());
}

fn grid<S: 'static, F>(snapshot: &Snapshot, view: &ViewState, ctx: &Ctx<S, F>) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let cells: Vec<Child<S>> = snapshot
        .tone_slots
        .iter()
        .map(|slot| {
            let selected = slot.slot == view.tone_slot;
            let name = slot
                .tone
                .as_ref()
                .map_or("Empty", |tone| tone.name.as_str());
            let state = state_name(slot.state);
            let mut class = format!("rd-slot rd-slot-{}", state.to_ascii_lowercase());
            if selected {
                class.push_str(" rd-slot-on");
            }
            let element = el(
                "button",
                (
                    line(format!("Slot {}", slot.slot + 1), "rd-slot-number"),
                    line(name.to_string(), "rd-slot-name"),
                    line(state.to_string(), "rd-slot-state"),
                ),
            )
            .attr("class", class)
            .attr("type", "button")
            .attr("aria-pressed", selected.to_string())
            .attr(
                "aria-label",
                format!("Slot {}: {name}, {state}", slot.slot + 1),
            )
            .attr("data-ringdown-slot", slot.slot.to_string());
            let lens = ctx.lens;
            let (number, tone) = (slot.slot, slot.tone.clone());
            Box::new(clickable(element, move |s: &mut S, _| {
                select(lens(s), number, tone.as_ref());
            })) as Child<S>
        })
        .collect();
    Box::new(
        el("div", cells)
            .attr("class", "rd-slots")
            .attr("role", "group")
            .attr("aria-label", "Tone slots"),
    )
}

fn edit(slot: u8, change: ToneChange) -> Command {
    Command::EditTone { slot, change }
}

// One row per effect, each knob beside it: one screen's worth of controls.
#[allow(clippy::too_many_lines)]
fn chain<S: 'static, F>(
    slot: u8,
    tone: &ToneSpec,
    catalog: &EffectCatalog,
    view: &ViewState,
    ctx: &Ctx<S, F>,
) -> Vec<Child<S>>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let mut rows: Vec<Child<S>> = vec![line("Chain".into(), "rd-heading")];
    if tone.chain.is_empty() {
        rows.push(line("No effects yet".into(), "rd-line rd-dim"));
    }
    let last = tone.chain.len().saturating_sub(1);
    for (index, effect) in tone.chain.iter().enumerate() {
        let n = index + 1;
        let mut row: Vec<Child<S>> = vec![
            line(format!("{n}. {}", effect.kind), "rd-row-label"),
            ctx.send(
                if effect.bypass { "Bypassed" } else { "On" },
                &format!("Effect {n} bypass"),
                true,
                edit(
                    slot,
                    ToneChange::Bypass {
                        index,
                        bypass: !effect.bypass,
                    },
                ),
            ),
            ctx.send(
                "Up",
                &format!("Move effect {n} up"),
                index > 0,
                edit(
                    slot,
                    ToneChange::MoveEffect {
                        index,
                        to: index.saturating_sub(1),
                    },
                ),
            ),
            ctx.send(
                "Down",
                &format!("Move effect {n} down"),
                index < last,
                edit(
                    slot,
                    ToneChange::MoveEffect {
                        index,
                        to: index + 1,
                    },
                ),
            ),
            ctx.send(
                "Remove",
                &format!("Remove effect {n}"),
                true,
                edit(slot, ToneChange::RemoveEffect { index }),
            ),
        ];
        let keys = catalog
            .kind(&effect.kind)
            .map(|kind| {
                kind.params
                    .iter()
                    .map(|p| p.key.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for key in keys {
            let value = effect
                .param(&key)
                .map_or("preset".to_string(), |v| format!("{v}"));
            let open = view.tone_param.as_ref() == Some(&(index, key.clone()));
            let seed = effect.param(&key);
            let picked = key.clone();
            row.push(ctx.view(
                &format!("{key}: {value}"),
                &format!("Effect {n} {key}"),
                if open { "rd-btn rd-on" } else { "rd-btn" },
                move |view| {
                    view.tone_param = Some((index, picked.clone()));
                    view.fields.tone_value =
                        TextInput::new(seed.map(|v| v.to_string()).unwrap_or_default());
                },
            ));
            if open {
                let parsed = view.fields.tone_value.text().trim().parse::<f64>().ok();
                row.push(ctx.field(
                    "tone-value",
                    &format!("{key} value"),
                    &view.fields.tone_value,
                ));
                row.push(ctx.send(
                    "Set",
                    &format!("Set {key}"),
                    parsed.is_some_and(f64::is_finite),
                    edit(
                        slot,
                        ToneChange::Param {
                            index,
                            key: key.clone(),
                            value: parsed.unwrap_or_default(),
                        },
                    ),
                ));
            }
        }
        rows.push(Box::new(el("div", row).attr("class", "rd-row rd-effect")));
    }
    let mut add: Vec<Child<S>> = vec![line("Add effect".into(), "rd-row-label")];
    for kind in &catalog.kinds {
        add.push(ctx.send(
            &format!("+ {}", kind.name),
            &format!("Add {}", kind.name),
            true,
            edit(
                slot,
                ToneChange::AddEffect {
                    kind: kind.name.clone(),
                },
            ),
        ));
    }
    rows.push(Box::new(el("div", add).attr("class", "rd-row")));
    rows.push(line(
        "Knob ranges are not published for this guitar; values go as typed.".into(),
        "rd-line rd-dim",
    ));
    rows
}

fn editor<S: 'static, F>(
    slot: &ToneSlotView,
    snapshot: &Snapshot,
    view: &ViewState,
    ctx: &Ctx<S, F>,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let n = slot.slot;
    let mut children: Vec<Child<S>> = vec![line(format!("Slot {}", n + 1), "rd-heading")];
    let Some(tone) = &slot.tone else {
        children.push(line("Empty slot".into(), "rd-line rd-dim"));
        children.push(ctx.send(
            "Start a tone",
            "Start a tone",
            true,
            edit(n, ToneChange::New),
        ));
        return Box::new(el("div", children).attr("class", "rd-editor"));
    };
    let f = &view.fields;
    let name = f.tone_name.text().trim().to_string();
    let gain = f.tone_gain.text().trim().parse::<f32>().ok();
    children.push(Box::new(
        el(
            "div",
            (
                ctx.field("tone-name", "Tone name", &f.tone_name),
                ctx.send(
                    "Rename",
                    "Rename tone",
                    !name.is_empty() && name != tone.name,
                    edit(n, ToneChange::Name(name.clone())),
                ),
                ctx.field("tone-gain", "Slot gain (dB)", &f.tone_gain),
                ctx.send(
                    "Set gain",
                    "Set slot gain",
                    gain.is_some_and(|g| g.is_finite() && g != 0.0),
                    edit(n, ToneChange::Gain(gain.unwrap_or(tone.gain_db))),
                ),
            ),
        )
        .attr("class", "rd-row"),
    ));
    let sustain = tone.sustain_killed.unwrap_or(false);
    children.push(Box::new(
        el(
            "div",
            (
                ctx.send(
                    if tone.feedback_suppression {
                        "Feedback suppression on"
                    } else {
                        "Feedback suppression off"
                    },
                    "Feedback suppression",
                    true,
                    edit(
                        n,
                        ToneChange::FeedbackSuppression(!tone.feedback_suppression),
                    ),
                ),
                ctx.send(
                    if sustain {
                        "Sustain kill on"
                    } else {
                        "Sustain kill off"
                    },
                    "Sustain kill",
                    true,
                    edit(n, ToneChange::SustainKilled(!sustain)),
                ),
                ctx.send(
                    "Clear slot",
                    "Clear local slot",
                    true,
                    edit(n, ToneChange::Clear),
                ),
            ),
        )
        .attr("class", "rd-row"),
    ));
    children.extend(chain(n, tone, &snapshot.effect_catalog, view, ctx));
    if gain == Some(0.0) {
        children.push(live(
            "A bank at 0 dB never plays; choose another gain".into(),
        ));
    }
    Box::new(el("div", children).attr("class", "rd-editor"))
}

pub(crate) fn screen<S: 'static, F>(
    snapshot: &Snapshot,
    view: &ViewState,
    ctx: &Ctx<S, F>,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let ready = snapshot.route(ringdown_model::Route::App).phase == ringdown_model::Phase::Ready;
    let slot = snapshot
        .tone_slots
        .iter()
        .find(|slot| slot.slot == view.tone_slot)
        .or_else(|| snapshot.tone_slots.first());
    let n = slot.map_or(0, |slot| slot.slot);
    let has_tone = slot.is_some_and(|slot| slot.tone.is_some());
    let live_apply = snapshot.live_apply;
    let mut children: Vec<Child<S>> = vec![
        Box::new(
            el("div", cambium::text(VENDOR_WARNING.to_string()))
                .attr("class", "rd-line rd-warn")
                .attr("role", "note"),
        ),
        grid(snapshot, view, ctx),
        Box::new(
            el(
                "div",
                (
                    ctx.send(
                        &format!("Switch to slot {}", n + 1),
                        &format!("Switch the guitar to slot {}", n + 1),
                        ready,
                        Command::SwitchToneSlot(n),
                    ),
                    ctx.send(
                        "Apply",
                        &format!("Apply slot {} to the guitar", n + 1),
                        ready && has_tone,
                        Command::ApplyTone(n),
                    ),
                    ctx.send(
                        if live_apply {
                            "Live apply on"
                        } else {
                            "Live apply off"
                        },
                        "Write knob edits as they are made",
                        true,
                        Command::SetLiveApply(!live_apply),
                    ),
                    ctx.send(
                        "Snapshot",
                        "Save all slots to a file",
                        true,
                        Command::SnapshotTones { path: None },
                    ),
                    ctx.send(
                        "Restore",
                        "Restore all slots from the snapshot",
                        true,
                        Command::RestoreTones { path: None },
                    ),
                    ctx.send(
                        "Import from USB",
                        "Import the guitar's stored banks into local",
                        true,
                        Command::ImportTonesFromUsb,
                    ),
                ),
            )
            .attr("class", "rd-row"),
        ),
    ];
    if !ready {
        children.push(line(
            "Connect the app link under Connection to send tones.".into(),
            "rd-line rd-dim",
        ));
    }
    if let Some(slot) = slot {
        children.push(live(slot.result.clone().unwrap_or_default()));
        children.push(editor(slot, snapshot, view, ctx));
    }
    children.push(live(snapshot.tone_notice.clone().unwrap_or_default()));
    Box::new(el("div", children).attr("class", "rd-tones"))
}

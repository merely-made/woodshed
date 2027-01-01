use crate::{Child, Ctx, ViewState, button, line, live};
use audio_pack_views::PackAction;
use cambium::{clickable, el};
use ringdown_model::{Command, GUITAR_BODY_BARS, GuitarExport, Intro, Phase, Route, Snapshot};

#[derive(Clone, Debug)]
pub enum PatternRequest {
    Pack(PackAction),
    Audition,
    StopAudition,
    ChooseExportPath,
    ChooseVolume,
}

fn queue(view: &mut ViewState, action: PackAction) {
    match action {
        PackAction::ShowBar(bar) => view.pattern_bar = bar,
        action => view.pattern_requests.push(PatternRequest::Pack(action)),
    }
}

fn request<S: 'static, F>(
    ctx: &Ctx<S, F>,
    label: &str,
    enabled: bool,
    request: PatternRequest,
) -> Child<S> {
    let lens = ctx.lens;
    Box::new(clickable(
        button(label, label, "rd-btn", enabled),
        move |s: &mut S, _| {
            if enabled {
                lens(s).pattern_requests.push(request.clone());
            }
        },
    ))
}

fn intro_name(intro: Intro) -> &'static str {
    match intro {
        Intro::FirstBar => "First bar",
        Intro::CountIn => "Count-in",
        Intro::Silent => "Silent bar",
    }
}

fn guitar<S: 'static, F>(snapshot: &Snapshot, view: &ViewState, ctx: &Ctx<S, F>) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let p = &snapshot.patterns;
    let usb = snapshot.route(Route::Usb);
    let ready = usb.phase == Phase::Ready;
    let has_kit = p.kit.is_some();
    let mut children: Vec<Child<S>> = vec![
        line("Guitar".into(), "rd-heading"),
        live(match &p.volume {
            Some(volume) if ready => format!("Volume: {volume}"),
            _ => usb.detail.clone(),
        }),
    ];
    let files: Vec<Child<S>> = if snapshot.drum_files.is_empty() {
        vec![line("No pattern files listed".into(), "rd-line rd-dim")]
    } else {
        snapshot
            .drum_files
            .iter()
            .map(|file| {
                line(
                    format!(
                        "{} · {} bytes · {}",
                        file.name,
                        file.bytes,
                        if file.locked {
                            "locked (not written by Ringdown)"
                        } else {
                            "written by Ringdown"
                        }
                    ),
                    if file.locked {
                        "rd-line rd-file rd-dim"
                    } else {
                        "rd-line rd-file"
                    },
                )
            })
            .collect()
    };
    children.push(Box::new(el("div", files).attr("class", "rd-files")));
    children.push(Box::new(
        el(
            "div",
            (
                request(
                    ctx,
                    "Choose volume folder…",
                    true,
                    PatternRequest::ChooseVolume,
                ),
                ctx.send(
                    "Find automatically",
                    "Find the guitar volume automatically",
                    p.volume_override,
                    Command::SetUsbVolume(None),
                ),
            ),
        )
        .attr("class", "rd-row"),
    ));
    let intros: Vec<Child<S>> = [Intro::FirstBar, Intro::CountIn, Intro::Silent]
        .into_iter()
        .map(|intro| {
            let on = p.export.intro == intro;
            let dispatch = ctx.dispatch.clone();
            let export = GuitarExport { intro, ..p.export };
            Box::new(clickable(
                button(
                    intro_name(intro),
                    &format!("Lead-in {}", intro_name(intro)),
                    if on { "rd-btn rd-on" } else { "rd-btn" },
                    true,
                )
                .attr("aria-pressed", on.to_string()),
                move |s: &mut S, _| dispatch(s, Command::SetGuitarExport(export)),
            )) as Child<S>
        })
        .collect();
    children.push(Box::new(
        el(
            "div",
            (line("Lead-in".into(), "rd-row-label"), el("div", intros)),
        )
        .attr("class", "rd-row"),
    ));
    let body_bars = p.export.body_for(p.pattern_bars);
    let lengths: Vec<Child<S>> = GUITAR_BODY_BARS
        .into_iter()
        .filter(|bars| usize::from(*bars).is_multiple_of(p.pattern_bars.max(1)))
        .map(|offered| {
            let on = body_bars == offered;
            let dispatch = ctx.dispatch.clone();
            let export = GuitarExport {
                body_bars: offered,
                ..p.export
            };
            Box::new(clickable(
                button(
                    &offered.to_string(),
                    &format!("Repeat {offered} bars"),
                    if on { "rd-btn rd-on" } else { "rd-btn" },
                    true,
                )
                .attr("aria-pressed", on.to_string()),
                move |s: &mut S, _| dispatch(s, Command::SetGuitarExport(export)),
            )) as Child<S>
        })
        .collect();
    children.push(Box::new(
        el(
            "div",
            (line("Bars".into(), "rd-row-label"), el("div", lengths)),
        )
        .attr("class", "rd-row"),
    ));
    let shape = match p.bars {
        Some(bars) => format!(
            "One lead-in bar, then {body_bars} bars the guitar repeats ({bars} bars in the file)."
        ),
        None => p
            .problem
            .clone()
            .unwrap_or_else(|| "Load a kit to build a file.".into()),
    };
    children.push(live(shape));
    if !p.silent.is_empty() {
        children.push(line(
            format!("The guitar has no sound for: {}.", p.silent.join(", ")),
            "rd-line rd-warn",
        ));
    }
    if let Some(refusal) = &p.refusal {
        children.push(line(format!("{refusal}."), "rd-line rd-warn"));
    } else if p.untested_on_guitar {
        children.push(line(
            "HyVibe documents this shape, but only five-bar 4/4 files have been observed to play."
                .into(),
            "rd-line rd-warn",
        ));
    }
    let name = view.fields.pattern_name.text().trim().to_string();
    children.push(ctx.field("pattern-name", "File name", &view.fields.pattern_name));
    children.push(Box::new(
        el(
            "div",
            (
                ctx.send(
                    "Send to guitar",
                    "Send to guitar",
                    has_kit && ready && p.replace.is_none() && p.refusal.is_none(),
                    Command::SendPattern { name },
                ),
                request(
                    ctx,
                    "Export to file…",
                    has_kit,
                    PatternRequest::ChooseExportPath,
                ),
            ),
        )
        .attr("class", "rd-row"),
    ));
    if let Some(file) = &p.replace {
        children.push(Box::new(
            el(
                "div",
                (
                    line(format!("Replace {file}?"), "rd-row-label"),
                    ctx.send("Replace", "Replace the file", true, Command::ConfirmReplace),
                    ctx.send(
                        "Keep it",
                        "Keep the existing file",
                        true,
                        Command::CancelReplace,
                    ),
                ),
            )
            .attr("class", "rd-row rd-editor")
            .attr("role", "alertdialog"),
        ));
    }
    if let Some(notice) = &p.notice {
        children.push(live(notice.clone()));
    }
    if p.eject {
        children.push(line(
            "Eject the guitar's volume from the system before unplugging the cable; until then \
             the file may not be complete on the guitar."
                .into(),
            "rd-line",
        ));
    }
    children.push(line(
        "Starting a pattern happens on the guitar: choose it in the guitar's Beats menu.".into(),
        "rd-line rd-dim",
    ));
    Box::new(el("div", children).attr("class", "rd-col rd-guitar-files"))
}

pub(crate) fn screen<S: 'static, F>(
    snapshot: &Snapshot,
    view: &ViewState,
    ctx: &Ctx<S, F>,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let lens = ctx.lens;
    let host = &view.patterns;
    let notice = snapshot
        .patterns
        .kit
        .clone()
        .unwrap_or_else(|| "Load a kit to start.".into());
    let panel = cambium::map_state(
        audio_pack_views::panel::<ViewState>(
            host.kit.as_ref(),
            &notice,
            false,
            false,
            view.pattern_bar,
            queue,
        ),
        move |s: &mut S| lens(s),
    );
    let tempo = snapshot.patterns.bpm;
    let mut audition: Vec<Child<S>> = vec![if host.auditioning {
        request(ctx, "Stop", true, PatternRequest::StopAudition)
    } else {
        request(
            ctx,
            "Audition",
            host.kit.is_some(),
            PatternRequest::Audition,
        )
    }];
    if let Some(bpm) = tempo {
        for (label, delta) in [("Tempo −5", -5.0), ("Tempo +5", 5.0)] {
            audition.push(ctx.send(
                label,
                label,
                true,
                Command::SetPatternTempo((bpm + delta).clamp(20.0, 400.0)),
            ));
        }
        audition.push(line(format!("{bpm:.0} BPM"), "rd-row-label"));
    }
    if let Some(note) = &host.audition_notice {
        audition.push(line(note.clone(), "rd-line rd-dim"));
    }
    Box::new(
        el(
            "div",
            (
                el(
                    "div",
                    (
                        line("Pattern".into(), "rd-heading"),
                        el("div", panel).attr("class", "rd-kit"),
                        el("div", audition).attr("class", "rd-row"),
                    ),
                )
                .attr("class", "rd-col"),
                guitar(snapshot, view, ctx),
            ),
        )
        .attr("class", "rd-patterns"),
    )
}

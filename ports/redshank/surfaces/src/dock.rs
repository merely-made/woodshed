use crate::{
    CompactCommand, CompactPlayerState, CompactView, Face, SourceKind, TransportState, format_time,
    percent,
};
use cambium::{PointerButton, PointerPhase, button_with, el, on_pointer, text};

fn next_rate(rate: u16) -> u16 {
    match rate {
        r if r < 100 => 100,
        r if r < 120 => 120,
        r if r < 150 => 150,
        _ => 80,
    }
}

fn next_volume(volume: u8) -> u8 {
    match volume {
        v if v > 80 => 80,
        v if v > 60 => 60,
        v if v > 40 => 40,
        v if v > 20 => 20,
        _ => 100,
    }
}

pub(crate) fn control(
    children: Vec<CompactView>,
    class: &str,
    label: String,
    shortcut: Option<&str>,
    enabled: bool,
    command: CompactCommand,
) -> CompactView {
    let class = if enabled {
        class.to_owned()
    } else {
        format!("{class} rs-btn-off")
    };
    let mut view = button_with(children, move |state: &mut CompactPlayerState, _| {
        if enabled {
            state.request(command.clone());
        }
    })
    .attr("class", class)
    .attr("aria-label", label);
    if let Some(shortcut) = shortcut {
        view = view.attr("aria-keyshortcuts", shortcut);
    }
    Box::new(
        view.attr("aria-disabled", if enabled { "false" } else { "true" })
            .attr("tabindex", if enabled { "0" } else { "-1" }),
    )
}

pub(crate) fn label(body: impl Into<String>) -> CompactView {
    Box::new(text(body.into()))
}

pub(crate) fn note_warning(state: &CompactPlayerState) -> Option<CompactView> {
    let warning = state.note_warning.as_ref()?;
    Some(Box::new(
        el(
            "div",
            vec![
                Box::new(el("span", text(warning.message.clone())).attr("role", "status"))
                    as CompactView,
                control(
                    vec![label("Open at approximate time")],
                    "rs-btn",
                    "Open at approximate time".into(),
                    None,
                    true,
                    CompactCommand::OpenNoteApproximately(warning.id.clone()),
                ),
            ],
        )
        .attr("class", "rs-note-identity"),
    ))
}

pub(crate) fn span(class: &str, body: impl Into<String>) -> CompactView {
    Box::new(el("span", text(body.into())).attr("class", class))
}

pub(crate) fn microlabel(state: &CompactPlayerState) -> String {
    let Some(now) = &state.now_playing else {
        return format!("NO SOURCE · {}", state.transport.micro_word());
    };
    let mut line = match &now.feed_title {
        Some(feed) => format!(
            "{} · {} · {}",
            feed.to_uppercase(),
            now.source.badge(),
            state.transport.micro_word()
        ),
        None => {
            let head = match now.source {
                SourceKind::Local => "LOCAL FILE",
                SourceKind::Cloud => "DIRECT URL",
                SourceKind::Offline => "OFFLINE COPY",
                SourceKind::HostBlob => "HOST AUDIO",
            };
            format!("{head} · {}", state.transport.micro_word())
        },
    };
    if let Some(resumed) = now.resumed_from_ms {
        line.push_str(&format!(" · RESUMED FROM {}", format_time(resumed)));
    }
    line
}

pub(crate) fn face_with(state: &CompactPlayerState, class: &str) -> CompactView {
    match state.now_playing.as_ref().map(|now| &now.face) {
        Some(Face::Artwork(url)) => Box::new(
            el("div", ())
                .attr("class", class)
                .attr("style", format!("background-image: url({url});")),
        ),
        Some(Face::Tag(tag)) => Box::new(el("div", text(tag.clone())).attr("class", class)),
        None => Box::new(el("div", ()).attr("class", class)),
    }
}

pub(crate) fn identity_title(state: &CompactPlayerState) -> String {
    if let TransportState::Unavailable(message) = &state.transport {
        return message.clone();
    }
    match &state.now_playing {
        Some(now) => now.title.clone(),
        None => "Nothing playing".to_owned(),
    }
}

fn identity_row(state: &CompactPlayerState) -> CompactView {
    let (position, duration) = match &state.now_playing {
        Some(now) => (
            format_time(now.position_ms),
            now.duration_ms.map(format_time).unwrap_or("--:--".into()),
        ),
        None => ("0:00".to_owned(), "--:--".to_owned()),
    };
    let text_block: Vec<CompactView> = vec![
        span("rs-micro", microlabel(state)),
        span("rs-title", identity_title(state)),
    ];
    let time: Vec<CompactView> = vec![
        label(position),
        span("rs-time-dim", format!(" / {duration}")),
    ];
    Box::new(
        el(
            "div",
            vec![
                face_with(state, "rs-face"),
                Box::new(el("div", text_block).attr("class", "rs-identity-text")) as CompactView,
                Box::new(el("div", time).attr("class", "rs-time")) as CompactView,
            ],
        )
        .attr("class", "rs-dock-identity"),
    )
}

fn seek_row(state: &CompactPlayerState) -> CompactView {
    let now = state.now_playing.as_ref();
    let duration = now.and_then(|now| now.duration_ms);
    let position = now.map(|now| now.position_ms).unwrap_or(0);
    let played = percent(position, duration);
    let buffered = now.map(|now| now.buffered_percent).unwrap_or(0) as f32;
    let seekable = state.transport_enabled() && duration.unwrap_or(0) > 0;

    let mut layers: Vec<CompactView> = vec![
        Box::new(el("span", ()).attr("class", "rs-seek-base")),
        Box::new(
            el("span", ())
                .attr("class", "rs-seek-buffered")
                .attr("style", format!("width: {buffered}%;")),
        ),
        Box::new(
            el("span", ())
                .attr("class", "rs-seek-played")
                .attr("style", format!("width: {played}%;")),
        ),
    ];
    for marker in now.map(|now| now.markers.as_slice()).unwrap_or(&[]) {
        let start = percent(marker.offset_ms, duration);
        match marker.end_offset_ms {
            Some(end) => {
                let width = (percent(end, duration) - start).max(0.5);
                layers.push(Box::new(
                    el("span", ())
                        .attr("class", "rs-seek-span")
                        .attr("style", format!("left: {start}%; width: {width}%;")),
                ));
            },
            None => layers.push(Box::new(
                el("span", ())
                    .attr("class", "rs-seek-tick")
                    .attr("style", format!("left: {start}%;"))
                    .attr("aria-label", marker.kind.micro_word()),
            )),
        }
    }
    layers.push(Box::new(
        el("span", ())
            .attr("class", "rs-seek-head")
            .attr("style", format!("left: {played}%;")),
    ));

    let track = el("div", layers)
        .attr("class", "rs-seek")
        .attr("role", "slider")
        .attr("aria-label", "Seek")
        .attr("aria-valuemin", "0")
        .attr("aria-valuemax", duration.unwrap_or(0).to_string())
        .attr("aria-valuenow", position.to_string())
        .attr(
            "aria-valuetext",
            match duration {
                Some(duration) => format!("{} of {}", format_time(position), format_time(duration)),
                None => format_time(position),
            },
        )
        .attr("tabindex", if seekable { "0" } else { "-1" });
    let total = duration.unwrap_or(0);
    let track = on_pointer(track, move |state: &mut CompactPlayerState, event| {
        if !seekable || event.button != PointerButton::Primary || event.size.0 <= 0.0 {
            return;
        }
        if matches!(event.phase, PointerPhase::Down | PointerPhase::Move) {
            let fraction = (event.local.0 / event.size.0).clamp(0.0, 1.0) as f64;
            state.request(CompactCommand::Seek((fraction * total as f64) as u64));
            event.prop.prevent_default();
        }
    });
    Box::new(el("div", Box::new(track) as CompactView).attr("class", "rs-seek-row"))
}

pub(crate) fn primary(state: &CompactPlayerState) -> CompactView {
    let enabled = state.transport_enabled();
    match &state.transport {
        TransportState::Completed => control(
            vec![label("Replay")],
            "rs-btn rs-btn-primary rs-btn-wide",
            "Replay".into(),
            Some("Space"),
            true,
            CompactCommand::Replay,
        ),
        TransportState::Unavailable(_) => {
            let item = state.now_playing.as_ref().map(|now| now.item_id.clone());
            match item {
                Some(item) => control(
                    vec![label("Retry")],
                    "rs-btn rs-btn-primary rs-btn-wide",
                    "Retry".into(),
                    None,
                    true,
                    CompactCommand::RetryItem(item),
                ),
                None => control(
                    vec![label("►")],
                    "rs-btn rs-btn-primary",
                    "Play".into(),
                    Some("Space"),
                    false,
                    CompactCommand::Play,
                ),
            }
        },
        TransportState::Playing => control(
            vec![label("❚❚")],
            "rs-btn rs-btn-primary",
            "Pause".into(),
            Some("Space"),
            enabled,
            CompactCommand::Pause,
        ),
        _ => control(
            vec![label("►")],
            "rs-btn rs-btn-primary",
            "Play".into(),
            Some("Space"),
            enabled,
            CompactCommand::Play,
        ),
    }
}

fn transport_controls(state: &CompactPlayerState) -> Vec<CompactView> {
    let enabled = state.transport_enabled();
    let back = state.skip_backward_ms;
    let forward = state.skip_forward_ms;
    let rate = state.rate_percent;
    let volume = state.volume_percent;
    vec![
        control(
            vec![label(format!("−{}", back / 1_000))],
            "rs-btn rs-btn-mono",
            "Skip backward".into(),
            Some("ArrowLeft"),
            enabled,
            CompactCommand::SkipBackward(back),
        ),
        primary(state),
        control(
            vec![label(format!("+{}", forward / 1_000))],
            "rs-btn rs-btn-mono",
            "Skip forward".into(),
            Some("ArrowRight"),
            enabled,
            CompactCommand::SkipForward(forward),
        ),
        control(
            vec![label(format!("{:.1}×", rate as f32 / 100.0))],
            "rs-btn rs-btn-quiet rs-rate",
            format!("Playback rate {:.1} times", rate as f32 / 100.0),
            None,
            true,
            CompactCommand::SetRate(next_rate(rate)),
        ),
        control(
            vec![label(format!("vol {volume}"))],
            "rs-btn rs-btn-quiet rs-vol",
            format!("Volume {volume} percent"),
            None,
            true,
            CompactCommand::SetVolume(next_volume(volume)),
        ),
        Box::new(el("span", ()).attr("class", "rs-spacer")),
    ]
}

pub(crate) fn text_note_button(state: &CompactPlayerState) -> CompactView {
    let enabled = state.text_capture_enabled();
    control(
        vec![
            span("rs-cap-glyph", "T"),
            span("rs-cap-label", "Text note"),
            span("rs-cap-word", "text"),
            span("rs-kbd", "N"),
        ],
        "rs-btn rs-btn-capture rs-capture-control",
        "Add text note".into(),
        Some("N"),
        enabled,
        CompactCommand::AddTextNote,
    )
}

pub(crate) fn voice_note_button(state: &CompactPlayerState) -> CompactView {
    let active = state.voice_capture_active;
    let retained = state.recording.is_some();
    let available =
        active || retained || state.transport_enabled() && state.voice_capture_available;
    let name = if active {
        "Release to save voice note"
    } else if retained {
        "Retry saving voice note"
    } else {
        "Hold to record voice note"
    };
    let class = if available {
        "rs-btn rs-btn-capture rs-capture-control"
    } else {
        "rs-btn rs-btn-capture rs-capture-control rs-btn-off"
    };
    let children: Vec<CompactView> = vec![
        span("rs-cap-glyph", "V"),
        span("rs-cap-label", "Voice note"),
        span("rs-cap-word", "hold"),
        span("rs-kbd", "R · hold"),
    ];
    let view = el("button", children)
        .attr("class", class)
        .attr("aria-label", name)
        .attr("aria-keyshortcuts", "R")
        .attr("aria-pressed", if active { "true" } else { "false" })
        .attr("aria-disabled", if available { "false" } else { "true" })
        .attr("tabindex", if available { "0" } else { "-1" });
    Box::new(on_pointer(
        view,
        move |state: &mut CompactPlayerState, event| {
            if event.button != PointerButton::Primary || !available {
                return;
            }
            match event.phase {
                PointerPhase::Down if !state.voice_capture_active => {
                    state.request(if state.recording.is_some() {
                        CompactCommand::FinishVoiceNote
                    } else {
                        CompactCommand::BeginVoiceNote
                    });
                    event.prop.prevent_default();
                },
                PointerPhase::Up if state.voice_capture_active => {
                    state.request(CompactCommand::FinishVoiceNote);
                    event.prop.prevent_default();
                },
                _ => {},
            }
        },
    ))
}

fn capture_group(state: &CompactPlayerState) -> CompactView {
    Box::new(
        el(
            "span",
            vec![text_note_button(state), voice_note_button(state)],
        )
        .attr("class", "rs-capture")
        .attr(
            "style",
            if state.recording.is_some() {
                "display:none"
            } else {
                ""
            },
        )
        .attr("role", "group")
        .attr("aria-label", "Capture"),
    )
}

fn recording_controls(state: &CompactPlayerState) -> Vec<CompactView> {
    let Some(recording) = &state.recording else {
        return Vec::new();
    };
    let anchor: Vec<CompactView> = vec![
        label("anchor frozen at "),
        span("rs-ember", format_time(recording.anchor_ms)),
        label(if recording.paused_for_capture {
            " · playback paused"
        } else {
            " · playback continues"
        }),
    ];
    let card: Vec<CompactView> = vec![
        Box::new(el("span", ()).attr(
            "class",
            if state.voice_capture_active {
                "rs-rec-dot"
            } else {
                "rs-rec-retained"
            },
        )),
        span(
            "rs-rec-word",
            if state.voice_capture_active {
                "RECORDING"
            } else {
                "CAPTURE RETAINED"
            },
        ),
        span("rs-rec-elapsed", format_time(recording.elapsed_ms)),
        Box::new(el("span", anchor).attr("class", "rs-rec-anchor")),
    ];
    vec![
        Box::new(
            el("div", card)
                .attr("class", "rs-recording")
                .attr("role", "status")
                .attr(
                    "aria-label",
                    if state.voice_capture_active {
                        "Recording voice note"
                    } else {
                        "Stopped voice capture retained"
                    },
                ),
        ),
        control(
            vec![label(if state.voice_capture_active {
                "Finish"
            } else {
                "Retry save"
            })],
            "rs-btn rs-btn-primary rs-btn-wide",
            "Finish voice note".into(),
            Some("R"),
            true,
            CompactCommand::FinishVoiceNote,
        ),
        control(
            vec![label("Cancel")],
            "rs-btn",
            "Cancel voice note".into(),
            Some("Escape"),
            true,
            CompactCommand::CancelVoiceNote,
        ),
    ]
}

fn transport_row(state: &CompactPlayerState, with_capture: bool) -> CompactView {
    let changing = if state.recording.is_some() {
        recording_controls(state)
    } else {
        transport_controls(state)
    };
    let mut children: Vec<CompactView> = vec![Box::new(
        el("span", changing).attr("class", "rs-transport-state"),
    )];
    if with_capture {
        children.push(capture_group(state));
    }
    Box::new(el("div", children).attr("class", "rs-transport-row rs-transport"))
}

pub fn player_surface(state: &CompactPlayerState) -> CompactView {
    let mut children = vec![identity_row(state)];
    children.extend(note_warning(state));
    children.extend([seek_row(state), transport_row(state, false)]);
    Box::new(
        el("section", children)
            .attr("class", "rs-player")
            .attr("role", "region")
            .attr("aria-label", "Player"),
    )
}

pub fn capture_surface(state: &CompactPlayerState) -> CompactView {
    Box::new(
        el(
            "section",
            vec![text_note_button(state), voice_note_button(state)],
        )
        .attr("class", "rs-capture")
        .attr("role", "region")
        .attr("aria-label", "Capture"),
    )
}

pub fn compact_surface(state: &CompactPlayerState) -> CompactView {
    let mut children = vec![identity_row(state)];
    children.extend(note_warning(state));
    children.extend([seek_row(state), transport_row(state, true)]);
    Box::new(
        el("div", children)
            .attr("class", "rs-dock")
            .attr("role", "region")
            .attr("aria-label", "Player"),
    )
}

#[cfg(test)]
mod tests;

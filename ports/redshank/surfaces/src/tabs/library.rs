use super::rows;
use crate::{
    CompactCommand, FeedRow, FullView, ItemRow, LibraryPlace, MenuTarget, RedshankSurfaceState,
    Scene, SourceKind, TransportState, format_bytes, format_time, scene,
};
use cambium::{TextInput, button, el, lens, text, textarea};

fn feed_detail(feed: &FeedRow) -> String {
    if let Some(failure) = &feed.failure {
        return format!("{failure} · retry");
    }
    let offline = if feed.offline_bytes == 0 {
        "nothing offline".to_owned()
    } else {
        format!("{} offline", format_bytes(feed.offline_bytes))
    };
    format!(
        "{} episodes · {} unplayed · {offline}",
        feed.episode_count, feed.unplayed_count
    )
}

fn feed_row(state: &RedshankSurfaceState, feed: &FeedRow) -> FullView {
    let selected = state
        .current_feed()
        .is_some_and(|current| current.feed_url == feed.feed_url);
    let url = feed.feed_url.clone();
    let title = feed.title.clone();
    let select_title = title.clone();
    let select = Box::new(
        button(title.clone(), move |state: &mut RedshankSurfaceState, _| {
            state.request(CompactCommand::SelectPlace(LibraryPlace::Feed(url.clone())));
        })
        .attr("class", "rs-library-title")
        .attr("aria-label", format!("Select {select_title}")),
    ) as FullView;
    let detail_command = if feed.failure.is_some() {
        Some(CompactCommand::RefreshSubscription(feed.feed_url.clone()))
    } else {
        None
    };
    let detail: FullView = match detail_command {
        Some(command) => rows::action(
            feed_detail(feed),
            format!("Retry refresh of {title}"),
            "rs-library-detail",
            command,
        ),
        None => Box::new(el("div", text(feed_detail(feed))).attr("class", "rs-library-detail")),
    };
    let refresh = rows::action(
        "Refresh",
        format!("Refresh {title}"),
        "rs-row-action",
        CompactCommand::RefreshSubscription(feed.feed_url.clone()),
    );
    let unplayed = (feed.unplayed_count > 0).then(|| rows::badge(feed.unplayed_count.to_string()));
    Box::new(
        el(
            "div",
            (
                el("span", (rows::face(&feed.face, ""), unplayed)).attr("class", "rs-library-face"),
                el("div", (select, detail)).attr("class", "rs-library-cell"),
                rows::overflow(
                    state,
                    MenuTarget::Feed(feed.feed_url.clone()),
                    &title,
                    vec![refresh],
                ),
            ),
        )
        .attr(
            "class",
            if selected {
                "rs-row rs-row-active rs-library-row"
            } else {
                "rs-row rs-library-row"
            },
        ),
    )
}

fn place_row(
    state: &RedshankSurfaceState,
    place: LibraryPlace,
    (title, label): (&'static str, &'static str),
    tag: String,
    detail: String,
) -> FullView {
    let class = if state.place == place {
        "rs-row rs-row-active rs-library-row"
    } else {
        "rs-row rs-library-row"
    };
    let select = Box::new(
        button(title, move |state: &mut RedshankSurfaceState, _| {
            state.request(CompactCommand::SelectPlace(place.clone()));
        })
        .attr("class", "rs-library-title")
        .attr("aria-label", label),
    ) as FullView;
    Box::new(
        el(
            "div",
            (
                rows::face(&crate::Face::Tag(tag), ""),
                el(
                    "div",
                    (
                        select,
                        el("div", text(detail)).attr("class", "rs-library-detail"),
                    ),
                )
                .attr("class", "rs-library-cell"),
            ),
        )
        .attr("class", class),
    )
}

fn overview_row(state: &RedshankSurfaceState) -> FullView {
    place_row(
        state,
        LibraryPlace::Overview,
        ("Overview", "Select overview"),
        "all".to_owned(),
        "every feed and local audio".to_owned(),
    )
}

fn local_items(state: &RedshankSurfaceState) -> Vec<&ItemRow> {
    state
        .items
        .iter()
        .filter(|item| item.feed_url.is_none())
        .collect()
}

fn local_row(state: &RedshankSurfaceState) -> FullView {
    let local = local_items(state);
    let placeholders = local
        .iter()
        .filter(|item| item.source == SourceKind::Cloud)
        .count();
    place_row(
        state,
        LibraryPlace::LocalAudio,
        ("Local audio", "Select local audio"),
        local.len().to_string(),
        format!("{} files · {placeholders} cloud placeholder", local.len()),
    )
}

fn section_title(title: &'static str) -> FullView {
    Box::new(el("div", rows::section_head(title, String::new())).attr("class", "rs-library-head"))
}

fn subscribe_field() -> FullView {
    let field = Box::new(
        el(
            "div",
            Box::new(lens(
                |input: &mut TextInput| textarea(input),
                |state: &mut RedshankSurfaceState| &mut state.feed_url_editor,
            )) as FullView,
        )
        .attr("class", "redshank-feed-url"),
    ) as FullView;
    let subscribe = Box::new(
        button("Subscribe", |state: &mut RedshankSurfaceState, _| {
            let url = state.feed_url_editor.text().trim().to_owned();
            state.request(CompactCommand::Subscribe(url));
        })
        .attr("class", "rs-row-action")
        .attr("aria-label", "Subscribe to podcast feed"),
    ) as FullView;
    Box::new(el("div", (field, subscribe)).attr("class", "rs-library-field"))
}

fn open_local() -> FullView {
    Box::new(
        el(
            "div",
            (
                Box::new(
                    button("Open local file", |state: &mut RedshankSurfaceState, _| {
                        state.request(CompactCommand::OpenLocalFile);
                    })
                    .attr("class", "rs-library-open")
                    .attr("aria-label", "Open local file")
                    .attr("aria-keyshortcuts", "Control+O"),
                ) as FullView,
                rows::kbd("Ctrl O"),
            ),
        )
        .attr("class", "rs-library-open-row"),
    )
}

fn status_word(item: &ItemRow) -> String {
    if item.completed {
        "completed".to_owned()
    } else if item.note_count > 0 {
        format!("{} notes", item.note_count)
    } else if item.position_ms > 0 {
        format!("resumes at {}", format_time(item.position_ms))
    } else {
        "unplayed".to_owned()
    }
}

fn primary(state: &RedshankSurfaceState, item: &ItemRow) -> FullView {
    let current = state
        .compact
        .now_playing
        .as_ref()
        .is_some_and(|now| now.item_id == item.id);
    let title = item.title.clone();
    if item.unavailable.is_some() {
        return rows::action(
            "Retry",
            format!("Retry {title}"),
            "rs-library-primary",
            CompactCommand::RetryItem(item.id.clone()),
        );
    }
    if current && state.compact.transport == TransportState::Playing {
        return rows::inert(
            "Playing",
            format!("{title} is playing"),
            "rs-library-primary",
        );
    }
    if item.completed {
        let command = if current {
            CompactCommand::Replay
        } else {
            CompactCommand::SelectItem(item.id.clone())
        };
        return rows::action(
            "Replay",
            format!("Replay {title}"),
            "rs-library-primary",
            command,
        );
    }
    if item.position_ms > 0 {
        return rows::action(
            "Resume",
            format!("Resume {title}"),
            "rs-library-primary",
            CompactCommand::SelectItem(item.id.clone()),
        );
    }
    rows::action(
        "Play",
        format!("Play {title}"),
        "rs-library-primary",
        CompactCommand::SelectItem(item.id.clone()),
    )
}

fn episode_row(state: &RedshankSurfaceState, item: &ItemRow) -> FullView {
    let current = state
        .compact
        .now_playing
        .as_ref()
        .is_some_and(|now| now.item_id == item.id);
    let buffering = current && state.compact.transport == TransportState::Buffering;
    let badge_word = if buffering {
        "BUFFERING"
    } else {
        item.source.badge()
    };
    let title = item.title.clone();
    let facts = format!(
        "{} · {} · {}",
        item.published.clone().unwrap_or_else(|| "undated".into()),
        item.duration_ms
            .map(format_time)
            .unwrap_or_else(|| "—".into()),
        status_word(item)
    );
    let mut secondary = vec![rows::action(
        "Add to queue",
        format!("Add {title} to queue"),
        "rs-row-action",
        CompactCommand::Enqueue(item.id.clone()),
    )];
    secondary.push(if item.cached_bytes.is_some() {
        rows::action(
            "Remove download",
            format!("Remove offline download for {title}"),
            "rs-row-action",
            CompactCommand::RemoveCachedItem(item.id.clone()),
        )
    } else {
        rows::action(
            "Download",
            format!("Download {title} for offline listening"),
            "rs-row-action",
            CompactCommand::CacheItem(item.id.clone()),
        )
    });
    secondary.push(rows::action(
        "Remove",
        format!("Remove {title} from library, including its notes"),
        "rs-row-action",
        CompactCommand::RemoveLibraryItem(item.id.clone()),
    ));
    secondary.push(rows::action(
        if item.pinned { "Unpin" } else { "Pin" },
        format!("{} {title}", if item.pinned { "Unpin" } else { "Pin" }),
        "rs-row-action",
        CompactCommand::PinItem(item.id.clone()),
    ));
    let unavailable = item.unavailable.as_ref().map(|message| {
        el("div", text(message.clone()))
            .attr("class", "rs-library-detail")
            .attr("role", "status")
    });
    Box::new(
        el(
            "div",
            (
                el(
                    "div",
                    (
                        el("div", (rows::pin_mark(item.pinned), text(title.clone())))
                            .attr("class", "rs-library-title"),
                        el("div", text(facts)).attr("class", "rs-library-detail"),
                        unavailable,
                    ),
                )
                .attr("class", "rs-library-cell"),
                rows::micro(badge_word),
                rows::bar(item.listened(), item.completed, "rs-library-progress"),
                primary(state, item),
                rows::overflow(
                    state,
                    MenuTarget::Episode(item.id.clone()),
                    &title,
                    secondary,
                ),
            ),
        )
        .attr(
            "class",
            if current {
                "rs-row rs-row-active rs-library-episode"
            } else {
                "rs-row rs-library-episode"
            },
        ),
    )
}

fn episode_section(state: &RedshankSurfaceState) -> FullView {
    let (head, items, empty): (FullView, Vec<&ItemRow>, &str) = match state.current_feed() {
        Some(feed) => {
            let refresh = rows::action(
                "Refresh",
                format!("Refresh {} episodes", feed.title),
                "rs-row-action",
                CompactCommand::RefreshSubscription(feed.feed_url.clone()),
            );
            let auto = super::settings::auto_download_toggle(state);
            let head = Box::new(
                el(
                    "div",
                    (
                        rows::face(&feed.face, ""),
                        el(
                            "div",
                            (
                                el("div", text(feed.title.clone()))
                                    .attr("class", "rs-library-title"),
                                el("div", text(feed.subtitle.clone().unwrap_or_default()))
                                    .attr("class", "rs-library-detail"),
                            ),
                        )
                        .attr("class", "rs-library-cell"),
                        refresh,
                        auto,
                    ),
                )
                .attr("class", "rs-library-head"),
            ) as FullView;
            let items = scene::geometry::episodes(state, Some(&feed.feed_url));
            (head, items, "No episodes in this feed yet.")
        },
        None if state.place == LibraryPlace::LocalAudio => (
            section_title("LOCAL AUDIO"),
            local_items(state),
            "No local files yet.",
        ),
        None => (
            section_title("OVERVIEW"),
            Vec::new(),
            "Choose a feed or local audio to list its episodes.",
        ),
    };
    let rows_out: Vec<FullView> = if items.is_empty() {
        vec![rows::empty_row(empty)]
    } else {
        items.iter().map(|item| episode_row(state, item)).collect()
    };
    Box::new(
        el("section", (head, rows_out))
            .attr("class", "rs-library-episodes")
            .attr("aria-label", "Episodes"),
    )
}

fn scene_block(state: &RedshankSurfaceState) -> FullView {
    let options = Scene::ALL
        .iter()
        .map(|option| {
            let option = *option;
            (
                option.label().to_owned(),
                state.scene == option,
                vec![CompactCommand::SelectScene(option)],
            )
        })
        .collect();
    Box::new(
        el(
            "div",
            (
                super::controls::segment("Scene", options),
                scene::panel(state),
            ),
        )
        .attr("class", "rs-library-scene"),
    )
}

pub fn panel(state: &RedshankSurfaceState) -> FullView {
    let feeds: Vec<FullView> = state
        .feeds
        .iter()
        .map(|feed| feed_row(state, feed))
        .collect();
    let roster = el(
        "section",
        (
            rows::section_head(
                "SUBSCRIPTIONS · NODES",
                format!("{} feeds", state.feeds.len()),
            ),
            overview_row(state),
            feeds,
            local_row(state),
            subscribe_field(),
            open_local(),
        ),
    )
    .attr("class", "rs-library-feeds")
    .attr("aria-label", "Subscriptions");

    Box::new(
        el(
            "section",
            (roster, episode_section(state), scene_block(state)),
        )
        .attr("class", "rs-panel rs-library"),
    )
}

#[cfg(test)]
mod tests;

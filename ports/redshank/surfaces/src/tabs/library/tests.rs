use super::*;
use crate::tabs::tests_support::{act, click, commands, markup, open_menu, playing, runner};
use crate::{Face, ItemRow, LibraryPlace};
use redshank_model::ItemId;

fn feed() -> FeedRow {
    FeedRow {
        feed_url: "https://example.test/feed.xml".into(),
        title: "The Allusionist".into(),
        subtitle: Some("Helen Zaltzman".into()),
        face: Face::Tag("AL".into()),
        episode_count: 214,
        unplayed_count: 3,
        offline_bytes: 340 * 1024 * 1024,
        last_refreshed_ms: None,
        failure: None,
    }
}

fn episode(id: &str, title: &str) -> ItemRow {
    ItemRow {
        id: ItemId(id.into()),
        title: title.into(),
        feed_url: Some("https://example.test/feed.xml".into()),
        feed_title: Some("The Allusionist".into()),
        face: Face::Tag("mp3".into()),
        source: SourceKind::Cloud,
        duration_ms: Some(2_480_000),
        position_ms: 0,
        completed: false,
        published: Some("Sep 11".into()),
        cached_bytes: None,
        note_count: 0,
        unavailable: None,
        pinned: false,
        representation: None,
    }
}

fn library() -> RedshankSurfaceState {
    let mut state = RedshankSurfaceState::default();
    state.feeds.push(feed());
    state.place = LibraryPlace::Feed("https://example.test/feed.xml".into());
    state.items.push(episode("e-214", "214 · The backlog"));
    state.items.push(ItemRow {
        position_ms: 600_000,
        ..episode("e-212", "212 · Eponyms IV")
    });
    state.items.push(ItemRow {
        completed: true,
        ..episode("e-211", "211 · Bonus 2025")
    });
    state
}

#[test]
fn roster_row_shows_counts_badge_and_offline_bytes() {
    let markup = markup(library(), panel);
    assert!(markup.contains("214 episodes · 3 unplayed · 340 MiB offline"));
    assert!(markup.contains("rs-badge"));
    assert!(markup.contains(">3<"));
    assert!(markup.contains("Local audio"));
}

#[test]
fn library_and_scenes_share_chronological_episode_order() {
    let mut state = library();
    state.items = [
        (
            "old",
            "Older Wednesday",
            Some("Wed, 23 Sep 2026 07:00:00 -0000"),
        ),
        ("missing-b", "Undated", None),
        (
            "new",
            "Latest Sunday",
            Some("Sun, 27 Sep 2026 13:00:00 -0000"),
        ),
        ("invalid", "Invalid date", Some("garbage")),
        ("year", "Previous year", Some("2025-12-31")),
        ("missing-a", "Undated", None),
    ]
    .into_iter()
    .map(|(id, title, published)| ItemRow {
        published: published.map(str::to_owned),
        ..episode(id, title)
    })
    .collect();
    let url = Some("https://example.test/feed.xml");
    let ids = |rows: Vec<&ItemRow>| {
        rows.into_iter()
            .map(|row| row.id.0.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(scene::geometry::episodes(&state, url)),
        ["new", "old", "year", "invalid", "missing-a", "missing-b"]
    );
    assert_eq!(
        ids(scene::geometry::episodes_oldest_first(&state, url)),
        ["year", "old", "new", "invalid", "missing-a", "missing-b"]
    );
    let output = markup(state, episode_section);
    let positions: Vec<_> = [
        "Latest Sunday",
        "Older Wednesday",
        "Previous year",
        "Invalid date",
        "Undated",
    ]
    .iter()
    .map(|title| output.find(title).unwrap())
    .collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn refresh_failure_offers_a_retry_that_refreshes() {
    let mut state = library();
    state.feeds[0].failure = Some("refresh failed".into());
    let mut runner = runner(state, panel);
    click(&mut runner, "Retry refresh of The Allusionist");
    assert_eq!(
        commands(&mut runner),
        [CompactCommand::RefreshSubscription(
            "https://example.test/feed.xml".into()
        )]
    );
}

#[test]
fn overview_each_feed_and_local_audio_are_separate_choices() {
    let mut runner = runner(library(), panel);
    click(&mut runner, "Select overview");
    click(&mut runner, "Select The Allusionist");
    click(&mut runner, "Select local audio");
    assert_eq!(
        commands(&mut runner),
        [
            CompactCommand::SelectPlace(LibraryPlace::Overview),
            CompactCommand::SelectPlace(LibraryPlace::Feed("https://example.test/feed.xml".into())),
            CompactCommand::SelectPlace(LibraryPlace::LocalAudio),
        ]
    );
}

#[test]
fn local_audio_lists_local_files_beside_a_subscription() {
    let mut state = library();
    state.compact = playing();
    state.items.push(ItemRow {
        feed_url: None,
        feed_title: None,
        source: SourceKind::Local,
        ..episode("tape", "Kitchen tape")
    });
    state.place = LibraryPlace::LocalAudio;
    let local = markup(state.clone(), episode_section);
    assert!(local.contains("LOCAL AUDIO"));
    assert!(local.contains("Kitchen tape"));
    assert!(!local.contains("214 · The backlog"));

    state.place = LibraryPlace::Overview;
    let overview = markup(state, episode_section);
    assert!(overview.contains("Choose a feed or local audio to list its episodes."));
    assert!(!overview.contains("Kitchen tape"));
}

#[test]
fn only_the_chosen_place_is_marked() {
    for place in [
        LibraryPlace::Overview,
        LibraryPlace::LocalAudio,
        LibraryPlace::Feed("https://example.test/feed.xml".into()),
    ] {
        let mut state = library();
        state.place = place;
        let markup = markup(state, panel);
        assert_eq!(markup.matches("rs-row-active rs-library-row").count(), 1);
    }
}

#[test]
fn each_episode_has_exactly_one_primary_action() {
    let markup = markup(library(), panel);
    assert!(markup.contains("aria-label=\"Play 214 · The backlog\""));
    assert!(markup.contains("aria-label=\"Resume 212 · Eponyms IV\""));
    assert!(markup.contains("aria-label=\"Replay 211 · Bonus 2025\""));
    assert_eq!(markup.matches("rs-library-primary").count(), 3);
}

#[test]
fn the_playing_item_reads_playing_and_refuses_its_command() {
    let mut state = library();
    state.compact = playing();
    state.items[0].id = ItemId("episode-42".into());
    let mut runner = runner(state, panel);
    assert!(
        runner
            .dom()
            .borrow()
            .outer_html(runner.root())
            .contains("is playing")
    );
    click(&mut runner, "214 · The backlog is playing");
    assert!(commands(&mut runner).is_empty());
}

#[test]
fn buffering_the_current_item_swaps_its_badge() {
    let mut state = library();
    state.compact = playing();
    state.compact.transport = TransportState::Buffering;
    state.items[0].id = ItemId("episode-42".into());
    assert!(markup(state, panel).contains(">BUFFERING<"));
}

#[test]
fn episodes_download_then_remove_and_leave_the_library() {
    let mut runner = runner(library(), panel);
    open_menu(&mut runner, EPISODE);
    click(
        &mut runner,
        "Download 214 · The backlog for offline listening",
    );
    assert_eq!(
        commands(&mut runner),
        [CompactCommand::CacheItem(ItemId("e-214".into()))]
    );
    runner.update(|state| state.items[0].cached_bytes = Some(4096));
    click(&mut runner, "Remove offline download for 214 · The backlog");
    click(
        &mut runner,
        "Remove 214 · The backlog from library, including its notes",
    );
    assert_eq!(
        commands(&mut runner),
        [
            CompactCommand::RemoveCachedItem(ItemId("e-214".into())),
            CompactCommand::RemoveLibraryItem(ItemId("e-214".into())),
        ]
    );
}

#[test]
fn unavailable_episode_shows_its_message_and_retries() {
    let mut state = library();
    state.items[0].unavailable = Some("Cloud object is gone".into());
    let mut runner = runner(state, panel);
    assert!(
        runner
            .dom()
            .borrow()
            .outer_html(runner.root())
            .contains("Cloud object is gone")
    );
    click(&mut runner, "Retry 214 · The backlog");
    assert_eq!(
        commands(&mut runner),
        [CompactCommand::RetryItem(ItemId("e-214".into()))]
    );
}

#[test]
fn the_quiet_field_subscribes_and_opens_local_files() {
    let mut state = library();
    state.feed_url_editor = TextInput::new("https://example.test/new.xml");
    let mut runner = runner(state, panel);
    assert!(
        runner
            .dom()
            .borrow()
            .outer_html(runner.root())
            .contains("redshank-feed-url")
    );
    click(&mut runner, "Subscribe to podcast feed");
    click(&mut runner, "Open local file");
    assert_eq!(
        commands(&mut runner),
        [
            CompactCommand::Subscribe("https://example.test/new.xml".into()),
            CompactCommand::OpenLocalFile,
        ]
    );
}

#[test]
fn the_phone_scene_block_selects_a_projection() {
    let mut runner = runner(library(), panel);
    assert!(
        runner
            .dom()
            .borrow()
            .outer_html(runner.root())
            .contains("rs-library-scene")
    );
    click(&mut runner, "Scene: orrery");
    assert_eq!(
        commands(&mut runner),
        [CompactCommand::SelectScene(Scene::Orrery)]
    );
}

const EPISODE: &str = "214 · The backlog";

fn markup_of(runner: &crate::tabs::tests_support::Runner) -> String {
    runner.dom().borrow().outer_html(runner.root())
}

#[test]
fn a_feed_row_hides_refresh_behind_its_menu() {
    let mut runner = runner(library(), panel);
    let label = "aria-label=\"Refresh The Allusionist\"";
    assert!(!markup_of(&runner).contains(label));
    let opened = act(&mut runner, "More actions for The Allusionist");
    assert_eq!(
        opened,
        [CompactCommand::ToggleMenu(Some(crate::MenuTarget::Feed(
            "https://example.test/feed.xml".into()
        )))]
    );
    assert!(markup_of(&runner).contains(label));
}

#[test]
fn an_episode_menu_pins_and_unpins() {
    let mut runner = runner(library(), panel);
    open_menu(&mut runner, EPISODE);
    click(&mut runner, &format!("Pin {EPISODE}"));
    assert_eq!(
        commands(&mut runner),
        [CompactCommand::PinItem(ItemId("e-214".into()))]
    );
    runner.update(|state| state.items[0].pinned = true);
    let markup = markup_of(&runner);
    assert!(markup.contains("rs-pin-mark"));
    assert!(markup.contains(&format!("Unpin {EPISODE}")));
}

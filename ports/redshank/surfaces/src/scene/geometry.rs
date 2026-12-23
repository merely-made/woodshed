use crate::{ItemRow, NoteSummary, RedshankSurfaceState, SourceKind, format_time};
use redshank_model::ItemId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeState {
    Unplayed,
    Listened,
    Progress,
    Now,
}

impl NodeState {
    pub fn modifier(self) -> &'static str {
        match self {
            Self::Unplayed => "",
            Self::Listened => " rs-node-listened",
            Self::Progress => " rs-node-progress",
            Self::Now => " rs-node-now",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Unplayed => "unplayed",
            Self::Listened => "listened",
            Self::Progress => "in progress",
            Self::Now => "now",
        }
    }
}

pub fn now_playing(state: &RedshankSurfaceState) -> Option<&ItemId> {
    state.compact.now_playing.as_ref().map(|now| &now.item_id)
}

pub fn node_state(item: &ItemRow, now: Option<&ItemId>) -> NodeState {
    if now == Some(&item.id) {
        NodeState::Now
    } else if item.completed {
        NodeState::Listened
    } else if item.position_ms > 0 {
        NodeState::Progress
    } else {
        NodeState::Unplayed
    }
}

pub fn node_class(state: NodeState, extra: &str) -> String {
    format!("rs-node{}{extra}", state.modifier())
}

fn publication_instant(value: Option<&str>) -> Option<i128> {
    use time::{
        Date, OffsetDateTime,
        format_description::well_known::{Rfc2822, Rfc3339},
    };
    let value = value?.trim();
    OffsetDateTime::parse(value, &Rfc2822)
        .or_else(|_| OffsetDateTime::parse(value, &Rfc3339))
        .map(|date| date.unix_timestamp_nanos())
        .ok()
        .or_else(|| {
            Date::parse(
                value,
                time::macros::format_description!("[year]-[month]-[day]"),
            )
            .ok()
            .map(|date| date.midnight().assume_utc().unix_timestamp_nanos())
        })
}

pub fn episodes<'a>(state: &'a RedshankSurfaceState, feed_url: Option<&str>) -> Vec<&'a ItemRow> {
    ordered_episodes(state, feed_url, false)
}

fn ordered_episodes<'a>(
    state: &'a RedshankSurfaceState,
    feed_url: Option<&str>,
    oldest_first: bool,
) -> Vec<&'a ItemRow> {
    let mut rows: Vec<&ItemRow> = state
        .items
        .iter()
        .filter(|item| item.feed_url.as_deref() == feed_url)
        .collect();
    rows.sort_by_cached_key(|row| {
        let instant = publication_instant(row.published.as_deref());
        (
            instant.is_none(),
            instant.map(|value| if oldest_first { value } else { -value }),
            row.title.clone(),
            row.id.clone(),
        )
    });
    rows
}

pub fn episodes_oldest_first<'a>(
    state: &'a RedshankSurfaceState,
    feed_url: Option<&str>,
) -> Vec<&'a ItemRow> {
    ordered_episodes(state, feed_url, true)
}

pub fn notes_for<'a>(state: &'a RedshankSurfaceState, id: &ItemId) -> Vec<&'a NoteSummary> {
    let mut notes: Vec<&NoteSummary> = state
        .notes
        .iter()
        .filter(|note| &note.item_id == id)
        .collect();
    notes.sort_by_key(|note| note.offset_ms);
    notes
}

pub fn ring_point(index: usize, count: usize, radius: f32) -> (f32, f32) {
    let count = count.max(1);
    let angle = index as f32 / count as f32 * std::f32::consts::TAU;
    (radius * angle.sin(), -radius * angle.cos())
}

pub fn short_label(item: &ItemRow) -> String {
    if let Some((head, _)) = item.title.split_once(" · ")
        && head.len() <= 8
    {
        return head.to_owned();
    }
    let label = item.published.clone().unwrap_or_else(|| item.title.clone());
    const MAX: usize = 10;
    if label.chars().count() > MAX {
        let mut short: String = label.chars().take(MAX - 1).collect();
        short.push('…');
        short
    } else {
        label
    }
}

pub fn badge(item: &ItemRow, now: Option<&ItemId>) -> &'static str {
    if now == Some(&item.id) {
        "NOW"
    } else {
        item.source.badge()
    }
}

pub fn meta_line(item: &ItemRow, now: Option<&ItemId>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(published) = &item.published {
        parts.push(published.clone());
    }
    let state = node_state(item, now);
    parts.push(match (state, item.duration_ms) {
        (NodeState::Listened, _) => "completed".to_owned(),
        (_, Some(duration)) if item.position_ms > 0 => {
            format!(
                "{} / {}",
                format_time(item.position_ms),
                format_time(duration)
            )
        },
        (_, Some(duration)) => format_time(duration),
        _ => "unplayed".to_owned(),
    });
    parts.push(badge(item, now).to_owned());
    parts.join(" · ")
}

pub fn action_word(item: &ItemRow, now: Option<&ItemId>) -> &'static str {
    match node_state(item, now) {
        NodeState::Now => "Playing",
        NodeState::Listened => "Replay",
        NodeState::Progress => "Resume",
        NodeState::Unplayed => "Play",
    }
}

pub fn note_tally(notes: &[&NoteSummary]) -> Option<String> {
    if notes.is_empty() {
        return None;
    }
    let voice = notes
        .iter()
        .filter(|note| note.kind() == crate::NoteKind::Voice)
        .count();
    let text = notes.len() - voice;
    let mut line = format!("{} notes", notes.len());
    if text > 0 {
        line.push_str(&format!(" · {text} text"));
    }
    if voice > 0 {
        line.push_str(&format!(" · {voice} voice"));
    }
    Some(line)
}

pub fn note_times(notes: &[&NoteSummary]) -> String {
    notes
        .iter()
        .map(|note| format_time(note.offset_ms))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn representation(item: &ItemRow) -> &'static str {
    let checked = item.representation.as_ref().and_then(|it| it.matches);
    match item.source {
        SourceKind::Offline if checked == Some(true) => "cached · matches",
        SourceKind::Offline => "cached",
        SourceKind::Local => "local file",
        SourceKind::HostBlob => "host blob",
        SourceKind::Cloud => "cloud",
    }
}

pub fn note_body(note: &NoteSummary) -> String {
    match &note.body {
        crate::NoteSummaryBody::Text(body) => body.clone(),
        crate::NoteSummaryBody::Voice { duration_ms, .. } => {
            format!("voice · {}", format_time(*duration_ms))
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{publication_instant, representation};
    use crate::{RepresentationSummary, SourceKind};

    #[test]
    fn a_cached_item_is_said_to_match_only_when_the_comparison_did() {
        let mut item = crate::scene::test_fixture::fixture().items[0].clone();
        item.source = SourceKind::Offline;
        assert_eq!(representation(&item), "cached");
        for (matches, label) in [
            (None, "cached"),
            (Some(false), "cached"),
            (Some(true), "cached · matches"),
        ] {
            item.representation = Some(RepresentationSummary {
                matches,
                ..Default::default()
            });
            assert_eq!(representation(&item), label);
        }
    }

    #[test]
    fn publication_dates_compare_utc_instants_across_feed_formats() {
        let utc = publication_instant(Some("2026-09-27T00:00:00Z")).unwrap();
        for same in [
            "Sun, 27 Sep 2026 00:00:00 -0000",
            "Sat, 26 Sep 2026 20:00:00 -0400",
            "2026-09-27T02:00:00+02:00",
            "2026-09-27",
        ] {
            assert_eq!(publication_instant(Some(same)), Some(utc), "{same}");
        }
        assert!(publication_instant(Some("Wed, 23 Sep 2026 07:00:00 -0000")).unwrap() < utc);
        assert!(
            publication_instant(Some("Wed, 31 Dec 2025 23:59:59 +0000")).unwrap()
                < publication_instant(Some("2026-01-01")).unwrap()
        );
        for invalid in [None, Some(""), Some("not a date"), Some("2026-02-30")] {
            assert_eq!(publication_instant(invalid), None);
        }
    }
}

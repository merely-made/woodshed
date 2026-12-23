use crate::{FeedRow, RedshankSurfaceState};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum LibraryPlace {
    #[default]
    Overview,
    LocalAudio,
    Feed(String),
}

impl LibraryPlace {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::LocalAudio => "local",
            Self::Feed(_) => "feed",
        }
    }

    pub fn feed_url(&self) -> Option<&str> {
        match self {
            Self::Feed(url) => Some(url),
            Self::Overview | Self::LocalAudio => None,
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "place:overview" => Some(Self::Overview),
            "place:local" => Some(Self::LocalAudio),
            _ => {
                let url = label.strip_prefix("feed:")?.trim();
                (!url.is_empty()).then(|| Self::Feed(url.to_owned()))
            },
        }
    }
}

impl RedshankSurfaceState {
    pub fn current_feed(&self) -> Option<&FeedRow> {
        self.feed(self.place.feed_url()?)
    }

    pub fn opening_place(&self) -> LibraryPlace {
        let playing = self.selected_item();
        if playing.is_some_and(|item| item.feed_url.is_none()) {
            return LibraryPlace::LocalAudio;
        }
        let feed = playing
            .and_then(|item| self.feed(item.feed_url.as_deref()?))
            .or_else(|| self.feeds.first());
        match feed {
            Some(feed) => LibraryPlace::Feed(feed.feed_url.clone()),
            None if self.items.is_empty() => LibraryPlace::Overview,
            None => LibraryPlace::LocalAudio,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LibraryPlace;
    use crate::scene::test_fixture::{FEED, fixture, item_id};

    #[test]
    fn the_app_opens_on_what_plays_then_on_the_first_feed() {
        let mut state = fixture();
        assert_eq!(state.opening_place(), LibraryPlace::Feed(FEED.into()));

        state.compact.now_playing.as_mut().unwrap().item_id = item_id("local1");
        assert_eq!(state.opening_place(), LibraryPlace::LocalAudio);

        state.compact.now_playing = None;
        assert_eq!(state.opening_place(), LibraryPlace::Feed(FEED.into()));

        state.feeds.clear();
        assert_eq!(state.opening_place(), LibraryPlace::LocalAudio);
        state.items.clear();
        assert_eq!(state.opening_place(), LibraryPlace::Overview);
    }

    #[test]
    fn a_chosen_place_stays_when_something_else_plays() {
        let mut state = fixture();
        for place in [LibraryPlace::Overview, LibraryPlace::LocalAudio] {
            state.place = place;
            assert!(state.compact.now_playing.is_some());
            assert!(state.current_feed().is_none());
        }
        state.place = LibraryPlace::Feed(FEED.into());
        state.compact.now_playing = None;
        assert_eq!(state.current_feed().unwrap().feed_url, FEED);
    }

    #[test]
    fn labels_name_each_place() {
        for (label, place) in [
            ("place:overview", Some(LibraryPlace::Overview)),
            ("place:local", Some(LibraryPlace::LocalAudio)),
            (
                "feed: https://a.example/f ",
                Some(LibraryPlace::Feed("https://a.example/f".into())),
            ),
            ("feed:", None),
            ("place:shelf", None),
        ] {
            assert_eq!(LibraryPlace::from_label(label), place, "{label}");
        }
    }
}

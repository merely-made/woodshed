use super::*;
use hocket_model::{Layer, Phrase, PlaybackMode, Track, TrackColor, TrackId};
use serde_json::json;
use woodshedding::identity::{CardId, WorkingSetId};

struct Device {
    bundle: ProjectBundle,
    links: TakeLinks,
    base: Records,
}

fn at(n: usize, cards: &[music_domain::capture::LoopSegmentId]) -> Take {
    Take { card: cards[n] }
}

struct Take {
    card: music_domain::capture::LoopSegmentId,
}

fn cards() -> Vec<music_domain::capture::LoopSegmentId> {
    let set = WorkingSetId::fresh();
    let card = |_| serde_json::to_value(CardId::fresh()).unwrap();
    let ids = (0..2)
        .map(card)
        .map(|card| json!({ "set": set, "card": card }));
    ids.map(|id| serde_json::from_value(id).unwrap()).collect()
}

fn session(id: Option<SessionId>) -> ProjectBundle {
    let mut session = Session::new_with_track_count(0, PlaybackMode::SelectOne { active: None });
    if let Some(id) = id {
        session.id = id;
    }
    ProjectBundle::new(session, History::new())
}

impl Device {
    fn new() -> Self {
        let bundle = session(None);
        Self {
            links: TakeLinks {
                session: bundle.session.id,
                ..TakeLinks::default()
            },
            bundle,
            base: Records::default(),
        }
    }

    fn of(records: &Records) -> Self {
        let links = links(records).unwrap();
        Self {
            bundle: recording(records, links.session).unwrap().unwrap(),
            links,
            base: records.clone(),
        }
    }

    fn commit(&mut self, edit: Edit, now: u64) {
        let ProjectBundle {
            session, history, ..
        } = &mut self.bundle;
        history.commit(edit, session, now);
    }

    fn take(&mut self, take: Take, sound: u8, now: u64) -> PhraseId {
        let id = take.card;
        let known = self.links.links.iter().find(|link| link.id == id);
        let track = match known.map(|link| link.track) {
            Some(track) => track,
            None => {
                let mode = PlaybackMode::SelectOne { active: None };
                let track = Track::new_with_mode("Card", TrackColor::from_palette_index(0), mode);
                let id = track.id;
                self.commit(Edit::AddTrack { track }, now);
                id
            },
        };
        let phrase = Phrase::new(MediaRef([sound; 32]), 1, 100.0, now);
        let (phrase_id, layer) = (phrase.id, Layer::new(phrase.id));
        let held = self.bundle.session.track(track).unwrap();
        let (from, to) = (held.playback_mode.active_layer(), held.layers.len() as u16);
        let append = Edit::AppendLayer {
            track_id: track,
            phrase,
            layer,
        };
        self.commit(append, now);
        let select = Edit::SelectActiveLayer {
            track_id: track,
            from,
            to: Some(to),
        };
        self.commit(select, now);
        let timing = json!({ "bpm": 100.0, "beats": 4, "bars": 1 });
        self.links.links.push(TakeLink {
            id,
            track,
            phrase: phrase_id,
            timing: serde_json::from_value(timing).unwrap(),
        });
        self.links.active.retain(|active| active.id != id);
        self.links.active.push(ActiveTake {
            id,
            phrase: phrase_id,
        });
        self.links.active.sort_by_key(|active| active.id);
        phrase_id
    }

    fn records(&self) -> Records {
        let mut records = self.base.clone();
        for phrase in self.bundle.session.phrases.values() {
            let name = media_name(phrase.media);
            if !records.0.contains_key(&format!("{MEDIA}/{name}")) {
                put_media(&mut records, &name, json!({ "body": name }));
            }
        }
        put_recording(&mut records, &self.bundle).unwrap();
        records.0.insert(LINKS.into(), body(&self.links).unwrap());
        records
    }
}

fn both_ways(shared: &[Records], a: &Records, b: &Records) -> Device {
    let merged = merge(shared, a, b).unwrap();
    assert_eq!(merged, merge(shared, b, a).unwrap());
    assert_eq!(merge(shared, &merged, &merged).unwrap(), merged);
    validate(&merged).unwrap();
    let device = Device::of(&merged);
    let mut replayed = device.bundle.clone();
    let root = replayed.history.root;
    replayed
        .history
        .checkout(root, &mut replayed.session)
        .unwrap();
    assert!(replayed.session.tracks.is_empty(), "every edit undoes");
    let head = device.bundle.history.head;
    replayed
        .history
        .checkout(head, &mut replayed.session)
        .unwrap();
    assert_eq!(replayed.session, device.bundle.session);
    device
}

fn heard(device: &Device, track: TrackId) -> Option<PhraseId> {
    let track = device.bundle.session.track(track)?;
    let at = track.playback_mode.active_layer()?;
    Some(track.layers[at as usize].phrase_id)
}

#[test]
fn a_recording_round_trips_and_forgets_unused_audio() {
    let cards = cards();
    let mut device = Device::new();
    device.take(at(0, &cards), 1, 10);
    let mut records = device.records();
    validate(&records).unwrap();
    assert_eq!(Device::of(&records).bundle, device.bundle);
    let empty = session(Some(device.bundle.session.id));
    put_recording(&mut records, &empty).unwrap();
    assert_eq!(media(&records).count(), 0);
    remove_recording(&mut records, empty.session.id).unwrap();
    records.0.remove(LINKS);
    assert!(records.0.is_empty());
}

#[test]
fn takes_recorded_apart_are_all_kept_and_the_latest_plays() {
    let cards = cards();
    let mut first = Device::new();
    let shared = first.take(at(0, &cards), 1, 10);
    let base = first.records();
    let (mut here, mut there) = (Device::of(&base), Device::of(&base));
    let ours = here.take(at(0, &cards), 2, 20);
    let theirs = there.take(at(0, &cards), 3, 30);
    let other = there.take(at(1, &cards), 4, 31);
    let merged = both_ways(&[base], &here.records(), &there.records());
    let kept: BTreeSet<_> = merged.links.links.iter().map(|link| link.phrase).collect();
    assert_eq!(kept, [shared, ours, theirs, other].into());
    assert_eq!(merged.links.active_phrase(cards[0]), Some(theirs));
    assert_eq!(merged.links.active_phrase(cards[1]), Some(other));
    assert_eq!(merged.bundle.session.phrases.len(), 4);
    let track = merged.links.link(other).unwrap().track;
    assert_eq!(heard(&merged, track), Some(other));
    assert_eq!(media(&merged.base).count(), 4);
}

#[test]
fn first_takes_from_two_devices_join_one_recording() {
    let cards = cards();
    let (mut here, mut there) = (Device::new(), Device::new());
    let ours = here.take(at(0, &cards), 1, 10);
    let theirs = there.take(at(1, &cards), 2, 20);
    let merged = both_ways(&[], &here.records(), &there.records());
    assert_eq!(sessions(&merged.base).unwrap().len(), 1);
    let kept: BTreeSet<_> = merged.bundle.session.phrases.keys().copied().collect();
    assert_eq!(kept, [ours, theirs].into());
    assert_eq!(merged.links.active.len(), 2);
}

#[test]
fn a_purge_on_one_device_stays_purged_beside_a_new_take() {
    let cards = cards();
    let mut first = Device::new();
    let old = first.take(at(0, &cards), 1, 10);
    first.take(at(0, &cards), 2, 11);
    let base = first.records();
    let (mut here, mut there) = (Device::of(&base), Device::of(&base));
    let id = here.bundle.session.id;
    here.bundle = session(Some(id));
    here.links.links.clear();
    here.links.active.clear();
    let kept = here.take(at(0, &cards), 2, 11);
    let new = there.take(at(1, &cards), 3, 30);
    let merged = both_ways(&[base], &here.records(), &there.records());
    let links: BTreeSet<_> = merged.links.links.iter().map(|link| link.phrase).collect();
    assert_eq!(links, [kept, new].into());
    assert!(!links.contains(&old));
}

#[test]
fn an_edit_or_audio_with_no_recording_is_refused() {
    let cards = cards();
    let mut device = Device::new();
    device.take(at(0, &cards), 1, 10);
    let mut records = device.records();
    put_media(&mut records, &"ab".repeat(32), json!({}));
    assert!(validate(&records).unwrap_err().contains("no recording"));
    let mut records = device.records();
    let id = device.bundle.session.id;
    records.0.remove(&format!("{RECORDING}/{id}"));
    assert!(validate(&records).is_err());
}

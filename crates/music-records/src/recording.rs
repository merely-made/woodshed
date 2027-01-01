use crate::Records;
use hocket_model::{
    Edit, History, HistoryNode, MediaRef, NodeId, PhraseId, ProjectBundle, Session, SessionId,
};
use music_domain::capture::{ActiveTake, GuitarTake, TakeLink, TakeLinks};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const LINKS: &str = "practice/recorder_links";
const RECORDING: &str = "recording";

/// The recorder header, not the session's display name or a media object.
pub fn project_node(id: SessionId) -> String {
    let iri = format!("{}{RECORDING}/{id}", crate::projects::VOCABULARY.prefix);
    mere::model::ResourceNode::for_term(&iri).id().to_string()
}
const EDIT: &str = "recording-edit";
const MEDIA: &str = "recording-media";
pub(crate) const KINDS: [&str; 3] = [RECORDING, EDIT, MEDIA];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    root: NodeId,
    head: NodeId,
    session: Session,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    audio_pack: Option<audio_packs::PackSelection>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    recording: SessionId,
    node: HistoryNode,
}

pub(crate) fn holds(key: &str) -> bool {
    key == LINKS || of_recording(key)
}

pub(crate) fn of_recording(key: &str) -> bool {
    let kind = key.split_once('/').map(|(kind, _)| kind);
    kind.is_some_and(|kind| KINDS.contains(&kind))
}

pub fn media_name(media: MediaRef) -> String {
    media.0.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn recording(records: &Records, id: SessionId) -> Result<Option<ProjectBundle>, String> {
    if !records.0.contains_key(&format!("{RECORDING}/{id}")) {
        return Ok(None);
    }
    let header: Header = records.get(&format!("{RECORDING}/{id}"))?;
    if header.session.id != id {
        return Err("a recording differs from its address".into());
    }
    let mut nodes = BTreeMap::new();
    for (name, _) in records.of(EDIT) {
        let step: Step = records.get(&format!("{EDIT}/{name}"))?;
        if step.node.id.to_string() != name {
            return Err("a recording's edit differs from its address".into());
        }
        if step.recording == id {
            nodes.insert(step.node.id, step.node);
        }
    }
    let history = History {
        root: header.root,
        head: header.head,
        nodes,
    };
    let bundle = ProjectBundle {
        audio_pack: header.audio_pack,
        ..ProjectBundle::new(header.session, history)
    };
    bundle.validate().map_err(|error| error.to_string())?;
    Ok(Some(bundle))
}

pub fn put_recording(records: &mut Records, bundle: &ProjectBundle) -> Result<(), String> {
    bundle.validate().map_err(|error| error.to_string())?;
    let id = bundle.session.id;
    clear(records, id)?;
    let header = Header {
        root: bundle.history.root,
        head: bundle.history.head,
        session: bundle.session.clone(),
        audio_pack: bundle.audio_pack.clone(),
    };
    records.put(format!("{RECORDING}/{id}"), body(&header)?)?;
    for node in bundle.history.nodes.values() {
        let step = Step {
            recording: id,
            node: node.clone(),
        };
        records.put(format!("{EDIT}/{}", node.id), body(&step)?)?;
    }
    keep_used_media(records)
}

pub fn remove_recording(records: &mut Records, id: SessionId) -> Result<(), String> {
    clear(records, id)?;
    keep_used_media(records)
}

fn clear(records: &mut Records, id: SessionId) -> Result<(), String> {
    let mut gone = vec![format!("{RECORDING}/{id}")];
    for (name, _) in records.of(EDIT) {
        let key = format!("{EDIT}/{name}");
        if records.get::<Step>(&key)?.recording == id {
            gone.push(key);
        }
    }
    records.0.retain(|key, _| !gone.contains(key));
    Ok(())
}

pub fn media(records: &Records) -> impl Iterator<Item = (&str, &Value)> {
    records.of(MEDIA)
}

pub fn put_media(records: &mut Records, name: &str, reference: Value) {
    records.0.insert(format!("{MEDIA}/{name}"), reference);
}

pub(crate) fn validate(records: &Records) -> Result<(), String> {
    let ids = sessions(records)?;
    let mut edits = 0;
    for id in &ids {
        let bundle = recording(records, *id)?.ok_or("a recording is absent")?;
        edits += bundle.history.nodes.len();
    }
    if records.of(EDIT).count() != edits {
        return Err("an edit belongs to no recording".into());
    }
    let used = used_media(records)?;
    match records.of(MEDIA).find(|(name, _)| !used.contains(*name)) {
        Some((name, _)) => Err(format!("no recording uses the audio {name}")),
        None => Ok(()),
    }
}

pub fn sessions(records: &Records) -> Result<Vec<SessionId>, String> {
    let ids = records.of(RECORDING).map(|(name, _)| {
        let header: Header = records.get(&format!("{RECORDING}/{name}"))?;
        Ok(header.session.id)
    });
    ids.collect()
}

fn used_media(records: &Records) -> Result<BTreeSet<String>, String> {
    let mut used = BTreeSet::new();
    for (name, _) in records.of(RECORDING) {
        let header: Header = records.get(&format!("{RECORDING}/{name}"))?;
        let phrases = header.session.phrases.values();
        used.extend(phrases.map(|phrase| media_name(phrase.media)));
    }
    Ok(used)
}

fn keep_used_media(records: &mut Records) -> Result<(), String> {
    let used = used_media(records)?;
    records.0.retain(|key, _| match key.split_once('/') {
        Some((MEDIA, name)) => used.contains(name),
        _ => true,
    });
    Ok(())
}

pub(crate) fn part(records: &Records) -> Records {
    let held = records.0.iter().filter(|(key, _)| holds(key));
    Records(held.map(|(k, v)| (k.clone(), v.clone())).collect())
}

pub(crate) fn merge(
    shared: &[Records],
    ours: &Records,
    theirs: &Records,
) -> Result<Records, String> {
    let shared: Vec<Records> = shared.iter().map(part).collect();
    let (ours, theirs) = (part(ours), part(theirs));
    let was = |side: &Records| match shared.as_slice() {
        [] => side.0.is_empty(),
        shared => shared.iter().all(|base| base == side),
    };
    if ours == theirs || was(&theirs) {
        return Ok(ours);
    }
    if was(&ours) {
        return Ok(theirs);
    }
    let (first, second) = match ours.canonical() <= theirs.canonical() {
        true => (ours, theirs),
        false => (theirs, ours),
    };
    let sides = [&first, &second];
    let known: Vec<TakeLinks> = shared.iter().map(links).collect::<Result<_, _>>()?;
    let [here, there] = [links(&first)?, links(&second)?];

    let mut dropped = BTreeSet::new();
    for base in &shared {
        dropped.extend(phrases(base)?);
    }
    let kept: Vec<BTreeSet<PhraseId>> = sides
        .iter()
        .map(|side| phrases(side))
        .collect::<Result<_, _>>()?;
    dropped.retain(|phrase| kept.iter().any(|side| !side.contains(phrase)));

    let mut bundles = Vec::new();
    for side in sides {
        for id in sessions(side)? {
            bundles.extend(recording(side, id)?);
        }
    }
    let chosen = [&here, &there]
        .into_iter()
        .map(|links| links.session)
        .find(|id| bundles.iter().any(|bundle| bundle.session.id == *id))
        .or_else(|| {
            let linked = sides.iter().any(|side| side.0.contains_key(LINKS));
            let ids = bundles.iter().map(|bundle| bundle.session.id);
            ids.min().filter(|_| !linked)
        });
    let mut merged = Records::default();
    let mut captured = BTreeMap::new();
    if let Some(chosen) = chosen {
        let at = bundles.iter().position(|b| b.session.id == chosen);
        let mut held = bundles.remove(at.ok_or("a recording is absent")?);
        for other in &bundles {
            follow(&mut held, other, &dropped)?;
        }
        for phrase in held.session.phrases.values() {
            captured.insert(phrase.id, phrase.captured_at_ms);
        }
        for (name, reference) in media(&second).chain(media(&first)) {
            let key = format!("{MEDIA}/{name}");
            let before = merged.0.get(&key).map(mere_records::keyed::canonical);
            if before.is_none_or(|before| mere_records::keyed::canonical(reference) < before) {
                merged.0.insert(key, reference.clone());
            }
        }
        put_recording(&mut merged, &held)?;
    }
    let links = together(&known, &here, &there, &captured, chosen);
    links.validate()?;
    if !links.is_empty() {
        merged.put(LINKS.into(), body(&links)?)?;
    }
    Ok(merged)
}

fn links(records: &Records) -> Result<TakeLinks, String> {
    match records.0.contains_key(LINKS) {
        true => records.get(LINKS),
        false => Ok(TakeLinks::default()),
    }
}

fn phrases(records: &Records) -> Result<BTreeSet<PhraseId>, String> {
    let mut phrases = BTreeSet::new();
    for (name, _) in records.of(RECORDING) {
        let header: Header = records.get(&format!("{RECORDING}/{name}"))?;
        phrases.extend(header.session.phrases.keys().copied());
    }
    Ok(phrases)
}

fn body(value: &impl Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

fn follow(
    held: &mut ProjectBundle,
    other: &ProjectBundle,
    dropped: &BTreeSet<PhraseId>,
) -> Result<(), String> {
    if held.audio_pack.is_none() {
        held.audio_pack.clone_from(&other.audio_pack);
    }
    let mut seen = BTreeSet::new();
    if held.history.root == other.history.root {
        held.history
            .integrate(&other.history)
            .map_err(|error| error.to_string())?;
        if line(&other.history, other.history.head).any(|node| node.id == held.history.head) {
            held.history.head = other.history.head;
            held.session = other.session.clone();
            return Ok(());
        }
        seen.extend(line(&held.history, held.history.head).map(|node| node.id));
    }
    let mut later: Vec<HistoryNode> = line(&other.history, other.history.head)
        .take_while(|node| !seen.contains(&node.id))
        .cloned()
        .collect();
    later.reverse();
    for node in later {
        let Some(edit) = moved(&node.edit, &held.session, &other.session, dropped) else {
            continue;
        };
        edit.apply(&mut held.session);
        let parent = held.history.head;
        let id = followed(node.id, parent);
        let node = HistoryNode {
            id,
            parent: Some(parent),
            edit,
            timestamp_ms: node.timestamp_ms,
        };
        held.history.nodes.insert(id, node);
        held.history.head = id;
    }
    Ok(())
}

fn line(history: &History, from: NodeId) -> impl Iterator<Item = &HistoryNode> {
    let parent = |node: &&HistoryNode| history.nodes.get(&node.parent?);
    std::iter::successors(history.nodes.get(&from), parent)
}

fn followed(node: NodeId, parent: NodeId) -> NodeId {
    let mut hash = blake3::Hasher::new_derive_key("music recording followed edit 2026-12-23");
    hash.update(node.0.as_bytes());
    hash.update(parent.0.as_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash.finalize().as_bytes()[..16]);
    NodeId(uuid::Builder::from_random_bytes(bytes).into_uuid())
}

fn moved(
    edit: &Edit,
    held: &Session,
    other: &Session,
    dropped: &BTreeSet<PhraseId>,
) -> Option<Edit> {
    let layer = |track, index: u16| {
        let phrase = other.track(track)?.layers.get(index as usize)?.phrase_id;
        let layers = &held.track(track)?.layers;
        let at = layers.iter().position(|layer| layer.phrase_id == phrase)?;
        Some((u16::try_from(at).ok()?, layers[at]))
    };
    let mut edit = edit.clone();
    let changed = match &mut edit {
        Edit::Genesis => false,
        Edit::SetBpm { from, to } => {
            *from = held.bpm;
            from != to
        },
        Edit::SetTimeSignature { from, to } => {
            *from = held.time_signature;
            from != to
        },
        Edit::SetBarsPerPhrase { from, to } => {
            *from = held.bars_per_phrase;
            from != to
        },
        Edit::SetMasterClock { from, to } => {
            *from = held.master_clock_enabled;
            from != to
        },
        Edit::SetCountInBars { from, to } => {
            *from = held.count_in_bars;
            from != to
        },
        Edit::AddTrack { track } => {
            let fresh = held.track(track.id).is_none();
            track.layers.retain(|l| !dropped.contains(&l.phrase_id));
            fresh
        },
        Edit::RenameTrack { track_id, from, to } => {
            from.clone_from(&held.track(*track_id)?.name);
            from != to
        },
        Edit::SetTrackColor { track_id, from, to } => {
            *from = held.track(*track_id)?.color;
            from != to
        },
        Edit::ArmTrack { track_id, from, to } => {
            *from = held.track(*track_id)?.armed;
            from != to
        },
        Edit::MuteTrack { track_id, from, to } => {
            *from = held.track(*track_id)?.muted;
            from != to
        },
        Edit::AppendLayer {
            track_id, phrase, ..
        } => {
            let track = held.track(*track_id)?;
            let there = track.layers.iter().any(|l| l.phrase_id == phrase.id);
            !there && !dropped.contains(&phrase.id)
        },
        Edit::SetLayerGain {
            track_id,
            layer_index,
            from,
            to,
        } => {
            let (at, was) = layer(*track_id, *layer_index)?;
            (*layer_index, *from) = (at, was.gain);
            from != to
        },
        Edit::SetLayerMute {
            track_id,
            layer_index,
            from,
            to,
        } => {
            let (at, was) = layer(*track_id, *layer_index)?;
            (*layer_index, *from) = (at, was.muted);
            from != to
        },
        Edit::SetTrackPlaybackMode { track_id, from, to } => {
            if let hocket_model::PlaybackMode::SelectOne { active } = to {
                *active = active.and_then(|index| Some(layer(*track_id, index)?.0));
            }
            *from = held.track(*track_id)?.playback_mode;
            from != to
        },
        Edit::SelectActiveLayer { track_id, from, to } => {
            if let Some(index) = *to {
                *to = Some(layer(*track_id, index)?.0);
            }
            *from = held.track(*track_id)?.playback_mode.active_layer();
            from != to
        },
    };
    changed.then_some(edit)
}

fn together(
    known: &[TakeLinks],
    here: &TakeLinks,
    there: &TakeLinks,
    captured: &BTreeMap<PhraseId, u64>,
    session: Option<SessionId>,
) -> TakeLinks {
    let latest = |a: PhraseId, b: PhraseId| {
        let at = |phrase| (captured.get(&phrase).copied(), phrase);
        at(a).max(at(b)).1
    };
    let choose = |was: &dyn Fn(Option<PhraseId>) -> bool, a, b| match (a, b) {
        _ if a == b || was(b) => a,
        _ if was(a) => b,
        (Some(a), Some(b)) => Some(latest(a, b)),
        _ => a.or(b),
    };
    let before = |same: &dyn Fn(&TakeLinks) -> bool| match known {
        [] => same(&TakeLinks::default()),
        known => known.iter().all(same),
    };
    let links: Vec<TakeLink> = union(known, here, there, |l| &l.links, |link| link.phrase);
    let guitar: Vec<GuitarTake> = union(known, here, there, |l| &l.guitar, |take| take.phrase);
    let cards = [here, there].into_iter().flat_map(|side| &side.active);
    let cards: BTreeSet<_> = cards.map(|active| active.id).collect();
    let active = cards.into_iter().filter_map(|id| {
        let was = |side| before(&|base| base.active_phrase(id) == side);
        let phrase = choose(&was, here.active_phrase(id), there.active_phrase(id))?;
        let linked = |link: &TakeLink| link.id == id && link.phrase == phrase;
        links
            .iter()
            .any(linked)
            .then_some(ActiveTake { id, phrase })
    });
    let active = active.collect();
    let was = |side| before(&|base| base.guitar_active == side);
    let guitar_active = choose(&was, here.guitar_active, there.guitar_active)
        .filter(|phrase| guitar.iter().any(|take| take.phrase == *phrase));
    TakeLinks {
        session: session.unwrap_or(here.session.max(there.session)),
        links,
        active,
        guitar,
        guitar_active,
        ..here.clone()
    }
}

fn union<T: Clone>(
    known: &[TakeLinks],
    here: &TakeLinks,
    there: &TakeLinks,
    list: impl Fn(&TakeLinks) -> &Vec<T>,
    phrase: impl Fn(&T) -> PhraseId,
) -> Vec<T> {
    let has = |side: &TakeLinks, wanted| list(side).iter().any(|entry| phrase(entry) == wanted);
    let mut kept: Vec<T> = Vec::new();
    for entry in list(here).iter().chain(list(there)) {
        let id = phrase(entry);
        let new = !kept.iter().any(|entry| phrase(entry) == id);
        let removed = known.iter().any(|base| has(base, id)) && !(has(here, id) && has(there, id));
        if new && !removed {
            kept.push(entry.clone());
        }
    }
    kept
}

#[cfg(test)]
mod tests;

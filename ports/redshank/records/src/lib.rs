#![forbid(unsafe_code)]

mod merge;
mod rules;

use std::collections::BTreeMap;

use mere::session::SessionGraph;
use mere_records::changes::check_all;
use mere_records::keyed::{Merging, Records, Vocabulary};
use redshank_model::{
    Annotation, DerivedPosition, FeedSubscription, ItemId, LibraryItem, ListenerSettings,
    ListeningSession, MediaSource, NoteBody, Progress, RedshankModel, RepresentationReceipt,
    SavedTranscript,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use merge::Listening;

pub const DOMAIN: &str = "listening";
pub const VOCABULARY: Vocabulary = Vocabulary {
    prefix: "mere://listening/redshank/",
    class: "https://mere.computer/ns/listening#ListeningRecord",
    body: "https://mere.computer/ns/listening#record",
};

const DEVICE_SETTINGS: [&str; 6] = [
    "auto_download",
    "auto_reclaim",
    "cache_budget_bytes",
    "feed_max_bytes",
    "playback_rate_percent",
    "volume_percent",
];

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    #[serde(default)]
    pub paths: BTreeMap<ItemId, String>,
    #[serde(default)]
    pub downloads: BTreeMap<ItemId, Download>,
    #[serde(default)]
    pub refreshes: BTreeMap<String, Refresh>,
    #[serde(default)]
    pub progress: BTreeMap<ItemId, Progress>,
    #[serde(default)]
    pub settings: Map<String, Value>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Download {
    pub path: String,
    pub origin_url: String,
    pub representation: RepresentationReceipt,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Refresh {
    pub at_ms: Option<u64>,
    pub diagnostics: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Of<T> {
    of: String,
    value: T,
}

pub fn split(model: &RedshankModel, held: &Records) -> Result<(Records, Device), String> {
    let mut records = Records::default();
    let mut device = Device::default();
    for (id, item) in &model.library {
        let mut item = item.clone();
        let source = match item.source().clone() {
            MediaSource::Local { path } => {
                let name = file_name(&path).to_owned();
                if name != path {
                    device.paths.insert(id.clone(), path);
                }
                MediaSource::Local { path: name }
            },
            MediaSource::Cached {
                path,
                origin_url,
                representation,
            } => {
                let download = Download {
                    path,
                    origin_url: origin_url.clone(),
                    representation: *representation,
                };
                device.downloads.insert(id.clone(), download);
                MediaSource::Enclosure { url: origin_url }
            },
            other => other,
        };
        item.replace_source(source);
        if matches!(item.source(), MediaSource::HostBlob { .. }) {
            let key = key("audio", &id.0);
            if let Some(reference) = held.0.get(&key) {
                records.0.insert(key, reference.clone());
            }
        }
        put(&mut records, "item", &id.0, &item)?;
    }
    for (url, subscription) in &model.subscriptions {
        let mut subscription = subscription.clone();
        let refresh = Refresh {
            at_ms: subscription.last_refreshed_ms.take(),
            diagnostics: std::mem::take(&mut subscription.diagnostics),
        };
        if refresh != Refresh::default() {
            device.refreshes.insert(url.clone(), refresh);
        }
        put(&mut records, "subscription", url, &subscription)?;
    }
    for (id, progress) in &model.progress {
        put(&mut records, "progress", &id.0, progress)?;
    }
    for id in &model.pinned {
        put(&mut records, "pin", &id.0, &true)?;
    }
    for (id, transcript) in &model.transcripts {
        put(&mut records, "transcript", &id.0, transcript)?;
    }
    for (id, note) in &model.annotations {
        put(&mut records, "note", &id.0, note)?;
        if let Some(voice) = voice(note) {
            let key = key("voice", voice);
            if let Some(reference) = held.0.get(&key) {
                records.0.insert(key, reference.clone());
            }
        }
    }
    for (id, position) in &model.derived_positions {
        put(&mut records, "alignment", &id.0, position)?;
    }
    for session in &model.listening_sessions {
        records.0.insert(session_key(session), value(session)?);
    }
    if !model.queue.is_empty() {
        records.0.insert("queue".into(), value(&model.queue)?);
    }
    if let Some(selected) = &model.selected_item {
        records.0.insert("selected".into(), value(selected)?);
    }
    for (name, setting) in object(&model.settings)? {
        if DEVICE_SETTINGS.contains(&name.as_str()) {
            device.settings.insert(name, setting);
        } else {
            records.0.insert(format!("settings/{name}"), setting);
        }
    }
    Ok((records, device))
}

pub fn join(records: &Records, device: &Device) -> Result<RedshankModel, String> {
    let mut model = RedshankModel::default();
    let mut settings = object(&ListenerSettings::default())?;
    for (key, body) in &records.0 {
        let kind = key.split_once('/').map_or(key.as_str(), |(kind, _)| kind);
        match kind {
            "item" => {
                let (id, mut item) = take::<LibraryItem>(key, body)?;
                if item.id().0 != id {
                    return Err(format!("{key} names another item"));
                }
                let id = ItemId(id);
                let source = match item.source() {
                    MediaSource::Local { .. } => device
                        .paths
                        .get(&id)
                        .map(|path| MediaSource::Local { path: path.clone() }),
                    MediaSource::Enclosure { url } => device
                        .downloads
                        .get(&id)
                        .filter(|held| held.origin_url == *url)
                        .map(|held| MediaSource::Cached {
                            path: held.path.clone(),
                            origin_url: url.clone(),
                            representation: Box::new(held.representation.clone()),
                        }),
                    MediaSource::HostBlob { .. } => None,
                    MediaSource::Cached { .. } => {
                        return Err(format!("{key} names one device's download"));
                    },
                };
                if let Some(source) = source {
                    item.replace_source(source);
                }
                model.library.insert(id, item);
            },
            "subscription" => {
                let (url, mut subscription) = take::<FeedSubscription>(key, body)?;
                if subscription.feed_url != url {
                    return Err(format!("{key} names another feed"));
                }
                if let Some(refresh) = device.refreshes.get(&url) {
                    subscription.last_refreshed_ms = refresh.at_ms;
                    subscription.diagnostics.clone_from(&refresh.diagnostics);
                }
                model.subscriptions.insert(url, subscription);
            },
            "progress" => {
                let (id, progress) = take::<Progress>(key, body)?;
                model.progress.insert(ItemId(id), progress);
            },
            "pin" => {
                let (id, true) = take::<bool>(key, body)? else {
                    return Err(format!("{key} is not a pin"));
                };
                model.pinned.insert(ItemId(id));
            },
            "transcript" => {
                let (id, transcript) = take::<SavedTranscript>(key, body)?;
                model.transcripts.insert(ItemId(id), transcript);
            },
            "note" => {
                let (id, note) = take::<Annotation>(key, body)?;
                if note.id.0 != id {
                    return Err(format!("{key} names another note"));
                }
                model.annotations.insert(note.id.clone(), note);
            },
            "alignment" => {
                let (id, position) = take::<DerivedPosition>(key, body)?;
                let id = redshank_model::AnnotationId(id);
                model.derived_positions.insert(id, position);
            },
            "listened" => {
                let session: ListeningSession = records.get(key)?;
                if *key != session_key(&session) {
                    return Err(format!("{key} names another session"));
                }
                model.listening_sessions.push(session);
            },
            "voice" | "audio" => {
                take::<Value>(key, body)?;
            },
            "settings" => {
                let name = key.trim_start_matches("settings/");
                if DEVICE_SETTINGS.contains(&name) || !settings.contains_key(name) {
                    return Err(format!("{key} is not a setting that follows the person"));
                }
                settings.insert(name.into(), body.clone());
            },
            "queue" if key == "queue" => model.queue = records.get(key)?,
            "selected" if key == "selected" => model.selected_item = Some(records.get(key)?),
            _ => return Err(format!("{key} is not a listening record")),
        }
    }
    for (id, held) in &device.progress {
        let shared = model.progress.get(id);
        let later = shared.is_none_or(|shared| shared.updated_at_ms < held.updated_at_ms);
        if later && model.library.contains_key(id) {
            model.progress.insert(id.clone(), held.clone());
        }
    }
    for (name, setting) in &device.settings {
        if DEVICE_SETTINGS.contains(&name.as_str()) {
            settings.insert(name.clone(), setting.clone());
        }
    }
    model.settings =
        serde_json::from_value(settings.into()).map_err(|error| format!("settings: {error}"))?;
    Ok(model)
}

pub fn only_progress(before: &Records, after: &Records) -> bool {
    let place = |key: &String| key.starts_with("progress/");
    let held = |(key, _): &(&String, &Value)| !place(key);
    before.0.keys().all(|key| after.0.contains_key(key))
        && before.0.iter().filter(held).eq(after.0.iter().filter(held))
}

pub fn unshared_progress(
    model: &RedshankModel,
    shown: &Records,
) -> Result<BTreeMap<ItemId, Progress>, String> {
    let mut unshared = BTreeMap::new();
    for (id, progress) in &model.progress {
        let mut one = Records::default();
        put(&mut one, "progress", &id.0, progress)?;
        if one
            .0
            .iter()
            .any(|(key, body)| shown.0.get(key) != Some(body))
        {
            unshared.insert(id.clone(), progress.clone());
        }
    }
    Ok(unshared)
}

/// Body-backed imports have a durable, content-verified source. Other
/// host blob identifiers may still belong to an external host.
pub const STORED_AUDIO: &str = "kept-audio:";

/// Look up the body in this library, independently of the device path.
///
/// # Errors
/// Requires a well-formed portable reference for this item.
pub fn audio(records: &Records, item: &ItemId) -> Result<Value, String> {
    let key = key("audio", &item.0);
    let body = records
        .0
        .get(&key)
        .ok_or("The host has not supplied portable audio.")?;
    Ok(take::<Value>(&key, body)?.1)
}

pub fn put_voice(records: &mut Records, blob_id: &str, reference: Value) -> Result<(), String> {
    put(records, "voice", blob_id, &reference)
}

pub fn voices(records: &Records) -> Result<Vec<(String, Option<Value>)>, String> {
    let mut voices = BTreeMap::new();
    for (key, body) in records.of("note") {
        let (_, note) = take::<Annotation>(&format!("note/{key}"), body)?;
        if let Some(blob_id) = voice(&note) {
            let held = key_of_voice(records, blob_id)?;
            voices.insert(blob_id.to_owned(), held);
        }
    }
    Ok(voices.into_iter().collect())
}

pub fn validate(records: &Records) -> Result<(), String> {
    check_all(&Listening, records)
}

/// Insert one independent recording and only its reviewed attachments.
/// Do not round-trip the existing library through device defaults.
///
/// # Errors
/// Rejects invalid attachments and collisions with existing records.
pub fn append_copy(
    records: &mut Records,
    item: &LibraryItem,
    audio: Option<Value>,
    transcript: Option<&SavedTranscript>,
    notes: &[(Annotation, Option<DerivedPosition>)],
) -> Result<(), String> {
    let mut model = join(records, &Device::default())?;
    let mut add = Records::default();
    let id = item.id();
    model
        .add_item(item.clone())
        .map_err(|error| format!("{error:?}"))?;
    put(&mut add, "item", &id.0, item)?;
    if let Some(body) = audio {
        put(&mut add, "audio", &id.0, &body)?;
    }
    if let Some(text) = transcript {
        put(&mut add, "transcript", &id.0, text)?;
    }
    for (note, position) in notes {
        if &note.target.item_id != id {
            return Err("A note belongs to a different recording.".into());
        }
        model
            .add_annotation(note.clone())
            .map_err(|error| format!("{error:?}"))?;
        put(&mut add, "note", &note.id.0, note)?;
        if let Some(position) = position {
            model
                .validate_derived_position(&note.id, position)
                .map_err(|error| format!("{error:?}"))?;
            put(&mut add, "alignment", &note.id.0, position)?;
        }
    }
    let mut candidate = records.clone();
    for (key, body) in add.0 {
        candidate.put(key, body)?;
    }
    validate(&candidate)?;
    *records = candidate;
    Ok(())
}

pub fn read<G: SessionGraph>(graph: &G) -> Result<Records, String> {
    VOCABULARY.read(graph)
}

pub fn write<G: SessionGraph>(graph: &mut G, wanted: &Records) -> Result<(), String> {
    Listening.validate(wanted)?;
    VOCABULARY.write(graph, wanted)
}

fn voice(note: &Annotation) -> Option<&str> {
    match &note.body {
        NoteBody::Audio { blob_id, .. } => Some(blob_id),
        NoteBody::Text { .. } => None,
    }
}

fn key_of_voice(records: &Records, blob_id: &str) -> Result<Option<Value>, String> {
    let key = key("voice", blob_id);
    let held = records.0.get(&key);
    held.map(|body| take(&key, body).map(|(_, reference)| reference))
        .transpose()
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn session_key(session: &ListeningSession) -> String {
    let (began, ended) = (session.started_at_ms, session.ended_at_ms);
    let (from, to) = (session.start_ms, session.stop_ms);
    let item = encoded(&session.item_id.0);
    format!("listened/{began:020}-{ended:020}-{from}-{to}-{item}")
}

fn key(kind: &str, id: &str) -> String {
    format!("{kind}/{}", encoded(id))
}

/// Focus by the exact subject used for the admitted library item.
pub fn item_node(id: &ItemId) -> String {
    let iri = format!("{}{}", VOCABULARY.prefix, key("item", &id.0));
    mere::model::ResourceNode::for_term(&iri).id().to_string()
}

fn encoded(id: &str) -> String {
    id.bytes().fold(String::new(), |mut text, byte| {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            text.push(char::from(byte));
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
        text
    })
}

fn put<T: Serialize>(records: &mut Records, kind: &str, id: &str, value: &T) -> Result<(), String> {
    let body = Of {
        of: id.to_owned(),
        value,
    };
    records.0.insert(key(kind, id), self::value(&body)?);
    Ok(())
}

fn take<T: DeserializeOwned>(at: &str, body: &Value) -> Result<(String, T), String> {
    let held: Of<T> =
        serde_json::from_value(body.clone()).map_err(|error| format!("{at}: {error}"))?;
    let kind = at.split_once('/').map_or(at, |(kind, _)| kind);
    if at != key(kind, &held.of) {
        return Err(format!("{at} names another record"));
    }
    Ok((held.of, held.value))
}

fn value<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

fn object<T: Serialize>(of: &T) -> Result<Map<String, Value>, String> {
    match value(of)? {
        Value::Object(map) => Ok(map),
        _ => Err("settings are not named".into()),
    }
}

#[cfg(test)]
mod tests;

use crate::{Practising, Records, recording};
use mere_records::changes::{ByRecord, Fault, Look, check_all};
use music_domain::capture::{LoopCaptureManifest, TakeLinks};
use music_domain::retained_sets::RetainedSets;
use music_domain::working_sets::WorkingSets;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use woodshedding::identity::{BarId, WorkingSetId};
use woodshedding::rehearsal::Set;

pub const ACTIVE: &str = "practice/active";
const SETTINGS: &str = "settings";
const PRACTICE: &str = "practice";
const WORKING: &str = "working-set";
const SAVED: &str = "saved-set";
pub const MEDIA: &str = "practice-media";

pub mod copies;

/// The keyed record actually used by put_ranked, not a title or a local index.
pub fn working_node(id: WorkingSetId) -> Option<String> {
    let value = serde_json::to_value(id).ok()?;
    let iri = format!("{}{WORKING}/{}", crate::VOCABULARY.prefix, value.as_str()?);
    Some(mere::model::ResourceNode::for_term(&iri).id().to_string())
}
const LISTS: [(&str, &str, &str); 3] = [
    ("practice_history", "events", "practice-event"),
    ("practice_history", "passages", "passage"),
    ("suggestions", "accepted", "suggestion"),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Practice {
    pub session: Map<String, Value>,
    pub settings: Map<String, Value>,
}

pub fn split(practice: Practice, held: &Records) -> Result<Records, String> {
    let Practice {
        mut session,
        settings,
    } = practice;
    let mut records = Records::default();
    for (key, body) in &held.0 {
        if recording::of_recording(key) {
            records.put(key.clone(), body.clone())?;
        }
    }
    for (list, field, kind) in LISTS {
        let Some(entries) = session.get_mut(list).and_then(|body| body.get_mut(field)) else {
            continue;
        };
        let entries = std::mem::take(array(entries, field)?);
        put_list(&mut records, held, kind, entries)?;
    }
    for (name, body) in settings {
        records.put(format!("{SETTINGS}/{name}"), body)?;
    }
    if session.is_empty() {
        return Ok(records);
    }
    let mut working = take_object(&mut session, "working_sets")?;
    let set = session
        .remove("set")
        .ok_or("the practice has no working Set")?;
    let active = working
        .remove("active_id")
        .ok_or("no working Set is active")?;
    let position = working
        .remove("active_position")
        .and_then(|position| position.as_u64())
        .unwrap_or(0) as usize;
    let mut sets = std::mem::take(array(
        working
            .get_mut("inactive")
            .ok_or("the working Sets are missing")?,
        "inactive",
    )?);
    let name = working.remove("active_name").unwrap_or_default();
    sets.insert(
        position.min(sets.len()),
        json!({ "id": active, "name": name, "set": set }),
    );
    put_ranked(&mut records, WORKING, sets)?;
    let mut saved = take_object(&mut session, "retained_sets")?;
    let entries = saved
        .get_mut("entries")
        .ok_or("the saved Sets are missing")?;
    put_ranked(
        &mut records,
        SAVED,
        std::mem::take(array(entries, "entries")?),
    )?;
    for root in phrase_hashes(&records) {
        for (name, body) in held.of(MEDIA) {
            if name.split('/').next() == Some(&root) {
                records.put(format!("{MEDIA}/{name}"), body.clone())?;
            }
        }
    }
    records.put(ACTIVE.into(), json!({ "working_set": active }))?;
    for (name, body) in session {
        records.put(format!("{PRACTICE}/{name}"), body)?;
    }
    Ok(records)
}

fn phrase_hashes(records: &Records) -> std::collections::BTreeSet<String> {
    [SAVED, WORKING]
        .into_iter()
        .flat_map(|kind| records.of(kind))
        .filter_map(|(_, v)| {
            v["entry"]["set"]["wav_phrase"]["wav_blake3"]
                .as_str()
                .map(str::to_owned)
        })
        .collect()
}

pub fn join(records: &Records) -> Result<Option<Practice>, String> {
    if records.0.is_empty() {
        return Ok(None);
    }
    let mut practice = Practice::default();
    for (key, body) in &records.0 {
        match key.split_once('/') {
            _ if recording::of_recording(key) => {},
            Some((MEDIA, _)) => {},
            Some((PRACTICE, _)) if key == ACTIVE => {},
            Some((PRACTICE, name)) => drop(practice.session.insert(name.into(), body.clone())),
            Some((SETTINGS, name)) => drop(practice.settings.insert(name.into(), body.clone())),
            Some((kind, _)) if kind == WORKING || kind == SAVED => {},
            Some((kind, _)) if LISTS.iter().any(|(_, _, list)| *list == kind) => {},
            _ => return Err(format!("unknown music record {key}")),
        }
    }
    for (list, field, kind) in LISTS {
        let entries = listed(records, kind)?;
        match practice.session.get_mut(list) {
            Some(Value::Object(body)) => drop(body.insert(field.into(), entries.into())),
            None if entries.is_empty() => {},
            _ => return Err(format!("{kind} records have no {list} record")),
        }
    }
    if records.0.keys().all(|key| key.starts_with("settings/")) {
        return Ok(Some(practice));
    }
    let active: Active = records.get(ACTIVE)?;
    let mut sets = ranked(records, WORKING)?;
    let position = sets
        .iter()
        .position(|entry| entry["id"] == active.working_set)
        .ok_or("the active working Set is absent")?;
    let mut chosen = sets.remove(position);
    practice.session.insert("set".into(), chosen["set"].take());
    practice.session.insert(
        "working_sets".into(),
        json!({
            "active_id": active.working_set,
            "active_name": chosen["name"].take(),
            "inactive": sets,
            "active_position": position,
        }),
    );
    practice.session.insert(
        "retained_sets".into(),
        json!({ "entries": ranked(records, SAVED)? }),
    );
    Ok(Some(practice))
}

fn known() -> impl Iterator<Item = &'static str> {
    let own = [SETTINGS, PRACTICE, WORKING, SAVED, MEDIA];
    own.into_iter().chain(recording::KINDS)
}

/// What was practised is a list that only grows, so each entry is judged by
/// itself. The rest is one body of work and is judged as one.
impl ByRecord for Practising {
    fn together<'k>(&self, key: &'k str) -> &'k str {
        match key.split_once('/') {
            Some((kind, _)) if known().any(|one| one == kind) => "",
            _ => key,
        }
    }

    fn check(
        &self,
        key: &str,
        _was: Option<&Value>,
        is: Option<&Value>,
        look: &Look<'_>,
    ) -> Result<(), Fault> {
        let kind = key.split('/').next().unwrap_or_default();
        if let Some((list, _, _)) = LISTS.iter().find(|(_, _, list)| *list == kind) {
            let Some(body) = is else {
                return Ok(());
            };
            serde_json::from_value::<Listed>(body.clone())
                .map_err(|error| format!("{key}: {error}"))?;
            return match look.one(&format!("{PRACTICE}/{list}"))? {
                Some(Value::Object(_)) => Ok(()),
                _ => Err(format!("{kind} records have no {list} record").into()),
            };
        }
        if is.is_some() && !known().any(|one| one == kind) {
            return Err(format!("unknown music record {key}").into());
        }
        let kinds: Vec<String> = known().map(|one| format!("{one}/")).collect();
        let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
        let rest = look.part([], &kinds)?;
        let lost = LISTS.iter().filter(|(list, _, _)| {
            let list = rest.0.get(&format!("{PRACTICE}/{list}"));
            !list.is_some_and(Value::is_object)
        });
        let lost: Vec<String> = lost.map(|(_, _, kind)| format!("{kind}/")).collect();
        let left = look.part([], &lost.iter().map(String::as_str).collect::<Vec<_>>())?;
        if let Some(left) = left.0.keys().next() {
            return Err(format!("{left} is in no list").into());
        }
        Ok(whole(&rest)?)
    }
}

pub fn validate(records: &Records) -> Result<(), String> {
    check_all(&Practising, records)
}

fn whole(records: &Records) -> Result<(), String> {
    recording::validate(records)?;
    let roots = phrase_hashes(records);
    for (name, _) in records.of(MEDIA) {
        let (root, part) = name.split_once('/').unwrap_or((name, name));
        let hash = |s: &str| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        if !hash(root)
            || !hash(part)
            || !roots.contains(root)
            || !records.0.contains_key(&format!("{MEDIA}/{root}"))
        {
            return Err("An audio part does not belong to a practice recording.".into());
        }
    }
    let session = join(records)?.unwrap_or_default().session;
    if session.is_empty() {
        return Ok(());
    }
    let working: WorkingSets = part(&session, "working_sets")?.ok_or("no working Sets")?;
    let set: Set = part(&session, "set")?.ok_or("no working Set")?;
    let retained: RetainedSets = part(&session, "retained_sets")?.unwrap_or_default();
    let song: Song = part(&session, "song")?.unwrap_or_default();
    let looper: Looper = part(&session, "looper")?.unwrap_or_default();
    let captures: LoopCaptureManifest = part(&session, "loop_captures")?.unwrap_or_default();
    let links: TakeLinks = part(&session, "recorder_links")?.unwrap_or_default();
    let pack = part::<Option<_>>(&session, "audio_pack")?.flatten();
    let looper_source = match looper.source {
        Some(Source::Set(id)) => Some(id),
        _ => None,
    };
    let candidate = music_domain::WoodshedCandidate {
        active: &set,
        working: &working,
        retained: &retained,
        looper_source,
        song_bars: song.bars.iter().map(|bar| bar.id).collect(),
        captures: &captures,
        take_links: &links,
        audio_pack: pack.as_ref(),
    };
    music_domain::validate_candidate(Some(&candidate), &[])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    order: u64,
    entry: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Active {
    working_set: Value,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Song {
    bars: Vec<Bar>,
}

#[derive(Deserialize)]
struct Bar {
    id: BarId,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Looper {
    source: Option<Source>,
}

#[derive(Deserialize)]
enum Source {
    SavedSong,
    Set(WorkingSetId),
}

fn part<T: DeserializeOwned>(body: &Map<String, Value>, name: &str) -> Result<Option<T>, String> {
    body.get(name)
        .map(|value| serde_json::from_value(value.clone()).map_err(|e| format!("{name}: {e}")))
        .transpose()
}

fn array<'a>(value: &'a mut Value, name: &str) -> Result<&'a mut Vec<Value>, String> {
    value
        .as_array_mut()
        .ok_or_else(|| format!("{name} is not a list"))
}

fn take_object(from: &mut Map<String, Value>, name: &str) -> Result<Map<String, Value>, String> {
    match from.remove(name) {
        Some(Value::Object(body)) => Ok(body),
        _ => Err(format!("{name} is missing")),
    }
}

fn put_ranked(records: &mut Records, kind: &str, entries: Vec<Value>) -> Result<(), String> {
    for (rank, entry) in entries.into_iter().enumerate() {
        let id = entry["id"].as_str().ok_or("a Set has no identity")?;
        records.put(
            format!("{kind}/{id}"),
            json!({ "rank": rank, "entry": entry }),
        )?;
    }
    Ok(())
}

fn ranked(records: &Records, kind: &str) -> Result<Vec<Value>, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Ranked {
        rank: u64,
        entry: Value,
    }
    let mut entries = Vec::new();
    for (id, _) in records.of(kind) {
        let Ranked { rank, entry } = records.get(&format!("{kind}/{id}"))?;
        if entry["id"].as_str() != Some(id) {
            return Err(format!("a {kind} record differs from its address"));
        }
        entries.push((rank, id.to_owned(), entry));
    }
    entries.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(entries.into_iter().map(|(_, _, entry)| entry).collect())
}

fn put_list(
    records: &mut Records,
    held: &Records,
    kind: &str,
    entries: Vec<Value>,
) -> Result<(), String> {
    for (order, entry) in entries.into_iter().enumerate() {
        let id = (0..)
            .map(|copy| digest(&entry, copy))
            .find(|id| !records.0.contains_key(&format!("{kind}/{id}")))
            .expect("a copy number is free");
        let key = format!("{kind}/{id}");
        let body = match held.0.get(&key) {
            Some(held) => held.clone(),
            None => json!({ "order": order, "entry": entry }),
        };
        records.put(key, body)?;
    }
    Ok(())
}

fn listed(records: &Records, kind: &str) -> Result<Vec<Value>, String> {
    let mut entries = Vec::new();
    for (id, _) in records.of(kind) {
        let Listed { order, entry } = records.get(&format!("{kind}/{id}"))?;
        let at = entry["at_ms"].as_u64().or(entry["accepted_at_ms"].as_u64());
        entries.push((at, order, id.to_owned(), entry));
    }
    entries.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    Ok(entries.into_iter().map(|(_, _, _, entry)| entry).collect())
}

fn digest(entry: &Value, copy: u64) -> String {
    let mut hash = blake3::Hasher::new_derive_key("woodshed music record 2026-12-22");
    hash.update(&copy.to_le_bytes());
    hash.update(mere_records::keyed::canonical(entry).as_bytes());
    hash.finalize().to_hex()[..32].to_owned()
}

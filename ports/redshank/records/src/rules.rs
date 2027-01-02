use std::collections::BTreeSet;

use mere_records::changes::{ByRecord, Fault, Look};
use mere_records::keyed::Records;
use redshank_model::{Annotation, MAX_LISTENING_SESSIONS};
use serde_json::Value;

use crate::{Device, Listening, join, key, take, voice};

impl ByRecord for Listening {
    fn together<'k>(&self, key: &'k str) -> &'k str {
        if key.starts_with("settings/") {
            "settings/"
        } else {
            key
        }
    }

    fn check(
        &self,
        at: &str,
        was: Option<&Value>,
        is: Option<&Value>,
        look: &Look<'_>,
    ) -> Result<(), Fault> {
        let (kind, id) = at.split_once('/').unwrap_or((at, ""));
        if kind == "settings" {
            let settings = join(&look.part([at], &["settings/"])?, &Device::default())?.settings;
            let valid = settings.validate_alignment_settings();
            return valid.map_err(|error| format!("{error:?}").into());
        }
        if kind == "note" {
            unused_voice(at, was, is, look)?;
        }
        if matches!(kind, "item" | "audio") {
            let key = format!("item/{id}");
            let item = look
                .one(&key)?
                .map(|body| take::<redshank_model::LibraryItem>(&key, body))
                .transpose()?;
            let stored = item.is_some_and(|(_, item)|
                matches!(item.source(), redshank_model::MediaSource::HostBlob { id } if id.starts_with(crate::STORED_AUDIO))
            );
            if stored != look.one(&format!("audio/{id}"))?.is_some() {
                return Err("Keep the portable recording and its verified audio together".into());
            }
        }
        let Some(body) = is else {
            return match kind {
                "item" => still_named(id, look),
                "note" if look.one(&format!("alignment/{id}"))?.is_some() => {
                    Err(format!("an alignment has no note {id}").into())
                },
                _ => Ok(()),
            };
        };
        let one = Records([(at.to_owned(), body.clone())].into());
        let model = join(&one, &Device::default())?;
        if model.queue.iter().collect::<BTreeSet<_>>().len() != model.queue.len() {
            return Err("the queue lists one recording twice".into());
        }
        let named = (model.queue.iter())
            .chain(&model.selected_item)
            .chain(model.progress.keys())
            .chain(model.pinned.iter())
            .chain(model.transcripts.keys())
            .chain(model.annotations.values().map(|note| &note.target.item_id));
        let named: Vec<String> = named.map(|item| key("item", &item.0)).collect();
        let held = look.part(named.iter().map(String::as_str), &[])?;
        if let Some(gone) = named.iter().find(|key| !held.0.contains_key(*key)) {
            return Err(format!("the library has no {gone}").into());
        }
        match kind {
            "alignment" if look.one(&format!("note/{id}"))?.is_none() => {
                Err(format!("an alignment has no note {id}").into())
            },
            "listened" if was.is_none() => {
                let sessions = look.under("listened/")?.take(MAX_LISTENING_SESSIONS + 1);
                match sessions.count() > MAX_LISTENING_SESSIONS {
                    true => Err("there are too many listening sessions".into()),
                    false => Ok(()),
                }
            },
            "voice" => used(at, look),
            _ => Ok(()),
        }
    }
}

fn spoken(at: &str, note: Option<&Value>) -> Result<Option<String>, String> {
    let Some(note) = note else { return Ok(None) };
    let (_, note) = take::<Annotation>(at, note)?;
    Ok(voice(&note).map(|blob_id| key("voice", blob_id)))
}

fn unused_voice(
    at: &str,
    was: Option<&Value>,
    is: Option<&Value>,
    look: &Look<'_>,
) -> Result<(), Fault> {
    let Some(was) = spoken(at, was)? else {
        return Ok(());
    };
    if spoken(at, is)?.as_ref() != Some(&was) && look.one(&was)?.is_some() {
        return used(&was, look);
    }
    Ok(())
}

fn used(voice: &str, look: &Look<'_>) -> Result<(), Fault> {
    for (at, note) in look.under("note/")? {
        if spoken(at, Some(note))?.as_deref() == Some(voice) {
            return Ok(());
        }
    }
    Err(format!("{voice} belongs to no note").into())
}

/// Nothing may name an item that went.
fn still_named(id: &str, look: &Look<'_>) -> Result<(), Fault> {
    let alone = ["progress", "pin", "transcript"].map(|kind| format!("{kind}/{id}"));
    let keys = alone.iter().map(String::as_str);
    let held = look.part(keys.chain(["queue", "selected"]), &["note/"])?;
    let model = join(&held, &Device::default())?;
    let named = (model.queue.iter())
        .chain(&model.selected_item)
        .chain(model.progress.keys())
        .chain(model.pinned.iter())
        .chain(model.transcripts.keys())
        .chain(model.annotations.values().map(|note| &note.target.item_id));
    let gone = key("item", "") + id;
    match named.into_iter().any(|item| key("item", &item.0) == gone) {
        true => Err(format!("the library has no {gone}").into()),
        false => Ok(()),
    }
}

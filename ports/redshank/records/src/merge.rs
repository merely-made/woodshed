use std::collections::BTreeSet;

use mere_records::changes::ByRecord;
use mere_records::keyed::{Merging, Records, Sides};
use redshank_model::MAX_LISTENING_SESSIONS;
use serde_json::Value;

use crate::{Annotation, encoded, key, take, validate, voice};

#[derive(Clone, Copy, Debug, Default)]
pub struct Listening;

impl Merging for Listening {
    fn validate(&self, records: &Records) -> Result<(), String> {
        validate(records)
    }

    fn by_record(&self) -> Option<&dyn ByRecord> {
        Some(self)
    }

    fn both_changed(&self, key: &str, sides: Sides<'_>) -> Option<Option<Value>> {
        let removed = sides.ours.is_none() || sides.theirs.is_none();
        match key.split('/').next()? {
            "item" | "subscription" if removed => Some(None),
            "item" | "subscription" | "alignment" | "voice" | "audio" | "selected" => {
                Some(sides.latest(|_| None))
            },
            "progress" => Some(sides.latest(|body| body["value"]["updated_at_ms"].as_u64())),
            "transcript" => Some(sides.latest(|body| body["value"]["retrieved_at_ms"].as_u64())),
            "queue" => {
                let queue = sides.list();
                Some((!queue.is_empty()).then(|| queue.into()))
            },
            _ => None,
        }
    }

    fn complete(&self, merged: &mut Records) {
        let items: BTreeSet<String> = merged.of("item").map(|(id, _)| id.to_owned()).collect();
        let notes: BTreeSet<String> = merged.of("note").map(|(id, _)| id.to_owned()).collect();
        let voices: BTreeSet<String> = merged
            .of("note")
            .filter_map(|(id, body)| take::<Annotation>(&format!("note/{id}"), body).ok())
            .filter_map(|(_, note)| voice(&note).map(|blob_id| key("voice", blob_id)))
            .collect();
        let listed = |id: &Value| {
            id.as_str()
                .is_some_and(|id| items.contains(encoded(id).as_str()))
        };
        merged.0.retain(|key, body| match key.split_once('/') {
            Some(("progress" | "pin" | "transcript" | "audio", id)) => items.contains(id),
            Some(("alignment", id)) => notes.contains(id),
            Some(("voice", _)) => voices.contains(key),
            None if key == "selected" => listed(body),
            None if key == "queue" => {
                if let Some(queue) = body.as_array_mut() {
                    queue.retain(listed);
                }
                body.as_array().is_none_or(|queue| !queue.is_empty())
            },
            _ => true,
        });
        let sessions = merged.0.keys().filter(|key| key.starts_with("listened/"));
        let sessions: Vec<String> = sessions.cloned().collect();
        let extra = sessions.len().saturating_sub(MAX_LISTENING_SESSIONS);
        for key in &sessions[..extra] {
            merged.0.remove(key);
        }
    }
}

use hocket_model::{ProjectBundle, SessionId};
use mere_records::keyed::{Merging, Records, Sides, Vocabulary};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::recording;

pub const PREFIX: &str = "mere://music/hocket/";
pub const VOCABULARY: Vocabulary = Vocabulary {
    prefix: PREFIX,
    class: "https://mere.computer/ns/music#RecorderRecord",
    body: "https://mere.computer/ns/music#recorderRecord",
};
const TITLE: &str = "title";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Title {
    pub name: String,
    pub named_at_ms: u64,
}

#[derive(Clone, Debug)]
pub struct Project {
    pub title: Title,
    pub bundle: ProjectBundle,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Recording;

impl Merging for Recording {
    fn validate(&self, records: &Records) -> Result<(), String> {
        validate(records)
    }

    fn both_changed(&self, key: &str, sides: Sides<'_>) -> Option<Option<Value>> {
        let named = |title: &Value| title.get("named_at_ms").and_then(Value::as_u64);
        (key == TITLE).then(|| sides.latest(named))
    }

    fn is_grouped(&self, key: &str) -> bool {
        recording::of_recording(key)
    }

    fn merge_group(
        &self,
        shared: &[Records],
        ours: &Records,
        theirs: &Records,
    ) -> Result<Records, String> {
        recording::merge(shared, ours, theirs)
    }
}

pub fn id(records: &Records) -> Option<SessionId> {
    recording::sessions(records).ok()?.first().copied()
}

pub fn project(records: &Records) -> Result<Option<Project>, String> {
    let Some(id) = recording::sessions(records)?.first().copied() else {
        return Ok(None);
    };
    let bundle = recording::recording(records, id)?.ok_or("a recording is absent")?;
    let title = records.get(TITLE)?;
    Ok(Some(Project { title, bundle }))
}

pub fn put_project(records: &mut Records, project: &Project) -> Result<(), String> {
    if id(records).is_some_and(|held| held != project.bundle.session.id) {
        return Err("another project is kept here".into());
    }
    recording::put_recording(records, &project.bundle)?;
    let title = serde_json::to_value(&project.title).map_err(|error| error.to_string())?;
    records.0.insert(TITLE.into(), title);
    Ok(())
}

pub fn validate(records: &Records) -> Result<(), String> {
    recording::validate(records)?;
    let mut keys = records.0.keys();
    if let Some(key) = keys.find(|key| *key != TITLE && !recording::of_recording(key)) {
        return Err(format!("{key} does not belong to a recorder project"));
    }
    match (
        recording::sessions(records)?.len(),
        records.0.contains_key(TITLE),
    ) {
        (0, false) => Ok(()),
        (1, true) => records.get::<Title>(TITLE).map(|_| ()),
        _ => Err("a recorder project holds one titled recording".into()),
    }
}

#[cfg(test)]
mod tests;

use domain_store::RecordMere;
use hocket_model::{ProjectBundle, SessionId};
use hocket_project::project_store::MANIFEST_KEY;
use muniment::Backend;
use muniment::backend::WriteOp;
use music_records::Records;
use music_records::recording::{self, media, media_name, put_media, put_recording};
use serde_json::Value;

use crate::hosted_recorder::session_prefix;

const ROOT: &str = "hocket/";

pub enum TakeKey {
    Manifest(SessionId),
    Media(String),
}

impl TakeKey {
    pub fn parse(key: &str) -> Option<Self> {
        let (session, name) = key.strip_prefix(ROOT)?.split_once('/')?;
        if name == MANIFEST_KEY {
            return serde_json::from_value(session.into())
                .ok()
                .map(Self::Manifest);
        }
        let name = name.strip_prefix("media/")?.strip_suffix(".wv")?;
        Some(Self::Media(name.into()))
    }
}

pub fn manifest(records: &Records, session: SessionId) -> Result<Option<Vec<u8>>, String> {
    let bundle = recording::recording(records, session)?;
    let bytes = bundle.map(|bundle| bundle.to_bytes());
    bytes.transpose().map_err(|error| error.to_string())
}

pub async fn body(device: &impl Backend, name: &str) -> Result<Option<Vec<u8>>, String> {
    let keys = device.list(ROOT).await.map_err(err)?;
    let end = format!("/media/{name}.wv");
    match keys.into_iter().find(|key| key.ends_with(&end)) {
        Some(key) => device.get(&key).await.map_err(err),
        None => Ok(None),
    }
}

#[derive(Default)]
pub struct Recordings {
    kept: Vec<ProjectBundle>,
    removed: Vec<SessionId>,
}

impl Recordings {
    pub fn take(&mut self, op: &WriteOp) -> Result<bool, String> {
        match op {
            WriteOp::Put { key, value } => match TakeKey::parse(key) {
                Some(TakeKey::Manifest(_)) => {
                    let bundle = ProjectBundle::from_bytes(value);
                    self.kept.push(bundle.map_err(|error| error.to_string())?);
                },
                _ => return Ok(false),
            },
            WriteOp::Delete { key } => match TakeKey::parse(key) {
                Some(TakeKey::Manifest(session)) => {
                    self.removed.push(session);
                    return Ok(false);
                },
                _ => return Ok(false),
            },
        }
        Ok(true)
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty() && self.removed.is_empty()
    }

    pub fn put(
        &self,
        records: &mut Records,
        device: &impl Backend,
        mere: &impl RecordMere,
    ) -> Result<(), String> {
        for session in &self.removed {
            recording::remove_recording(records, *session)?;
        }
        for bundle in &self.kept {
            for phrase in bundle.session.phrases.values() {
                let name = media_name(phrase.media);
                if media(records).any(|(held, _)| held == name) {
                    continue;
                }
                if let Some(bytes) = pollster::block_on(body(device, &name))? {
                    put_media(records, &name, mere.store(bytes)?);
                }
            }
            put_recording(records, bundle)?;
        }
        Ok(())
    }
}

pub struct Missing {
    pub folder: String,
    pub names: Vec<(String, Value)>,
}

pub fn missing(records: &Records, device: &impl Backend) -> Result<Missing, String> {
    let sessions = recording::sessions(records)?;
    let folder = sessions.first().map(|session| session_prefix(*session));
    let mut names = Vec::new();
    if folder.is_some() {
        for (name, reference) in media(records) {
            if pollster::block_on(body(device, name))?.is_none() {
                names.push((name.to_owned(), reference.clone()));
            }
        }
    }
    Ok(Missing {
        folder: folder.unwrap_or_default(),
        names,
    })
}

pub fn keep(device: &impl Backend, folder: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    let key = format!("{folder}media/{name}.wv");
    pollster::block_on(device.put(&key, bytes)).map_err(err)
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

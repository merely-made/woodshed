use super::partition;
use crate::history::PracticeHistory;
use music_records::{Practice, Records, join, split};
use serde_json::{Map, Value};

const HISTORY: &str = "practice_history";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    Session,
    Settings,
}

impl Slot {
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            super::SESSION_SLOT => Some(Self::Session),
            super::SETTINGS_SLOT => Some(Self::Settings),
            _ => None,
        }
    }
}

pub struct Saved {
    pub records: Records,
    pub device: Value,
}

pub fn save(held: &Records, slot: Slot, checkpoint: &str) -> Result<Saved, String> {
    let (mut authored, device) = partition::halves(slot, checkpoint)?;
    if let Some(history) = authored.get_mut(HISTORY) {
        let kept: PracticeHistory = serde_json::from_value(history.take()).map_err(err)?;
        *history = kept.listed().map_err(err)?;
    }
    let Value::Object(authored) = authored else {
        return Err("That practice is not a local checkpoint.".into());
    };
    let mut practice = join(held)?.unwrap_or_default();
    *part(&mut practice, slot) = authored;
    Ok(Saved {
        records: split(practice, held)?,
        device,
    })
}

pub fn load(held: &Records, slot: Slot, device: Option<Value>) -> Result<Option<String>, String> {
    let mut practice = join(held)?.unwrap_or_default();
    let authored = std::mem::take(part(&mut practice, slot));
    if authored.is_empty() {
        return Ok(None);
    }
    partition::whole(slot, authored.into(), device).map(Some)
}

fn part(practice: &mut Practice, slot: Slot) -> &mut Map<String, Value> {
    match slot {
        Slot::Session => &mut practice.session,
        Slot::Settings => &mut practice.settings,
    }
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests;

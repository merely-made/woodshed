use std::sync::Mutex;

use async_trait::async_trait;
use muniment::backend::WriteOp;
use muniment::{Backend, StoreError};
use music_records::{Conflict, Records, merge};
use woodshed_core::storage::records::{Slot, load, save};

pub type Change = Box<dyn Fn(&[Records]) -> Result<Records, String> + Send>;

pub trait PracticeMere: Send + Sync {
    fn heads(&self) -> Result<Vec<Records>, String>;
    fn update(&self, change: Change) -> Result<(), String>;
}

pub struct PracticeBackend<D, M> {
    device: D,
    mere: M,
    shown: Mutex<Records>,
}

impl<D: Backend + Sync, M: PracticeMere> PracticeBackend<D, M> {
    pub fn open(device: D, mere: M) -> Result<Self, String> {
        let shown = one(&Records::default(), &mere.heads()?)?;
        Ok(Self {
            device,
            mere,
            shown: Mutex::new(shown),
        })
    }

    fn shown(&self) -> std::sync::MutexGuard<'_, Records> {
        self.shown.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn save(&self, slot: Slot, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let mut shown = self.shown();
        let saved = save(&shown, slot, text)?;
        let device = serde_json::to_vec(&saved.device).map_err(|error| error.to_string())?;
        if saved.records != *shown {
            let (base, ours) = (shown.clone(), saved.records.clone());
            self.mere.update(Box::new(move |heads| {
                merge(&base, &ours, &one(&base, heads)?).map_err(told)
            }))?;
            *shown = saved.records;
        }
        Ok(device)
    }
}

fn one(base: &Records, heads: &[Records]) -> Result<Records, String> {
    let Some((first, rest)) = heads.split_first() else {
        return Ok(base.clone());
    };
    rest.iter()
        .try_fold(first.clone(), |held, head| merge(base, &held, head))
        .map_err(told)
}

fn told(conflict: Conflict) -> String {
    match conflict {
        Conflict::Records(keys) => format!(
            "another device changed the same part of this practice ({})",
            keys.into_iter().collect::<Vec<_>>().join(", ")
        ),
        Conflict::Together(reason) => {
            format!("changes from another device do not fit this practice: {reason}")
        },
    }
}

fn failed(reason: String) -> StoreError {
    StoreError::Backend(reason)
}

#[async_trait]
impl<D: Backend + Send + Sync, M: PracticeMere> Backend for PracticeBackend<D, M> {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let device = self.device.get(key).await?;
        let Some(slot) = Slot::from_key(key) else {
            return Ok(device);
        };
        let device = device
            .map(|bytes| serde_json::from_slice(&bytes))
            .transpose()
            .map_err(|error| failed(error.to_string()))?;
        let text = load(&self.shown(), slot, device).map_err(failed)?;
        Ok(text.map(String::into_bytes))
    }

    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.apply(&[WriteOp::Put {
            key: key.into(),
            value: bytes.into(),
        }])
        .await
    }

    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.apply(&[WriteOp::Delete { key: key.into() }]).await
    }

    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.device.list(prefix).await
    }

    async fn scan(&self, start: &str, end: &str) -> Result<Vec<String>, StoreError> {
        self.device.scan(start, end).await
    }

    async fn apply(&self, ops: &[WriteOp]) -> Result<(), StoreError> {
        let (mut before, mut slots, mut after) = (Vec::new(), Vec::new(), Vec::new());
        for op in ops {
            match op {
                WriteOp::Put { key, value } => match Slot::from_key(key) {
                    Some(slot) => slots.push((slot, key, value)),
                    None => before.push(op.clone()),
                },
                WriteOp::Delete { key } if Slot::from_key(key).is_some() => {
                    return Err(failed("Saved practice is not deleted from here.".into()));
                },
                WriteOp::Delete { .. } => after.push(op.clone()),
            }
        }
        self.device.apply(&before).await?;
        let mut halves = Vec::new();
        for (slot, key, value) in slots {
            let value = self.save(slot, value).map_err(failed)?;
            halves.push(WriteOp::Put {
                key: key.clone(),
                value,
            });
        }
        halves.append(&mut after);
        self.device.apply(&halves).await
    }
}

#[cfg(test)]
mod tests;

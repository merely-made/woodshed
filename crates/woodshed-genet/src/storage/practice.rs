use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use domain_store::{Fetches, Kept, OtherDevices, RecordMere, Reload, Side};
use muniment::backend::WriteOp;
use muniment::{Backend, StoreError};
use music_records::Practising;
use woodshed_core::storage::records::{Slot, load, save};

mod takes;
use takes::{Recordings, TakeKey};

use super::filesystem::MARK;

pub struct Practice<D, M> {
    device: D,
    kept: Kept<M, Practising>,
    fetches: Mutex<Fetches>,
    fetched: AtomicBool,
}

impl<D: Backend + Sync, M: RecordMere> Practice<D, M> {
    fn fetch(&self) -> Result<bool, String> {
        let missing = takes::missing(&self.kept.shown(), &self.device)?;
        let mut fetches = self
            .fetches
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let fetched = fetches.fetch(self.kept.mere(), missing.names, |name, bytes| {
            takes::keep(&self.device, &missing.folder, name, &bytes)
        })?;
        Ok(self.fetched.fetch_or(fetched, Ordering::AcqRel) || fetched)
    }

    fn reloading(
        &self,
        reload: Reload<'_>,
        take: impl FnOnce(Reload<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        let fetched = self.fetched.swap(false, Ordering::AcqRel);
        let mut reloaded = false;
        let taken = take(&mut || {
            reloaded = true;
            reload()
        });
        let shown = match taken {
            Ok(()) if fetched && !reloaded => reload(),
            taken => taken,
        };
        if fetched && shown.is_err() {
            self.fetched.store(true, Ordering::Release);
        }
        shown
    }

    fn save(&self, slots: &[(Slot, &[u8])], takes: &Recordings) -> Result<Vec<Vec<u8>>, String> {
        self.kept.save(|records| {
            let mut halves = Vec::new();
            takes.put(records, &self.device, self.kept.mere())?;
            for (slot, bytes) in slots {
                let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
                let saved = save(records, *slot, text)?;
                halves.push(serde_json::to_vec(&saved.device).map_err(|error| error.to_string())?);
                *records = saved.records;
            }
            Ok(halves)
        })
    }
}

impl<D: Backend + Send + Sync, M: RecordMere> OtherDevices for Practice<D, M> {
    fn difference(&self) -> Option<String> {
        self.kept.difference()
    }

    fn waiting(&self) -> Result<bool, String> {
        Ok(self.kept.waiting()? || self.fetch()?)
    }

    fn admit(&self, reload: Reload<'_>) -> Result<(), String> {
        self.reloading(reload, |reload| self.kept.admit(reload))
    }

    fn choose(&self, side: Side, reload: Reload<'_>) -> Result<(), String> {
        self.reloading(reload, |reload| self.kept.choose(side, reload))
    }
}

pub struct PracticeBackend<D, M>(Arc<Practice<D, M>>);

impl<D: Backend + Sync, M: RecordMere> PracticeBackend<D, M> {
    pub fn open(device: D, mere: M) -> Result<Self, String> {
        let mark = pollster::block_on(device.get(MARK)).map_err(|error| error.to_string())?;
        Ok(Self(Arc::new(Practice {
            device,
            kept: Kept::open(mere, Practising, mark.as_deref())?,
            fetches: Mutex::default(),
            fetched: AtomicBool::new(false),
        })))
    }

    pub fn practice(&self) -> Arc<Practice<D, M>> {
        self.0.clone()
    }
}

fn failed(reason: String) -> StoreError {
    StoreError::Backend(reason)
}

#[async_trait]
impl<D: Backend + Send + Sync, M: RecordMere> Backend for PracticeBackend<D, M> {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let device = self.0.device.get(key).await?;
        let Some(slot) = Slot::from_key(key) else {
            let shown = self.0.kept.shown();
            if let Some(hash) = key
                .strip_prefix("practice-wav/")
                .filter(|_| device.is_none())
            {
                if let Some((_, reference)) = shown
                    .of(music_records::practice::MEDIA)
                    .find(|(name, _)| name.rsplit('/').next() == Some(hash))
                {
                    return self
                        .0
                        .kept
                        .mere()
                        .body(reference.clone())
                        .map(Some)
                        .map_err(failed);
                }
            }
            let kept = match TakeKey::parse(key) {
                Some(TakeKey::Manifest(session)) => {
                    takes::manifest(&shown, session).map_err(failed)?
                },
                Some(TakeKey::Media(name)) if device.is_none() => {
                    takes::body(&self.0.device, &name).await.map_err(failed)?
                },
                _ => None,
            };
            return Ok(kept.or(device));
        };
        let device = device
            .map(|bytes| serde_json::from_slice(&bytes))
            .transpose()
            .map_err(|error| failed(error.to_string()))?;
        let text = load(&self.0.kept.shown(), slot, device).map_err(failed)?;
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
        self.0.device.list(prefix).await
    }

    async fn scan(&self, start: &str, end: &str) -> Result<Vec<String>, StoreError> {
        self.0.device.scan(start, end).await
    }

    async fn apply(&self, ops: &[WriteOp]) -> Result<(), StoreError> {
        let (mut before, mut slots, mut after) = (Vec::new(), Vec::new(), Vec::new());
        let (mut keys, mut takes) = (Vec::new(), Recordings::default());
        for op in ops {
            if takes.take(op).map_err(failed)? {
                continue;
            }
            match op {
                WriteOp::Put { key, value } => match Slot::from_key(key) {
                    Some(slot) => {
                        slots.push((slot, value.as_slice()));
                        keys.push(key);
                    },
                    None => before.push(op.clone()),
                },
                WriteOp::Delete { key } if Slot::from_key(key).is_some() => {
                    return Err(failed("Saved practice is not deleted from here.".into()));
                },
                WriteOp::Delete { .. } => after.push(op.clone()),
            }
        }
        self.0.device.apply(&before).await?;
        let mut halves = Vec::new();
        if !(slots.is_empty() && takes.is_empty()) {
            let saved = self.0.save(&slots, &takes).map_err(failed)?;
            for (key, value) in keys.into_iter().zip(saved) {
                halves.push(WriteOp::Put {
                    key: key.clone(),
                    value,
                });
            }
            halves.push(WriteOp::Put {
                key: MARK.into(),
                value: self.0.kept.mark(),
            });
        }
        halves.append(&mut after);
        self.0.device.apply(&halves).await
    }
}

#[cfg(test)]
mod tests;

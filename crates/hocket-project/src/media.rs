use std::collections::BTreeMap;
use std::sync::Arc;

use hocket_model::MediaRef;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaBuffer {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

pub trait MediaStore {
    fn put(&mut self, samples: &[f32], sample_rate: u32) -> MediaRef;

    fn get(&self, reference: &MediaRef) -> Option<&MediaBuffer>;

    fn len(&self) -> usize;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Default, Clone, Debug)]
pub struct InMemoryStore {
    // Sending a project snapshot to a worker must not copy PCM on the UI thread.
    // Edits detach the index while retaining immutable buffers shared by snapshots.
    buffers: Arc<BTreeMap<MediaRef, Arc<MediaBuffer>>>,
}

impl InMemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&MediaRef) -> bool) {
        Arc::make_mut(&mut self.buffers).retain(|reference, _| keep(reference));
    }

    pub fn iter(&self) -> impl Iterator<Item = (&MediaRef, &MediaBuffer)> {
        self.buffers
            .iter()
            .map(|(key, buffer)| (key, buffer.as_ref()))
    }

    pub fn total_frames(&self) -> usize {
        self.buffers
            .values()
            .map(|buffer| buffer.samples.len())
            .sum()
    }
}

impl MediaStore for InMemoryStore {
    fn put(&mut self, samples: &[f32], sample_rate: u32) -> MediaRef {
        let media_ref = hash_buffer(samples, sample_rate);
        Arc::make_mut(&mut self.buffers)
            .entry(media_ref)
            .or_insert_with(|| {
                Arc::new(MediaBuffer {
                    samples: samples.to_vec(),
                    sample_rate,
                })
            });
        media_ref
    }

    fn get(&self, reference: &MediaRef) -> Option<&MediaBuffer> {
        self.buffers.get(reference).map(Arc::as_ref)
    }

    fn len(&self) -> usize {
        self.buffers.len()
    }
}

pub fn hash_buffer(samples: &[f32], sample_rate: u32) -> MediaRef {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&sample_rate.to_le_bytes());
    for s in samples {
        hasher.update(&s.to_le_bytes());
    }
    let hash = hasher.finalize();
    MediaRef(*hash.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_snapshot_shares_sample_storage_and_survives_later_removal() {
        let mut live = InMemoryStore::new();
        let key = live.put(&[0.5; 128], 48_000);
        let snapshot = live.clone();
        assert!(std::ptr::eq(
            live.get(&key).unwrap(),
            snapshot.get(&key).unwrap()
        ));
        live.retain(|_| false);
        assert!(live.is_empty());
        assert_eq!(snapshot.get(&key).unwrap().samples, [0.5; 128]);
    }

    #[test]
    fn retain_keeps_only_accepted_buffers() {
        let mut store = InMemoryStore::new();
        let a = store.put(&[0.1, 0.2], 48_000);
        let b = store.put(&[0.3], 48_000);
        assert_eq!(store.total_frames(), 3);
        store.retain(|reference| *reference == b);
        assert!(store.get(&a).is_none());
        assert_eq!(store.iter().map(|(r, _)| *r).collect::<Vec<_>>(), vec![b]);
        assert_eq!(store.total_frames(), 1);
    }

    #[test]
    fn put_returns_stable_ref_for_same_bytes() {
        let mut store = InMemoryStore::new();
        let r1 = store.put(&[0.1, 0.2, 0.3], 48_000);
        let r2 = store.put(&[0.1, 0.2, 0.3], 48_000);
        assert_eq!(r1, r2);
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn put_different_bytes_yields_different_refs() {
        let mut store = InMemoryStore::new();
        let r1 = store.put(&[0.1, 0.2, 0.3], 48_000);
        let r2 = store.put(&[0.1, 0.2, 0.4], 48_000);
        assert_ne!(r1, r2);
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn put_same_samples_different_rate_yields_different_ref() {
        let mut store = InMemoryStore::new();
        let r1 = store.put(&[0.1, 0.2, 0.3], 44_100);
        let r2 = store.put(&[0.1, 0.2, 0.3], 48_000);
        assert_ne!(r1, r2);
    }

    #[test]
    fn get_round_trips_buffer() {
        let mut store = InMemoryStore::new();
        let r = store.put(&[0.5, -0.5, 0.25], 48_000);
        let buf = store.get(&r).unwrap();
        assert_eq!(buf.samples, vec![0.5, -0.5, 0.25]);
        assert_eq!(buf.sample_rate, 48_000);
    }

    #[test]
    fn hash_buffer_matches_put_ref() {
        let mut store = InMemoryStore::new();
        let samples = vec![0.1_f32, 0.2, 0.3];
        let direct = hash_buffer(&samples, 48_000);
        let via_put = store.put(&samples, 48_000);
        assert_eq!(direct, via_put);
    }
}

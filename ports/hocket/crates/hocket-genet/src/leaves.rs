use crate::state::AppState;
use hocket_views::{RecorderLeaves, RecorderMount};
use sprigging::LeafRegistry;

pub const STANDALONE_MOUNT: RecorderMount = RecorderMount::new(1);

pub struct WaveformCache(RecorderLeaves);

impl Default for WaveformCache {
    fn default() -> Self {
        Self::new()
    }
}

impl WaveformCache {
    pub fn new() -> Self {
        Self(RecorderLeaves::new(STANDALONE_MOUNT))
    }
}

pub fn reconcile(registry: &mut LeafRegistry<u64>, cache: &mut WaveformCache, state: &AppState) {
    cache.0.reconcile(registry, &state.app.recorder);
}

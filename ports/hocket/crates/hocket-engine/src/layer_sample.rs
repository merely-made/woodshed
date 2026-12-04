// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

//! A mono sampler resource whose loop can start at a retiring layer's position.
//! Resolve the offset on the first audio read: the device may still render the
//! old graph after the owner queues its replacement.

use crate::layer_clock::LayerClock;
use firewheel::core::sample_resource::{SampleResource, SampleResourceInfo};
use std::num::NonZeroUsize;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

/// Actual output-clock start and starting PCM frame of one particular playback.
pub(super) struct LayerCursor {
    first_block: AtomicI64,
    offset: AtomicUsize,
    rate: u32,
    frames: usize,
}

impl LayerCursor {
    fn at_rate(&self, now: i64, device_rate: u32, target_rate: u32) -> u128 {
        let start = self.first_block.load(Ordering::Acquire);
        if start == i64::MIN || self.frames == 0 {
            return 0;
        }
        // Keep fractions through the source wrap, and round only once, to the
        // nearest frame of the destination PCM.
        let elapsed = now.saturating_sub(start).max(0) as u128;
        let device = u128::from(device_rate);
        let source = u128::from(self.rate);
        let offset = self.offset.load(Ordering::Relaxed) as u128;
        let position = (offset * device + elapsed * source) % (self.frames as u128 * device);
        let denominator = device * source;
        (position * u128::from(target_rate) + denominator / 2) / denominator
    }
}

pub(super) struct LayerSample {
    pcm: Vec<f32>,
    cursor: Arc<LayerCursor>,
    source: Option<Arc<LayerCursor>>,
    clock: LayerClock,
    device_rate: u32,
}

impl LayerSample {
    pub(super) fn new(
        pcm: Vec<f32>,
        rate: u32,
        source: Option<Arc<LayerCursor>>,
        clock: LayerClock,
        device_rate: u32,
    ) -> Self {
        let cursor = Arc::new(LayerCursor {
            first_block: AtomicI64::new(i64::MIN),
            offset: AtomicUsize::new(0),
            rate: rate.max(1),
            frames: pcm.len(),
        });
        Self {
            pcm,
            cursor,
            source,
            clock,
            device_rate,
        }
    }

    pub(super) fn cursor(&self) -> Arc<LayerCursor> {
        self.cursor.clone()
    }

    fn offset(&self) -> usize {
        if self.cursor.first_block.load(Ordering::Relaxed) != i64::MIN {
            return self.cursor.offset.load(Ordering::Relaxed);
        }
        // Only this node's render processor reads this resource. Publish the
        // start after the offset so a later handoff can follow this stem too.
        let now = self.clock.frame();
        let offset = self.source.as_ref().map_or(0, |s| {
            (s.at_rate(now, self.device_rate, self.cursor.rate) % self.pcm.len() as u128) as usize
        });
        self.cursor.offset.store(offset, Ordering::Relaxed);
        self.cursor.first_block.store(now, Ordering::Release);
        offset
    }
}

impl SampleResourceInfo for LayerSample {
    fn num_channels(&self) -> NonZeroUsize {
        NonZeroUsize::MIN
    }

    fn len_frames(&self) -> u64 {
        self.pcm.len() as u64
    }
}

impl SampleResource for LayerSample {
    fn fill_buffers(&self, buffers: &mut [&mut [f32]], range: Range<usize>, start: u64) -> usize {
        let len = self.pcm.len();
        let start = usize::try_from(start).unwrap_or(usize::MAX);
        let count = range.len().min(len.saturating_sub(start));
        if count == 0 || buffers.is_empty() {
            return 0;
        }
        let mut pos = self.offset() + start;
        if pos >= len {
            pos -= len;
        }
        let output = &mut buffers[0][range.start..range.start + count];
        let first = count.min(len - pos);
        output[..first].copy_from_slice(&self.pcm[pos..pos + first]);
        output[first..].copy_from_slice(&self.pcm[..count - first]);
        count
    }
}

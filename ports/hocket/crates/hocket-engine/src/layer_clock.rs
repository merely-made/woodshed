// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

//! Give a layer's sample resource the timestamp of the block Firewheel asks it
//! to render. The sampler's PCM read cursor can run ahead for interpolation.

use firewheel::{
    StreamInfo,
    event::ProcEvents,
    node::{
        AudioNode, AudioNodeInfo, AudioNodeProcessor, ConstructProcessorContext, NodeError,
        ProcBuffers, ProcExtra, ProcInfo, ProcStreamCtx, ProcessStatus,
    },
    nodes::sampler::{SamplerConfig, SamplerNode},
};
use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};

#[derive(Clone, Default)]
pub(super) struct LayerClock(Arc<AtomicI64>);

impl LayerClock {
    pub(super) fn frame(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl AudioNode for LayerClock {
    type Configuration = SamplerConfig;

    fn info(&self, config: &SamplerConfig) -> Result<AudioNodeInfo, NodeError> {
        SamplerNode::default().info(config)
    }

    fn construct_processor(
        &self,
        config: &SamplerConfig,
        cx: ConstructProcessorContext,
    ) -> Result<impl AudioNodeProcessor, NodeError> {
        let node = SamplerNode::default();
        let sampler: Box<dyn AudioNodeProcessor> = Box::new(node.construct_processor(config, cx)?);
        Ok(ClockedSampler {
            clock: self.clone(),
            sampler,
        })
    }
}

struct ClockedSampler {
    clock: LayerClock,
    sampler: Box<dyn AudioNodeProcessor>,
}

impl AudioNodeProcessor for ClockedSampler {
    fn events(&mut self, info: &ProcInfo, events: &mut ProcEvents, extra: &mut ProcExtra) {
        self.clock.0.store(info.clock_samples.0, Ordering::Relaxed);
        self.sampler.events(info, events, extra);
    }

    fn process(
        &mut self,
        info: &ProcInfo,
        buffers: ProcBuffers,
        extra: &mut ProcExtra,
    ) -> ProcessStatus {
        self.clock.0.store(info.clock_samples.0, Ordering::Relaxed);
        self.sampler.process(info, buffers, extra)
    }

    fn bypassed(&mut self, bypassed: bool) {
        self.sampler.bypassed(bypassed);
    }
    fn stream_stopped(&mut self, cx: &mut ProcStreamCtx) {
        self.sampler.stream_stopped(cx);
    }
    fn new_stream(&mut self, info: &StreamInfo, cx: &mut ProcStreamCtx) {
        self.sampler.new_stream(info, cx);
    }
}

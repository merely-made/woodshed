use std::{
    num::NonZeroU32,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, anyhow, bail};
use audio_runtime::{AudioHost, AudioMount, MountCx, MountNeeds, RuntimeConfig};
use firewheel::{
    FirewheelConfig,
    channel_config::{ChannelCount, NonZeroChannelCount},
    diff::{Diff, PathBuilder},
    node::NodeID,
    nodes::{
        stream::{
            ResamplingChannelConfig, media_channel_config,
            writer::{StreamWriterConfig, StreamWriterNode, StreamWriterState},
        },
        volume::{VolumeNode, VolumeNodeConfig},
    },
};

use crate::{
    backend::Sink,
    hosted::{HostedClient, WriterRequest},
};

pub(super) const BUFFER_LOW_WATER_SECONDS: f64 = 0.40;

fn stream_buffer_config() -> ResamplingChannelConfig {
    // The maintained bridge budgets output frames and reserves actual packet
    // headroom. Decoding retains/retries every source frame under backpressure.
    media_channel_config(1.0)
}

/// One gain authority shared by episode and voice-note backends. Desired gain
/// exists before a device does, so whichever stream opens output applies it.
pub(super) struct Output {
    destination: Destination,
    volume_percent: u8,
    duck_percent: Option<u8>,
}

enum Destination {
    // A standalone worker opens the default device only after decoding a packet.
    Standalone(Option<PlaybackGraph>),
    Hosted(HostedClient),
}

impl Default for Output {
    fn default() -> Self {
        Self {
            destination: Destination::Standalone(None),
            volume_percent: 100,
            duck_percent: None,
        }
    }
}

impl Output {
    pub(super) fn hosted(client: HostedClient) -> Self {
        Self {
            destination: Destination::Hosted(client),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn unopened(&self) -> bool {
        matches!(self.destination, Destination::Standalone(None))
    }

    pub(super) fn volume_percent(&self) -> u8 {
        self.volume_percent
    }

    pub(super) fn duck_percent(&self) -> Option<u8> {
        self.duck_percent
    }

    pub(super) fn effective_volume(&self) -> u8 {
        match self.duck_percent {
            Some(duck) => {
                let scaled = u32::from(self.volume_percent) * u32::from(duck);
                u8::try_from(scaled.div_ceil(100)).unwrap_or(u8::MAX)
            },
            None => self.volume_percent,
        }
    }

    pub(super) fn set_volume(&mut self, percent: u8) {
        self.volume_percent = percent;
        self.apply_gain();
    }

    pub(super) fn set_duck(&mut self, percent: Option<u8>) {
        self.duck_percent = percent;
        self.apply_gain();
    }

    fn apply_gain(&mut self) {
        let gain = self.effective_volume();
        match &mut self.destination {
            Destination::Standalone(Some(graph)) => graph.set_volume(gain),
            Destination::Hosted(client) => client.set_volume(gain),
            Destination::Standalone(None) => {},
        }
    }

    pub(super) fn sink(
        &mut self,
        rate: u32,
        channels: u32,
        request: &mut Option<Arc<WriterRequest>>,
    ) -> Result<Option<Sink>> {
        let gain = self.effective_volume();
        match &mut self.destination {
            Destination::Standalone(slot) => {
                if slot.is_none() {
                    let host = AudioHost::open(RuntimeConfig {
                        graph: FirewheelConfig {
                            num_graph_inputs: ChannelCount::ZERO,
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .context("could not start the default audio output")?;
                    *slot = Some(PlaybackGraph::mount(&host, gain)?);
                }
                slot.as_mut()
                    .expect("initialized playback output")
                    .sink(rate, channels)
                    .map(Some)
            },
            Destination::Hosted(client) => client.sink(rate, channels, request),
        }
    }

    pub(super) fn owns_sink(&self, sink: &Sink) -> bool {
        match &self.destination {
            Destination::Standalone(graph) => graph
                .as_ref()
                .is_some_and(|graph| Arc::ptr_eq(&graph.generation, &sink.generation)),
            Destination::Hosted(client) => client.is_current(),
        }
    }

    pub(super) fn remove_sink(&mut self, sink: Sink) -> Result<()> {
        match &mut self.destination {
            Destination::Standalone(Some(graph)) => graph.remove_sink(sink),
            // A hosted writer's lease has expired. Its driver removes the node on its next tick.
            _ => sink.stop(),
        }
    }

    /// Called once per worker iteration, including while a voice preview is active.
    pub(super) fn tick(&mut self) -> Result<()> {
        if let Destination::Standalone(slot) = &mut self.destination
            && let Some(graph) = slot
        {
            let health = graph.mount.host().service();
            if !health.as_ref().is_ok_and(|health| health.output_ok) {
                slot.take();
                health.context("audio runtime update failed")?;
                bail!("audio output stopped; reopen playback to restart the device");
            }
        }
        Ok(())
    }
}

/// Redshank's episode and preview share this gain, then feed their mount's bus.
pub(super) struct PlaybackGraph {
    pub(super) mount: AudioMount,
    generation: Arc<()>,
    output_channels: u32,
    volume: NodeID,
    volume_params: VolumeNode,
}

impl PlaybackGraph {
    pub(super) fn mount(host: &AudioHost, gain: u8) -> Result<Self> {
        let mount = host.mount("Redshank", MountNeeds::default())?;
        let volume_params = VolumeNode::from_percent(f32::from(gain));
        // A native device may expose fewer channels than the graph, or vice versa.
        let stream_channels = host.stream_info().map(|info| info.num_stream_out_channels);
        let (volume, output_channels) = mount.with(|cx| -> Result<_> {
            let output_channels = cx
                .output_channels()
                .min(stream_channels.unwrap_or(u32::MAX));
            let channels = NonZeroChannelCount::new(output_channels)
                .context("the audio output reported no channels")?;
            let volume = cx.add_node(volume_params, Some(VolumeNodeConfig { channels }))?;
            let edges: Vec<_> = (0..output_channels).map(|ch| (ch, ch)).collect();
            cx.connect(volume, cx.output(), &edges)?;
            Ok((volume, output_channels))
        })??;
        Ok(Self {
            mount,
            generation: Arc::new(()),
            output_channels,
            volume,
            volume_params,
        })
    }

    pub(super) fn set_volume(&mut self, percent: u8) {
        let next = VolumeNode::from_percent(f32::from(percent));
        if next != self.volume_params
            && self
                .mount
                .with(|cx| {
                    next.diff(
                        &self.volume_params,
                        PathBuilder::default(),
                        &mut cx.context().event_queue(self.volume),
                    );
                })
                .is_ok()
        {
            self.volume_params = next;
        }
    }

    pub(super) fn sink(&self, rate: u32, channels: u32) -> Result<Sink> {
        self.mount.with(|cx| {
            construct_sink(
                cx,
                self.volume,
                rate,
                channels,
                self.output_channels,
                Arc::clone(&self.generation),
            )
        })?
    }

    fn remove_sink(&self, sink: Sink) -> Result<()> {
        let stop = sink.stop();
        if !Arc::ptr_eq(&self.generation, &sink.generation) {
            return stop;
        }
        let remove = self
            .mount
            .with(|cx| cx.remove_node(sink.node))
            .and_then(|result| result)
            .context("could not remove retired audio node");
        match (stop, remove) {
            (Ok(()), result) => result,
            (Err(error), Ok(())) => Err(error),
            (Err(stop), Err(remove)) => Err(anyhow!(
                "could not stop retired audio: {stop}; additionally {remove}"
            )),
        }
    }
}

fn construct_sink(
    context: &mut MountCx<'_>,
    volume: NodeID,
    source_rate: u32,
    source_channels: u32,
    output_channels: u32,
    generation: Arc<()>,
) -> Result<Sink> {
    let output_rate = NonZeroU32::new(context.sample_rate())
        .context("the audio output reported no sample rate")?;
    let source_rate =
        NonZeroU32::new(source_rate).context("decoded stream has zero sample rate")?;
    let channels = NonZeroChannelCount::new(source_channels)
        .context("decoded audio has an unsupported channel count")?;
    if source_channels > output_channels {
        bail!(
            "decoded audio has {source_channels} channels but the output has only {}",
            output_channels
        );
    }
    let writer = context
        .add_node(
            StreamWriterNode,
            Some(StreamWriterConfig {
                channels,
                check_for_silence: true,
            }),
        )
        .map_err(|error| anyhow!("could not construct decoded stream: {error:?}"))?;
    let edges: Vec<_> = if source_channels == 1 {
        (0..output_channels).map(|channel| (0, channel)).collect()
    } else {
        (0..source_channels)
            .map(|channel| (channel, channel))
            .collect()
    };
    let result = (|| {
        context
            .connect(writer, volume, &edges)
            .map_err(|error| anyhow!("could not connect audio graph: {error:?}"))?;
        let mut state = context
            .context()
            .node_state::<StreamWriterState>(writer)
            .context("Firewheel stream writer missing")?
            .clone();
        let event = state
            .start_stream(source_rate, output_rate, stream_buffer_config())
            .map_err(|_| anyhow!("could not start decoded audio stream"))?;
        context.context().queue_event_for(writer, event.into());
        Ok(Sink {
            state: Arc::new(Mutex::new(state)),
            node: writer,
            rate: source_rate.get(),
            channels: source_channels as usize,
            generation,
        })
    })();
    if result.is_err() {
        context
            .remove_node(writer)
            .map_err(|error| anyhow!("could not retire rejected audio node: {error:?}"))?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{RateStage, consume_frames};
    fn offline_graph(output_rate: u32, channels: usize) -> PlaybackGraph {
        let host = AudioHost::offline(
            FirewheelConfig {
                num_graph_inputs: ChannelCount::ZERO,
                num_graph_outputs: ChannelCount::new(channels as u32).unwrap(),
                ..Default::default()
            },
            output_rate,
            0,
            channels as u32,
        )
        .unwrap();
        PlaybackGraph::mount(&host, 100).unwrap()
    }

    struct OfflineSink {
        graph: PlaybackGraph,
        sink: Sink,
        channels: usize,
    }

    impl OfflineSink {
        fn new(source_rate: u32, output_rate: u32, channels: usize) -> Self {
            let graph = offline_graph(output_rate, channels);
            let sink = graph.sink(source_rate, channels as u32).unwrap();
            let mut offline = Self {
                graph,
                sink,
                channels,
            };
            offline.block(1);
            offline
        }

        fn block(&mut self, frames: usize) -> Vec<f32> {
            let host = self.graph.mount.host();
            host.service().unwrap();
            let mut samples = vec![0.0; frames * self.channels];
            host.render(&[], &mut samples).unwrap();
            samples
        }
    }

    fn node_count(graph: &PlaybackGraph) -> usize {
        graph.mount.with(|cx| cx.context().nodes().count()).unwrap()
    }

    #[test]
    fn rejected_stream_admission_retires_its_graph_node() {
        let graph = offline_graph(48000, 2);
        let baseline = node_count(&graph);
        for rate in [1, 999, u32::MAX] {
            assert!(graph.sink(rate, 1).is_err());
            assert_eq!(node_count(&graph), baseline);
        }
        let sink = graph.sink(8000, 1).unwrap();
        assert_eq!(node_count(&graph), baseline + 1);
        graph.remove_sink(sink).unwrap();
        assert_eq!(node_count(&graph), baseline);
    }

    #[test]
    fn old_generation_retirement_cannot_remove_a_new_contexts_sink() {
        let old_graph = offline_graph(48000, 2);
        let old_sink = old_graph.sink(8000, 1).unwrap();
        drop(old_graph);
        let graph = offline_graph(48000, 2);
        let baseline = node_count(&graph);
        let sink = graph.sink(8000, 1).unwrap();
        assert_eq!(old_sink.node, sink.node);
        graph.remove_sink(old_sink).unwrap();
        assert!(
            graph
                .mount
                .with(|cx| cx.context().contains_node(sink.node))
                .unwrap()
        );
        graph.remove_sink(sink).unwrap();
        assert_eq!(node_count(&graph), baseline);
    }

    #[test]
    fn decoded_stream_buffer_never_discards_or_inserts_source_time() {
        let config = stream_buffer_config();
        assert_eq!(config.overflow_autocorrect_percent_threshold, None);
        assert_eq!(config.underflow_autocorrect_percent_threshold, None);
        assert_eq!(config.latency_seconds, 0.0);
        assert_eq!(config.capacity_seconds, 1.0);
        assert!(BUFFER_LOW_WATER_SECONDS < config.capacity_seconds);
    }

    #[test]
    fn resampled_backlog_and_short_eof_preserve_exact_source_position() {
        for (source_rate, output_rate) in [
            (1000, 48000),
            (8000, 44100),
            (11025, 48000),
            (22050, 48000),
            (48000, 44100),
            (48000, 8000),
            (44100, 48000),
            (48000, 48000),
        ] {
            for channels in [1, 2] {
                for source_frames in [37, source_rate as usize * 3 + 17] {
                    let mut offline = OfflineSink::new(source_rate, output_rate, channels);
                    let source: Vec<f32> = (0..source_frames)
                        .flat_map(|frame| {
                            (0..channels).map(move |ch| {
                                if ch == 0 {
                                    0.25 + (frame % 7) as f32 * 0.01
                                } else {
                                    -0.25
                                }
                            })
                        })
                        .collect();
                    let mut accepted = 0;
                    let mut nonzero = false;
                    let mut observed = 0;
                    for iteration in 0..100000 {
                        let offered =
                            [2713, 4097, 701, 10000][iteration % 4].min(source_frames - accepted);
                        if offered > 0 {
                            accepted += offline
                                .sink
                                .push(&source[accepted * channels..(accepted + offered) * channels])
                                .unwrap();
                        }
                        if accepted == source_frames {
                            offline.sink.finish().unwrap();
                        }
                        let output = offline.block([127, 509, 211][iteration % 3]);
                        nonzero |= output.iter().any(|sample| sample.abs() > 1e-6);
                        let stats = offline.sink.stats().unwrap();
                        assert!(stats.presented_source_frames >= observed);
                        assert!(stats.presented_source_frames <= accepted as u64);
                        observed = stats.presented_source_frames;
                        if stats.drained {
                            break;
                        }
                    }
                    let stats = offline.sink.stats().unwrap();
                    assert!(
                        stats.finished && stats.drained,
                        "{source_rate}->{output_rate}/{channels}/{source_frames}: {stats:?}"
                    );
                    assert_eq!(stats.accepted_source_frames, source_frames as u64);
                    assert_eq!(stats.presented_source_frames, source_frames as u64);
                    assert_eq!(stats.queued_source_frames, 0);
                    assert_eq!(
                        stats.produced_output_frames,
                        (source_frames as u64 * u64::from(output_rate)
                            + u64::from(source_rate) / 2)
                            / u64::from(source_rate)
                    );
                    assert!(
                        nonzero,
                        "all zero output at {source_rate}->{output_rate}/{channels}/{source_frames}"
                    );
                }
            }
        }
    }

    #[test]
    fn retimed_short_file_finishes_the_writer_before_ending_source_time() {
        for percent in [50, 80, 100, 120, 150, 200] {
            let rate = 8000;
            let source_frames = 317;
            let mut stage = RateStage::new(rate, 1, percent);
            let mut pending = Vec::new();
            stage.push(&vec![0.3; source_frames], &mut pending);
            stage.flush(&mut pending);
            let mut offline = OfflineSink::new(rate, 48000, 1);
            for _ in 0..10000 {
                let accepted = offline.sink.push(&pending).unwrap();
                consume_frames(&mut pending, accepted, 1);
                if pending.is_empty() {
                    offline.sink.finish().unwrap();
                }
                offline.block(127);
                if offline.sink.stats().unwrap().drained {
                    break;
                }
            }
            let stats = offline.sink.stats().unwrap();
            assert!(stats.drained, "{percent}%: {stats:?}");
            assert_eq!(
                stage.source_frames_at(stats.presented_source_frames),
                source_frames as u64,
                "{percent}%"
            );
        }
    }
}

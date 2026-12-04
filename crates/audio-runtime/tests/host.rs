use audio_runtime::{
    AudioHost, AudioMount, MountError, MountNeeds, RuntimeConfig,
    firewheel::{
        FirewheelConfig,
        channel_config::{ChannelConfig, ChannelCount},
        node::{
            AudioNode, AudioNodeInfo, AudioNodeProcessor, ConstructProcessorContext, EmptyConfig,
            NodeError, NodeID, ProcBuffers, ProcExtra, ProcInfo, ProcessStatus,
        },
    },
};

fn graph() -> FirewheelConfig {
    FirewheelConfig {
        num_graph_inputs: ChannelCount::ZERO,
        num_graph_outputs: ChannelCount::STEREO,
        ..Default::default()
    }
}

fn host() -> AudioHost {
    AudioHost::offline(graph(), 48_000, 0, 2).unwrap()
}

#[derive(Clone, Copy)]
struct Constant(f32);

impl AudioNode for Constant {
    type Configuration = EmptyConfig;

    fn info(&self, _: &EmptyConfig) -> Result<AudioNodeInfo, NodeError> {
        Ok(AudioNodeInfo::new().channel_config(ChannelConfig::new(0, 1)))
    }

    fn construct_processor(
        &self,
        _: &EmptyConfig,
        _: ConstructProcessorContext,
    ) -> Result<impl AudioNodeProcessor, NodeError> {
        Ok(*self)
    }
}

impl AudioNodeProcessor for Constant {
    fn process(&mut self, _: &ProcInfo, buffers: ProcBuffers, _: &mut ProcExtra) -> ProcessStatus {
        buffers.outputs[0].fill(self.0);
        ProcessStatus::OutputsModified
    }
}

fn constant(mount: &AudioMount, value: f32) -> NodeID {
    mount
        .with(|m| {
            let node = m.add_node(Constant(value), None).unwrap();
            m.connect(node, m.output(), &[(0, 0), (0, 1)]).unwrap();
            node
        })
        .unwrap()
}

fn output(host: &AudioHost, expected: f32) {
    assert!(host.service().unwrap().all_ok());
    let mut samples = [f32::NAN; 256];
    host.render(&[], &mut samples).unwrap();
    assert!(
        samples.iter().all(|sample| *sample == expected),
        "{samples:?}"
    );
}

#[test]
fn dropping_one_mount_leaves_the_other_audible_and_its_nodes_intact() {
    let host = host();
    let first = host.mount("first", MountNeeds::default()).unwrap();
    let second = host.mount("second", MountNeeds::default()).unwrap();
    let a = constant(&first, 0.25);
    let b = constant(&second, 0.125);
    first
        .with(|m| assert_eq!(m.context().nodes().count(), 6))
        .unwrap();
    let generation = host.generation();
    output(&host, 0.375);
    drop(first);
    assert_eq!(
        host.mount_labels(),
        vec![(second.id(), "second".to_owned())]
    );
    second
        .with(|m| {
            assert!(!m.context().contains_node(a));
            assert!(m.context().contains_node(b));
            assert_eq!(m.context().nodes().count(), 4);
        })
        .unwrap();
    output(&host, 0.125);
    assert_eq!(host.generation(), generation);
    assert_eq!(host.offline_frames(), Some(256));
}

#[test]
fn service_drains_drops_deferred_by_a_graph_borrow() {
    let host = host();
    let mut first = host.mount("first", MountNeeds::default()).unwrap();
    let second = host.mount("second", MountNeeds::default()).unwrap();
    constant(&first, 0.5);
    second
        .with(|m| {
            assert!(matches!(first.with(|_| panic!()), Err(MountError::Busy)));
            first.unmount();
            first.unmount();
            drop(first);
            assert_eq!(m.context().nodes().count(), 5);
        })
        .unwrap();
    output(&host, 0.0);
    second
        .with(|m| assert_eq!(m.context().nodes().count(), 3))
        .unwrap();
}

#[test]
fn reopening_replaces_the_offline_graph_and_stale_drop_preserves_new_nodes() {
    let host = host();
    let old = host.mount("old", MountNeeds::default()).unwrap();
    constant(&old, 0.25);
    output(&host, 0.25);
    let generation = host.generation();
    host.reopen(RuntimeConfig {
        graph: graph(),
        ..Default::default()
    })
    .unwrap();
    assert_ne!(host.generation(), generation);
    assert_eq!(host.offline_frames(), Some(0));
    assert!(!old.is_current());
    assert!(matches!(old.with(|_| panic!()), Err(MountError::Stale)));
    let new = host.mount("new", MountNeeds::default()).unwrap();
    constant(&new, 0.125);
    drop(old);
    output(&host, 0.125);
    host.close();
    assert!(matches!(new.with(|_| panic!()), Err(MountError::Stale)));
    assert!(matches!(
        host.mount("closed", MountNeeds::default()),
        Err(MountError::Closed)
    ));
}

#[test]
fn graph_connections_and_removal_respect_mount_ownership() {
    let host = host();
    let a = host.mount("a", MountNeeds::default()).unwrap();
    let b = host.mount("b", MountNeeds::default()).unwrap();
    let foreign = constant(&b, 0.5);
    a.with(|m| {
        let owned = m.add_node(Constant(0.25), None).unwrap();
        let physical_out = m.context().graph_out_node_id();
        for (src, dst) in [
            (foreign, m.output()),
            (owned, foreign),
            (owned, physical_out),
        ] {
            assert!(matches!(
                m.connect(src, dst, &[(0, 0)]),
                Err(MountError::Graph(_))
            ));
        }
        assert!(matches!(m.remove_node(foreign), Err(MountError::Graph(_))));
        assert!(matches!(
            m.remove_node(m.output()),
            Err(MountError::Graph(_))
        ));
        m.remove_node(owned).unwrap();
        assert!(!m.context().contains_node(owned));
    })
    .unwrap();
    output(&host, 0.5);
}

#[test]
fn mount_admission_checks_graph_inputs_even_when_stream_has_channels() {
    let host = AudioHost::offline(graph(), 48_000, 2, 2).unwrap();
    assert!(matches!(
        host.mount("reader", MountNeeds { input_channels: 1 }),
        Err(MountError::Unsupported(_))
    ));
    assert!(host.mount_labels().is_empty());
}

#[test]
fn graph_input_fans_out_to_mounts_and_reports_physical_input_availability() {
    let graph = FirewheelConfig {
        num_graph_inputs: ChannelCount::MONO,
        ..graph()
    };
    let host = AudioHost::offline(graph, 48_000, 1, 2).unwrap();
    let first = host
        .mount("left", MountNeeds { input_channels: 1 })
        .unwrap();
    let second = host
        .mount("right", MountNeeds { input_channels: 1 })
        .unwrap();
    for (output_channel, mount) in [(0, &first), (1, &second)] {
        mount
            .with(|m| {
                assert!(m.input_ok());
                assert_eq!(m.input_channels(), 1);
                assert_eq!(m.output_channels(), 2);
                m.connect(m.input(), m.output(), &[(0, output_channel)])
                    .unwrap();
            })
            .unwrap();
    }
    host.service().unwrap();
    let mut out = [f32::NAN; 64];
    host.render(&[0.25; 32], &mut out).unwrap();
    assert_eq!(out, [0.25; 64]);

    let without_mic = AudioHost::offline(graph, 48_000, 0, 2).unwrap();
    let mount = without_mic
        .mount("fallback", MountNeeds { input_channels: 1 })
        .unwrap();
    mount.with(|m| assert!(!m.input_ok())).unwrap();
}

#[test]
fn owner_can_close_during_a_borrow_and_reopen_after_it_returns() {
    let host = host();
    let old = host.mount("old", MountNeeds::default()).unwrap();
    old.with(|_| {
        assert_eq!(host.sample_rate(), Some(48_000));
        assert!(old.is_current());
        assert!(host.service().is_err());
        host.close();
        assert!(!old.is_current());
        assert!(host.reopen(RuntimeConfig::default()).is_err());
    })
    .unwrap();
    assert_eq!(host.sample_rate(), None);
    host.reopen(RuntimeConfig::default()).unwrap();
    output(&host, 0.0);
}

#[test]
fn unmount_retires_the_processor_resources_on_the_control_thread() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct TrackedNode(Arc<AtomicBool>);
    struct TrackedProcessor(Arc<AtomicBool>);
    impl Drop for TrackedProcessor {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    impl AudioNodeProcessor for TrackedProcessor {}
    impl AudioNode for TrackedNode {
        type Configuration = EmptyConfig;
        fn info(&self, _: &EmptyConfig) -> Result<AudioNodeInfo, NodeError> {
            Ok(AudioNodeInfo::new().channel_config(ChannelConfig::new(0, 1)))
        }
        fn construct_processor(
            &self,
            _: &EmptyConfig,
            _: ConstructProcessorContext,
        ) -> Result<impl AudioNodeProcessor, NodeError> {
            Ok(TrackedProcessor(Arc::clone(&self.0)))
        }
    }

    let host = host();
    let disposed = Arc::new(AtomicBool::new(false));
    let mount = host.mount("tracked", MountNeeds::default()).unwrap();
    mount
        .with(|m| {
            let node = m.add_node(TrackedNode(disposed.clone()), None).unwrap();
            m.connect(node, m.output(), &[(0, 0)]).unwrap();
        })
        .unwrap();
    output(&host, 0.0);
    assert!(!disposed.load(Ordering::Acquire));
    drop(mount);
    output(&host, 0.0);
    assert!(
        !disposed.load(Ordering::Acquire),
        "render dropped the retired processor"
    );
    host.service().unwrap();
    assert!(disposed.load(Ordering::Acquire));
}

#[test]
fn a_graph_update_failure_closes_the_host_and_invalidates_every_mount() {
    use audio_runtime::firewheel::nodes::volume::VolumeNode;

    let host = host();
    let a = host.mount("a", MountNeeds::default()).unwrap();
    let b = host.mount("b", MountNeeds::default()).unwrap();
    a.with(|m| {
        let gain = m.add_node(VolumeNode::default(), None).unwrap();
        m.connect(gain, m.output(), &[(0, 0)]).unwrap();
        // Deliberately inject an invalid graph into Firewheel to fail its next update.
        let bus = m.output();
        m.context().connect(bus, gain, &[(0, 0)], false).unwrap();
    })
    .unwrap();
    let generation = host.generation();
    assert!(host.service().is_err());
    assert_ne!(host.generation(), generation);
    assert!(!a.is_current() && !b.is_current());
    assert!(host.sample_rate().is_none());
    assert!(host.mount_labels().is_empty());
    assert!(host.render(&[], &mut [0.0; 2]).is_err());
}

fn muted_signal(mount: &AudioMount) -> NodeID {
    use audio_runtime::firewheel::nodes::volume::VolumeNode;

    mount
        .with(|m| {
            let signal = m.add_node(Constant(0.25), None).unwrap();
            let gain = m
                .add_node(
                    VolumeNode {
                        smooth_seconds: 0.0,
                        ..VolumeNode::from_linear(0.0)
                    },
                    None,
                )
                .unwrap();
            m.connect(signal, gain, &[(0, 0), (0, 1)]).unwrap();
            m.connect(gain, m.output(), &[(0, 0), (1, 1)]).unwrap();
            gain
        })
        .unwrap()
}

fn unmute(mount: &AudioMount, gain: NodeID) {
    use audio_runtime::firewheel::{
        diff::{Diff, PathBuilder},
        nodes::volume::VolumeNode,
    };

    mount
        .with(|m| {
            VolumeNode::from_linear(1.0).diff(
                &VolumeNode::from_linear(0.0),
                PathBuilder::default(),
                &mut m.context().event_queue(gain),
            );
        })
        .unwrap();
}

#[test]
fn owner_flushes_events_submitted_after_the_same_frames_health_check() {
    let host = host();
    let mount = host.mount("sampler", MountNeeds::default()).unwrap();
    let gain = muted_signal(&mount);
    output(&host, 0.0);
    host.service_with(|health| {
        assert!(health.all_ok());
        assert!(host.service_with(|_| panic!("recursive service")).is_err());
        assert!(host.reopen(RuntimeConfig::default()).is_err());
        unmute(&mount, gain);
    })
    .unwrap();

    // Render directly: a second owner service would hide a one-frame delay.
    let mut samples = [0.0; 16];
    host.render(&[], &mut samples).unwrap();
    assert!(samples[0] > 0.0);
    assert_eq!(samples[15], 0.25);
}

#[test]
fn close_during_the_owner_callback_prevents_updating_a_replacement_graph() {
    let host = host();
    assert!(
        host.service_with(|_| {
            host.close();
            assert!(host.reopen(RuntimeConfig::default()).is_err());
        })
        .is_err()
    );
    assert!(host.sample_rate().is_none());
    host.reopen(RuntimeConfig::default()).unwrap();
    output(&host, 0.0);
}

#[test]
fn full_processor_queue_retries_the_retained_schedule_and_events() {
    let graph = FirewheelConfig {
        channel_capacity: 1,
        ..graph()
    };
    let host = AudioHost::offline(graph, 48_000, 0, 2).unwrap();
    let mut samples = [0.0; 16];
    host.render(&[], &mut samples).unwrap(); // Drain the initial activation schedule.
    let first = host.mount("gain", MountNeeds::default()).unwrap();
    let gain = muted_signal(&first);
    host.service().unwrap(); // The first schedule occupies the only slot.
    let generation = host.generation();
    let second = host.mount("second", MountNeeds::default()).unwrap();
    constant(&second, 0.125);
    unmute(&first, gain);

    // The replacement schedule cannot be sent until the processor renders.
    let health = host.service().unwrap();
    assert!(health.all_ok() && health.messages.is_empty());
    assert!(host.update_deferred());
    host.render(&[], &mut samples).unwrap();
    assert_eq!(samples, [0.0; 16]);

    // The replacement schedule now fills the slot. The gain event stays queued.
    assert!(host.service().unwrap().all_ok());
    assert!(host.update_deferred());
    host.render(&[], &mut samples).unwrap();
    assert_eq!(samples, [0.125; 16]);

    assert!(host.service().unwrap().all_ok());
    assert!(!host.update_deferred());
    host.render(&[], &mut samples).unwrap();
    assert_eq!(samples[15], 0.375);
    assert_eq!(host.generation(), generation);
    assert!(first.is_current() && second.is_current());
}

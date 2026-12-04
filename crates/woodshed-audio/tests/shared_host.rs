use audio_runtime::{AudioHost, MountNeeds};
use firewheel::{FirewheelConfig, channel_config::ChannelCount};
use woodshed_audio::OutputRuntime;

#[test]
fn woodshed_click_mixes_with_a_sibling_and_unmounts_cleanly() {
    let host = AudioHost::offline(
        FirewheelConfig {
            num_graph_inputs: ChannelCount::MONO,
            num_graph_outputs: ChannelCount::STEREO,
            ..Default::default()
        },
        48_000,
        1,
        2,
    )
    .unwrap();
    let sibling = host
        .mount("constant", MountNeeds { input_channels: 1 })
        .unwrap();
    // Feed the constant into the right channel. The left carries only the click.
    let sibling_nodes = sibling
        .with(|m| {
            m.connect(m.input(), m.output(), &[(0, 1)]).unwrap();
            m.context().nodes().count()
        })
        .unwrap();
    let mut woodshed = OutputRuntime::mount(&host).unwrap();
    assert_eq!(
        sibling.with(|m| m.context().nodes().count()).unwrap(),
        sibling_nodes + 2
    );
    let input = [0.125; 1024];
    let mut output = [0.0; 2048];
    host.service().unwrap();
    host.render(&input, &mut output).unwrap();

    woodshed.play_click().unwrap();
    woodshed.service().unwrap();
    // Product service queues work. Only the owner publishes it to the processor.
    host.render(&input, &mut output).unwrap();
    assert!(
        output
            .as_chunks::<2>()
            .0
            .iter()
            .all(|frame| *frame == [0.0, 0.125])
    );
    host.service().unwrap();
    host.render(&input, &mut output).unwrap();
    let (frames, _) = output.as_chunks::<2>();
    assert!(frames.iter().any(|frame| frame[0].abs() > 0.001));
    assert!(frames.iter().all(|[l, r]| (r - l - 0.125).abs() < 1e-5));

    drop(woodshed);
    host.service().unwrap();
    assert_eq!(
        sibling.with(|m| m.context().nodes().count()).unwrap(),
        sibling_nodes
    );
    host.render(&input, &mut output).unwrap();
    assert!(
        output
            .as_chunks::<2>()
            .0
            .iter()
            .all(|frame| *frame == [0.0, 0.125])
    );
}

#[test]
fn busy_graph_leaves_the_capture_feed_available_for_retry() {
    let host = AudioHost::offline(FirewheelConfig::default(), 48_000, 0, 2).unwrap();
    let mut woodshed = OutputRuntime::mount(&host).unwrap();
    let sibling = host.mount("sibling", MountNeeds::default()).unwrap();
    let (mut input, feed) = woodshed_audio::InputEngineBuilder::new().with_looper_capture();
    input.prepare_analyzers(48_000);
    sibling
        .with(|_| assert!(woodshed.attach_capture_handle(&feed).is_err()))
        .unwrap();
    woodshed.attach_capture_handle(&feed).unwrap();
    host.close();
    assert!(woodshed.play_click().is_err());
    assert!(woodshed.service().is_err());
}

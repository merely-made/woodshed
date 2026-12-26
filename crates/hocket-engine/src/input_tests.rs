use super::*;
use crate::offline_tests::Offline;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Default)]
struct TestFeed(Rc<RefCell<Buffer>>);
#[derive(Default)]
struct Buffer {
    samples: Vec<f32>,
    rejected: u64,
    failure: Option<String>,
}

impl InputFeed for TestFeed {
    fn sample_rate(&self) -> u32 {
        48_000
    }
    fn failure(&self) -> Option<String> {
        self.0.borrow().failure.clone()
    }
    fn overflow_count(&self) -> u64 {
        self.0.borrow().rejected
    }
    fn drain_into(&mut self, out: &mut Vec<f32>) {
        out.append(&mut self.0.borrow_mut().samples);
    }
}

#[test]
fn fed_and_graph_input_share_count_in_timing_and_exact_phrase_length() {
    let mut graph = Offline::new(48_000);
    let mut fed = Offline::with_input_channels(48_000, 0);
    let feed = TestFeed::default();
    fed.engine
        .set_input(EngineInput::Feed(Box::new(feed.clone())))
        .unwrap();
    fed.block(&[0.0; 256]);
    for offline in [&mut graph, &mut fed] {
        offline.fast_bar();
        offline.engine.arm_bar_aligned_capture(2, 1).unwrap();
    }
    for i in 1..100 {
        let samples = [i as f32 / 128.0; 251];
        feed.0.borrow_mut().samples.extend(samples);
        graph.block(&samples);
        fed.block(&samples);
        assert_eq!(
            fed.engine.pending_capture_progress(),
            graph.engine.pending_capture_progress()
        );
        if matches!(
            graph.engine.pending_capture_progress(),
            CapturePhase::Complete
        ) {
            break;
        }
    }
    let expected = graph.engine.take_bar_aligned_capture().unwrap();
    assert_eq!(expected.len(), 9_600);
    assert_eq!(fed.engine.take_bar_aligned_capture().unwrap(), expected);
}

#[test]
fn fed_overflow_aborts_the_take_and_a_later_failure_preserves_a_finished_take() {
    let mut fed = Offline::with_input_channels(48_000, 0);
    let feed = TestFeed::default();
    fed.engine
        .set_input(EngineInput::Feed(Box::new(feed.clone())))
        .unwrap();
    fed.engine.start_free_capture().unwrap();
    feed.0.borrow_mut().samples.extend([0.25; 48]);
    fed.block(&[0.0; 48]);
    feed.0.borrow_mut().rejected = 5;
    feed.0.borrow_mut().samples.extend([0.25; 48]);
    assert!(matches!(
        fed.engine.tick(),
        Err(EngineError::InputOverflow(5))
    ));
    assert!(fed.engine.take_bar_aligned_capture().is_none());
    assert_eq!(fed.engine.pending_capture_progress(), CapturePhase::Idle);
    fed.engine.start_free_capture().unwrap();
    feed.0.borrow_mut().samples.extend([-0.5; 48]);
    fed.block(&[0.0; 48]);
    fed.engine.stop_free_capture();
    feed.0.borrow_mut().failure = Some("microphone lost".into());
    assert!(
        fed.engine
            .tick()
            .unwrap_err()
            .to_string()
            .contains("microphone lost")
    );
    assert!(!fed.engine.input_available());
    assert_eq!(fed.engine.take_bar_aligned_capture().unwrap(), [-0.5; 48]);
}

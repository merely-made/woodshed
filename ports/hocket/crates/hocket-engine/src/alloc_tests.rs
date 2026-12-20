use super::*;
use crate::offline_tests::Offline;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

struct CountingAllocator;

fn count() {
    let _ = TRACK.try_with(|t| {
        if t.get() {
            let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
        }
    });
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn measure(f: impl FnOnce()) -> usize {
    ALLOCS.with(|n| n.set(0));
    TRACK.with(|t| t.set(true));
    f();
    TRACK.with(|t| t.set(false));
    ALLOCS.with(Cell::get)
}

fn feed(engine: &mut Engine) -> usize {
    measure(|| {
        engine.step_tempo_resync();
        engine.drain_and_advance_capture();
        engine.advance_pending_layers().unwrap();
    })
}

#[test]
fn capture_feed_allocates_only_the_phrase_buffer_at_start() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    assert!(offline.engine.input_scratch.capacity() >= 1000);
    offline.engine.arm_bar_aligned_capture(1, 1).unwrap();

    let mut waiting_ticks = 0;
    let mut start_allocs = None;
    let mut steady_recording_ticks = 0;
    for _ in 0..120 {
        let batch = vec![0.25; 1000];
        offline.process(&batch);
        if offline.frames.is_multiple_of(3) {
            offline.engine.reader_state.discard_frames();
        }
        let before = offline.engine.pending_capture_progress();
        let allocs = feed(&mut offline.engine);
        offline.engine.host().service().unwrap();
        match (before, offline.engine.pending_capture_progress()) {
            (CapturePhase::Waiting { .. }, CapturePhase::Waiting { .. }) => {
                assert_eq!(allocs, 0, "steady Waiting tick allocated");
                waiting_ticks += 1;
            },
            (
                CapturePhase::Waiting { .. },
                CapturePhase::Recording { .. } | CapturePhase::Complete,
            ) => {
                start_allocs = Some(allocs);
            },
            (
                CapturePhase::Recording { .. },
                CapturePhase::Recording { .. } | CapturePhase::Complete,
            ) => {
                assert_eq!(allocs, 0, "steady Recording tick allocated");
                steady_recording_ticks += 1;
            },
            _ => {},
        }
        if offline.engine.pending_capture_progress() == CapturePhase::Complete {
            break;
        }
    }
    assert!(waiting_ticks >= 8, "waited {waiting_ticks} ticks");
    assert!(
        steady_recording_ticks >= 2,
        "recorded {steady_recording_ticks} ticks"
    );
    assert_eq!(
        start_allocs,
        Some(1),
        "Waiting -> Recording allocates exactly the phrase buffer"
    );
    assert_eq!(
        offline.engine.take_bar_aligned_capture().unwrap().len(),
        4800
    );
}

#[test]
fn free_capture_feed_allocation_is_only_vec_growth() {
    let mut offline = Offline::new(48_000);
    offline.engine.start_free_capture().unwrap();
    let mut total = 0;
    for _ in 0..64 {
        offline.process(&[0.1; 256]);
        total += feed(&mut offline.engine);
    }
    assert!(
        total <= 16,
        "free capture allocated {total} times in 64 ticks"
    );
}

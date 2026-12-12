use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

/// Context/resource/status servicing continues when the UI has no animation.
/// Worker completions wake immediately; this bounded heartbeat also observes
/// native output failures while fully stopped. It never opens a device.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct OutputHeartbeat {
    interval_ms: Arc<AtomicU64>,
    control: mpsc::Sender<Option<u64>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl OutputHeartbeat {
    pub(super) fn start(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let interval_ms = Arc::new(AtomicU64::new(1000));
        let (control, commands) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("woodshed-output-service".into())
            .spawn(move || {
                let mut interval = 1000;
                loop {
                    match commands.recv_timeout(Duration::from_millis(interval)) {
                        Err(mpsc::RecvTimeoutError::Timeout) => wake(),
                        Ok(Some(next)) => interval = next,
                        Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .expect("start output service heartbeat");
        Self {
            interval_ms,
            control,
            thread: Some(thread),
        }
    }

    pub(super) fn active(&self, active: bool) {
        let interval = if active { 50 } else { 1000 };
        if self.interval_ms.swap(interval, Ordering::AcqRel) != interval {
            let _ = self.control.send(Some(interval));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for OutputHeartbeat {
    fn drop(&mut self) {
        let _ = self.control.send(None);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A tab has no thread to beat on. Its host draws frames while the runtime
/// needs service, and services it after every dispatch.
#[cfg(target_arch = "wasm32")]
pub(super) struct OutputHeartbeat;

#[cfg(target_arch = "wasm32")]
impl OutputHeartbeat {
    pub(super) fn start(_wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self
    }

    pub(super) fn active(&self, _active: bool) {}
}

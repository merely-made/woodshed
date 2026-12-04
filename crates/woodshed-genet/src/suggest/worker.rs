//! At most one running task and one replacement. Inference and its device live
//! on this thread. Late completions can only reach their original receiver.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};

use super::sources::Sources;

type Task = Box<dyn FnOnce(&mut Sources) + Send>;

#[derive(Default)]
struct Queue {
    next: Option<Task>,
    stop: bool,
    reset: bool,
}

pub(super) struct Worker {
    queue: Arc<(Mutex<Queue>, Condvar)>,
}

impl Worker {
    pub fn start() -> Result<Self, String> {
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let worker = Self {
            queue: queue.clone(),
        };
        std::thread::Builder::new()
            .name("woodshed-suggest".into())
            .spawn(move || {
                let (lock, wake) = &*queue;
                let mut sources = Sources::default();
                loop {
                    let mut q = lock.lock().expect("suggestion queue");
                    while q.next.is_none() && !q.stop && !q.reset {
                        q = wake.wait(q).expect("suggestion queue");
                    }
                    if q.stop {
                        break;
                    }
                    let reset = std::mem::take(&mut q.reset);
                    let task = q.next.take();
                    drop(q);
                    if reset {
                        sources = Sources::default();
                    }
                    if let Some(task) = task {
                        task(&mut sources);
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(worker)
    }

    fn enqueue(&self, task: Task) {
        self.queue.0.lock().expect("suggestion queue").next = Some(task);
        self.queue.1.notify_one();
    }

    pub fn reset_model(&self) {
        self.queue.0.lock().expect("suggestion queue").reset = true;
        self.queue.1.notify_one();
    }

    pub fn submit<T: Send + 'static>(
        &self,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
        task: impl FnOnce(&mut Sources, &dyn Fn() -> bool) -> Result<T, String> + Send + 'static,
    ) -> Pending<Result<T, String>> {
        let (tx, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        self.enqueue(Box::new(move |sources| {
            let stop = || flag.load(Ordering::Acquire);
            if stop() {
                return;
            }
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(sources, &stop)))
                    .unwrap_or_else(|_| {
                        *sources = Sources::default();
                        Err("The suggestion worker could not complete the request.".into())
                    });
            if !stop() && tx.send(result).is_ok() {
                if let Some(wake) = wake {
                    wake();
                }
            }
        }));
        Pending {
            cancelled,
            receiver,
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let mut q = self.queue.0.lock().expect("suggestion queue");
        q.stop = true;
        q.next = None;
        self.queue.1.notify_one();
    }
}

pub(super) struct Pending<T> {
    cancelled: Arc<AtomicBool>,
    pub receiver: mpsc::Receiver<T>,
}

impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

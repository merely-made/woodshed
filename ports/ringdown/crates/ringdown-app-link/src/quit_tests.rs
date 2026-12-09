//! Quitting with the app link Ready (second review, item 14): the guitar is
//! handed back before the handle is gone, and a stuck release never holds
//! the quit for longer than [`RELEASE_WAIT`].
use super::*;
use ringdown_client::Guitar;
use ringdown_client::testing::ScriptedLink;
use ringdown_model::Phase;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

struct Held {
    released: Arc<AtomicBool>,
    stuck: bool,
}
impl Device for Held {
    type Link = ScriptedLink;
    fn guitar(&mut self) -> Option<&mut Guitar<ScriptedLink>> {
        None
    }
    async fn release(self) -> Result<(), String> {
        if self.stuck {
            std::future::pending::<()>().await;
        }
        // A real disconnect takes a moment.
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.released.store(true, Ordering::SeqCst);
        Ok(())
    }
}
struct Opens(Option<Held>);
impl Opener for Opens {
    type Device = Held;
    async fn open(&mut self) -> Result<Held, String> {
        self.0.take().ok_or_else(|| "no guitar found".into())
    }
}

fn ready(stuck: bool) -> (AppLinkWorker, Arc<AtomicBool>) {
    let released = Arc::new(AtomicBool::new(false));
    let mut link = AppLinkWorker::spawn_with(Opens(Some(Held {
        released: Arc::clone(&released),
        stuck,
    })));
    let events = crate::tests::ask(&mut link, 1, AppRequest::Connect);
    assert!(events.contains(&AppEvent::Phase {
        phase: Phase::Ready,
        detail: "Connected".into(),
    }));
    (link, released)
}

#[test]
fn quitting_with_the_link_ready_releases_the_guitar_first() {
    let (link, released) = ready(false);
    let start = Instant::now();
    drop(link);
    assert!(
        released.load(Ordering::SeqCst),
        "the guitar is released before the quit goes on"
    );
    assert!(start.elapsed() < RELEASE_WAIT);
}

#[test]
fn a_stuck_release_holds_the_quit_no_longer_than_the_bound() {
    let (link, released) = ready(true);
    let start = Instant::now();
    drop(link);
    let waited = start.elapsed();
    assert!(waited < RELEASE_WAIT + Duration::from_secs(1), "{waited:?}");
    assert!(!released.load(Ordering::SeqCst));
}

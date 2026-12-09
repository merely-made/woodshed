//! A scripted [`Link`]: every write is recorded as the text it was, and the
//! next scripted answer is queued as a reply under the id that request
//! carried. Unsplit LLT is the bare JSON message, so the id is there to read.
//!
//! An answer of `None` is silence: nothing is queued, so the driver's wait
//! for that reply ends in [`crate::TransportError::Timeout`] at once rather
//! than after the real deadline. So is an exhausted script.
//!
//! The record and the script are shared handles, so a test can keep a
//! [`ScriptLog`] while the link itself moves into a worker thread.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ringdown::link::Link;
use serde_json::Value;

/// What a [`ScriptedLink`] wrote, readable after the link has moved.
#[derive(Clone, Default)]
pub struct ScriptLog(Arc<Mutex<Vec<String>>>);
impl ScriptLog {
    /// Every request written so far, as JSON text.
    ///
    /// # Panics
    /// When a test panicked while the link held the record.
    pub fn written(&self) -> Vec<String> {
        self.0.lock().expect("script log").clone()
    }
    /// The `method` of every request written so far.
    pub fn methods(&self) -> Vec<String> {
        self.written()
            .iter()
            .filter_map(|text| serde_json::from_str::<Value>(text).ok())
            .filter_map(|request| request["method"].as_str().map(str::to_owned))
            .collect()
    }
}

/// A link that answers from a script instead of a radio.
pub struct ScriptedLink {
    log: ScriptLog,
    results: Mutex<VecDeque<Option<Value>>>,
    inbox: Mutex<VecDeque<Vec<u8>>>,
}

impl ScriptedLink {
    /// Answer each request, in order, with the next result.
    pub fn answering(results: impl IntoIterator<Item = Value>) -> Self {
        Self::script(results.into_iter().map(Some))
    }

    /// Answer each request with the next entry; `None` answers nothing.
    pub fn script(results: impl IntoIterator<Item = Option<Value>>) -> Self {
        ScriptedLink {
            log: ScriptLog::default(),
            results: Mutex::new(results.into_iter().collect()),
            inbox: Mutex::new(VecDeque::new()),
        }
    }

    /// A handle on the record of writes.
    pub fn log(&self) -> ScriptLog {
        self.log.clone()
    }

    /// Every request written so far, as JSON text.
    pub fn written(&self) -> Vec<String> {
        self.log.written()
    }
}

impl Link for ScriptedLink {
    type Error = core::convert::Infallible;

    async fn write(&self, bytes: &[u8], _with_response: bool) -> Result<(), Self::Error> {
        let text = String::from_utf8(bytes.to_vec()).expect("unsplit LLT is JSON text");
        let request: Value = serde_json::from_str(&text).expect("a well-formed request");
        let id = request["id"].as_i64().expect("an integer id");
        self.log.0.lock().expect("script log").push(text);
        if let Some(Some(result)) = self.results.lock().expect("script").pop_front() {
            let reply = serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result });
            self.inbox
                .lock()
                .expect("inbox")
                .push_back(reply.to_string().into_bytes());
        }
        Ok(())
    }

    async fn read_response(&self) -> Result<Vec<u8>, Self::Error> {
        Ok(b"S1.2.2_E1.3.0\n".to_vec())
    }

    async fn next_notification(&mut self, _within: Duration) -> Option<Vec<u8>> {
        self.inbox.lock().expect("inbox").pop_front()
    }

    async fn disconnect(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

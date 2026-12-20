use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ringdown::link::Link;
use serde_json::Value;

#[derive(Clone, Default)]
pub struct ScriptLog(Arc<Mutex<Vec<String>>>);
impl ScriptLog {
    pub fn written(&self) -> Vec<String> {
        self.0.lock().expect("script log").clone()
    }
    pub fn methods(&self) -> Vec<String> {
        self.written()
            .iter()
            .filter_map(|text| serde_json::from_str::<Value>(text).ok())
            .filter_map(|request| request["method"].as_str().map(str::to_owned))
            .collect()
    }
}

pub struct ScriptedLink {
    log: ScriptLog,
    results: Mutex<VecDeque<Option<Value>>>,
    inbox: Mutex<VecDeque<Vec<u8>>>,
}

impl ScriptedLink {
    pub fn answering(results: impl IntoIterator<Item = Value>) -> Self {
        Self::script(results.into_iter().map(Some))
    }

    pub fn script(results: impl IntoIterator<Item = Option<Value>>) -> Self {
        ScriptedLink {
            log: ScriptLog::default(),
            results: Mutex::new(results.into_iter().collect()),
            inbox: Mutex::new(VecDeque::new()),
        }
    }

    pub fn log(&self) -> ScriptLog {
        self.log.clone()
    }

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

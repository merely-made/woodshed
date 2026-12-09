//! A pedal handle over a ready fixture receiver whose writer records bytes.
//!
//! For session and host tests that must show exactly what reaches the writer
//! (GUI plan R3: a pad click sends the bytes the old Trigger button sent).
//! Requests run through the real admission gate and the worker's own pedal
//! step; only the OS connection is a recording double. Not a device test.
use super::*;
use crate::worker::{Connection, pedal_step};
use std::sync::mpsc::Receiver;
use std::time::Instant;
/// The input message type [`Bench::controller`] takes.
pub use woodshed_instrument::midi::MidiEvent;

/// The fixture receiver's identity: revision 1, BLE-style generation 7.
pub const TARGET: Target = Target {
    revision: 1,
    generation: Some(7),
};

#[derive(Default)]
struct Recorder {
    sent: Vec<Vec<u8>>,
}
impl Connection for Recorder {
    fn ready(&self) -> bool {
        true
    }
    fn generation(&self) -> Option<u64> {
        TARGET.generation
    }
    fn status(&self) -> Option<String> {
        Some("fixture".into())
    }
    fn send(&mut self, bytes: &[u8], _generation: Option<u64>) -> Result<(), String> {
        self.sent.push(bytes.to_vec());
        Ok(())
    }
    fn close(self) -> Result<(), String> {
        Ok(())
    }
}

pub struct Bench {
    pub handle: PedalHandle,
    rx: Receiver<ClockCmd>,
    out: Recorder,
    epoch: u64,
}
impl Default for Bench {
    fn default() -> Self {
        Self::new()
    }
}
impl Bench {
    /// A ready output and no input.
    pub fn new() -> Self {
        let (dispatcher, rx) = pedal::fixture();
        Self {
            handle: PedalHandle::new(dispatcher, Default::default()),
            rx,
            out: Recorder::default(),
            epoch: 0,
        }
    }
    /// Run every admitted request to completion on the recording writer,
    /// honouring each release gap, and return the bytes written since the
    /// last call. Nothing is sent that admission did not queue.
    pub fn drain(&mut self) -> Vec<Vec<u8>> {
        while let Ok(command) = self.rx.try_recv() {
            let ClockCmd::Pedal(mut request) = command else {
                continue;
            };
            let d = &self.handle.dispatcher;
            while !pedal_step(&mut request, &mut self.out, &d.state, &d.selection, 1) {
                std::thread::sleep(request.due.saturating_duration_since(Instant::now()));
            }
        }
        std::mem::take(&mut self.out.sent)
    }
    /// Open a controller input, as connecting a MIDI input port does.
    pub fn open_input(&mut self) {
        let dispatcher = self.handle.dispatcher.clone();
        self.epoch = self
            .handle
            .controller
            .lock()
            .unwrap()
            .replace_source(true, &dispatcher);
    }
    /// The input disappears under the host, as `MidiHost::poll` finds it.
    pub fn lose_input(&mut self) {
        let dispatcher = self.handle.dispatcher.clone();
        self.handle.controller.lock().unwrap().lost(&dispatcher);
    }
    /// One live controller message on the input callback.
    pub fn controller(&mut self, event: MidiEvent) {
        let dispatcher = self.handle.dispatcher.clone();
        self.handle
            .controller
            .lock()
            .unwrap()
            .receive(self.epoch, event, &dispatcher);
    }
    /// The selected output changes (a new revision); the old receiver is gone.
    pub fn replace_output(&self) {
        let d = &self.handle.dispatcher;
        let revision = d.selection.fetch_add(1, Ordering::AcqRel) + 1;
        let mut state = d.state.lock().unwrap();
        state.revision = revision;
        state.settled_revision = revision;
        state.ready = false;
        state.disconnects += 1;
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Audition on the computer's speakers (GUI plan R4/R5). The app opens its
//! one `AudioHost` only when the Patterns screen first auditions, mounts a
//! sampler on its own bus and plays the selected pattern once for as many
//! bars as the guitar file holds. Nothing here touches MIDI or the guitar.
use audio_runtime::firewheel::node::NodeID;
use audio_runtime::firewheel::nodes::sampler::{RepeatMode, SamplerNode};
use audio_runtime::{AudioHost, AudioMount, MountNeeds, RuntimeConfig};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Audition {
    host: Option<AudioHost>,
    mount: Option<AudioMount>,
    node: Option<NodeID>,
    until: Option<Instant>,
}

impl Audition {
    pub fn playing(&self) -> bool {
        self.until.is_some()
    }

    /// Play `bars` of the selection, opening the device on first use.
    ///
    /// # Errors
    /// The device or the graph refused, in words for the screen.
    pub fn play(&mut self, kit: &audio_packs::PackSelection, bars: u8) -> Result<(), String> {
        self.stop();
        if self.host.is_none() {
            self.host = Some(AudioHost::open(RuntimeConfig::default()).map_err(|e| e.to_string())?);
        }
        let host = self.host.as_ref().expect("opened above");
        if self.mount.as_ref().is_none_or(|mount| !mount.is_current()) {
            self.mount = Some(
                host.mount("Ringdown audition", MountNeeds::default())
                    .map_err(|e| e.to_string())?,
            );
            self.node = None;
        }
        let rate = host.sample_rate().ok_or("No audio output is open")?;
        let frames = kit.render_bars(rate, bars).map_err(|e| e.to_string())?;
        let seconds = frames.len() as f64 / f64::from(rate);
        let mount = self.mount.as_ref().expect("mounted above");
        let existing = self.node;
        let node = mount
            .with(|m| -> Result<NodeID, String> {
                let node = match existing {
                    Some(node) => node,
                    None => {
                        let node = m
                            .add_node(SamplerNode::default(), None)
                            .map_err(|e| e.to_string())?;
                        let out = m.output();
                        m.connect(node, out, &[(0, 0), (0, 1)])
                            .map_err(|e| e.to_string())?;
                        node
                    },
                };
                let mut sampler = SamplerNode {
                    repeat_mode: RepeatMode::PlayOnce,
                    ..SamplerNode::default()
                };
                sampler.start_or_restart();
                let cx = m.context();
                cx.queue_event_for(node, SamplerNode::set_sample_event(vec![frames]));
                cx.queue_event_for(node, sampler.sync_repeat_mode_event());
                cx.queue_event_for(node, sampler.sync_play_from_event());
                cx.queue_event_for(node, sampler.sync_play_event());
                Ok(node)
            })
            .map_err(|e| e.to_string())??;
        self.node = Some(node);
        self.until = Some(Instant::now() + Duration::from_secs_f64(seconds));
        Ok(())
    }

    pub fn stop(&mut self) {
        if let (Some(mount), Some(node)) = (&self.mount, self.node) {
            let mut sampler = SamplerNode::default();
            sampler.stop();
            let _ = mount.with(|m| m.context().queue_event_for(node, sampler.sync_play_event()));
        }
        self.until = None;
    }

    /// Service the device once per frame. True while audio is playing.
    pub fn service(&mut self) -> Result<bool, String> {
        let Some(host) = &self.host else {
            return Ok(false);
        };
        let health = host.service().map_err(|e| e.to_string())?;
        if !health.all_ok() {
            self.mount = None;
            self.node = None;
            self.until = None;
            return Err("The audio output stopped".into());
        }
        if self.until.is_some_and(|until| Instant::now() >= until) {
            self.until = None;
        }
        Ok(self.until.is_some())
    }
}

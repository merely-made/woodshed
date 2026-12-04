// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use super::*;

/// The particular occurrence chosen when separation was requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StemSource {
    pub track: TrackId,
    pub layer_index: u16,
    pub phrase: PhraseId,
}

/// One independently controllable voice in a bar-aligned group.
pub struct StemVoice {
    pub key: LayerKey,
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub gain: f32,
}

/// Live hosts reserve the entire group before the recorder adds it to history.
pub trait StemPlayback: RecorderAudio {
    /// An error leaves the source and all existing voices as they were.
    fn queue_stem_group(
        &mut self,
        source: Option<LayerKey>,
        voices: Vec<StemVoice>,
    ) -> Result<(), String>;
}

impl Recorder {
    pub fn newest_layer_source(&self, track: TrackId) -> Option<StemSource> {
        let layers = &self.session.track(track)?.layers;
        let phrase = layers.last()?.phrase_id;
        Some(StemSource {
            track,
            layer_index: (layers.len() - 1).try_into().ok()?,
            phrase,
        })
    }

    /// Add the validated stems and mute their source. Each track, layer and
    /// mute remains an ordinary undoable edit. Refusal makes no edits.
    pub fn append_stem_tracks(
        &mut self,
        source: StemSource,
        stems: &[(String, Vec<f32>, u32)],
        now: u64,
    ) -> Result<Vec<TrackId>, String> {
        self.append_stems(source, stems, now, None)
    }

    /// With an active device, admit all audible replacement voices before editing.
    pub fn append_stem_tracks_with_audio(
        &mut self,
        source: StemSource,
        stems: &[(String, Vec<f32>, u32)],
        now: u64,
        audio: &mut impl StemPlayback,
    ) -> Result<Vec<TrackId>, String> {
        let live = audio.availability().sample_rate != 0;
        self.append_stems(source, stems, now, live.then_some(audio))
    }

    fn append_stems(
        &mut self,
        source: StemSource,
        stems: &[(String, Vec<f32>, u32)],
        now: u64,
        audio: Option<&mut dyn StemPlayback>,
    ) -> Result<Vec<TrackId>, String> {
        if self.is_recording() {
            return Err("stop capture before adding stem tracks".into());
        }
        let track = self
            .session
            .track(source.track)
            .ok_or("source track is unavailable")?;
        let index = usize::from(source.layer_index);
        let layer = *track
            .layers
            .get(index)
            .filter(|l| l.phrase_id == source.phrase)
            .ok_or("source layer has changed")?;
        if stems.is_empty() {
            return Err("separation returned no stems".into());
        }
        if stems.len() > ACTION_BOUND.saturating_sub(self.imported_replay.len()) {
            return Err("recorder import queue is full".into());
        }
        for (_, pcm, rate) in stems {
            Self::validate_import(pcm, *rate)?;
        }

        let name = track.name.clone();
        let muted = track.muted
            || !track
                .playback_mode
                .is_layer_audible(source.layer_index, false);
        let solo = self.solo.contains(&source.track);
        let start = self.session.tracks.len();
        let tracks: Vec<_> = stems
            .iter()
            .enumerate()
            .map(|(i, (stem_name, _, _))| {
                let mut track = self.new_track_at(start + i, format!("{name} {stem_name}"));
                // Deeler has exactly one variation on each new stem track.
                if let hocket_model::PlaybackMode::SelectOne { active } = &mut track.playback_mode {
                    *active = Some(0);
                }
                track.muted = muted;
                track
            })
            .collect();
        let key = LayerKey {
            track_id: source.track,
            layer_index: source.layer_index,
        };
        let audible = !muted && !layer.muted && (self.solo.is_empty() || solo);
        let live_group = audio.is_some() && audible;
        if let Some(audio) = audio.filter(|_| audible) {
            if self.needs_sync || self.retire_voices {
                return Err("wait for the recorder clock before adding stem tracks".into());
            }
            let voices = tracks
                .iter()
                .zip(stems)
                .map(|(track, (_, samples, sample_rate))| StemVoice {
                    key: LayerKey {
                        track_id: track.id,
                        layer_index: 0,
                    },
                    samples: samples.clone(),
                    sample_rate: *sample_rate,
                    gain: layer.gain,
                })
                .collect();
            audio.queue_stem_group(self.playing.contains(&key).then_some(key), voices)?;
        }
        let mut added = Vec::with_capacity(stems.len());
        for (track, (_, samples, rate)) in tracks.into_iter().zip(stems) {
            let id = track.id;
            self.history
                .commit(Edit::AddTrack { track }, &mut self.session, now);
            self.commit_import(
                LayerKey {
                    track_id: id,
                    layer_index: 0,
                },
                samples,
                *rate,
                now,
                |phrase_id| Layer { phrase_id, ..layer },
            );
            if solo {
                self.solo.insert(id);
            }
            if live_group {
                // The ordinary import replay pass recognizes this accepted voice.
                self.playing.insert(LayerKey {
                    track_id: id,
                    layer_index: 0,
                });
            }
            added.push(id);
        }
        if !layer.muted {
            self.history.commit(
                Edit::SetLayerMute {
                    track_id: source.track,
                    layer_index: source.layer_index,
                    from: false,
                    to: true,
                },
                &mut self.session,
                now,
            );
            if live_group {
                self.playing.remove(&key);
                self.pending_stops.remove(&key);
            } else if self.playing.contains(&key) {
                self.pending_stops.insert(key);
            }
        }
        Ok(added)
    }
}

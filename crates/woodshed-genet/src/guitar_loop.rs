//! Guitar loops in Hocket (GUI plan R7). A loop copied off the guitar is
//! decoded by Hocket's own WAV reader and appended through Hocket's import
//! path (`Recorder::append_imported_audio`) as a new layer on the
//! `Guitar loop` track of a hosted Hocket session. Hocket owns the take: its
//! media, the phrase and the edit history. The phrase carries the loop's own
//! bar count and tempo, and the session clock takes its meter, so the take
//! lands bar-aligned: the guitar counts tempo in the meter's beat unit, as
//! Hocket's clock does.
//!
//! The hosted session lives for the run. Storing it with the persona's
//! session is the hosted Hocket plan's store (step 4); the copied WAV stays
//! in Ringdown's loop folder meanwhile.

use std::collections::BTreeSet;

use hocket_model::{
    Edit, History, PhraseId, PlaybackMode, Session, TimeSignature, Track, TrackColor, TrackId,
};
use hocket_project::media::InMemoryStore;
#[cfg(test)]
use hocket_project::media::MediaStore as _;
use hocket_recorder::Recorder;
use ringdown_session::FetchedLoop;

/// The track every guitar loop lands on.
pub const TRACK: &str = "Guitar loop";

/// What landed in Hocket.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub phrase: PhraseId,
    /// Layer index on the [`TRACK`] track, from 0.
    pub layer: usize,
    pub bars: u8,
    pub bpm: f32,
    pub meter: TimeSignature,
    pub samples: usize,
    pub sample_rate: u32,
}
impl Imported {
    /// The take's length in bars at its own tempo and meter.
    pub fn bars_held(&self) -> f64 {
        let bar_s = f64::from(self.meter.numerator) * 60.0 / f64::from(self.bpm);
        self.samples as f64 / f64::from(self.sample_rate) / bar_s
    }
    pub fn notice(&self) -> String {
        format!(
            "{TRACK} in Hocket: take {} on the {TRACK} track, {} bars of {}/{} at {} BPM ({:.2} s)",
            self.layer + 1,
            self.bars,
            self.meter.numerator,
            self.meter.denominator,
            self.bpm,
            self.samples as f64 / f64::from(self.sample_rate),
        )
    }
}

/// The hosted Hocket session guitar loops land in.
pub struct GuitarLoops {
    recorder: Recorder,
}
impl Default for GuitarLoops {
    fn default() -> Self {
        let session = Session::new_with_track_count(0, PlaybackMode::SelectOne { active: None });
        Self {
            recorder: Recorder::new(
                session,
                History::new(),
                InMemoryStore::new(),
                BTreeSet::new(),
            ),
        }
    }
}

impl GuitarLoops {
    pub fn recorder(&self) -> &Recorder {
        &self.recorder
    }

    /// Import one fetched loop as the newest, selected take.
    ///
    /// # Errors
    /// The file cannot be read or decoded, its header values do not fit
    /// Hocket's clock, or Hocket refuses the import.
    pub fn import(&mut self, fetched: &FetchedLoop, now_ms: u64) -> Result<Imported, String> {
        let bars = u8::try_from(fetched.bars)
            .ok()
            .filter(|bars| *bars > 0)
            .ok_or_else(|| format!("{} bars do not fit a Hocket phrase", fetched.bars))?;
        let fit = |value: u32| u8::try_from(value).ok().filter(|v| *v > 0);
        let meter = match (fit(fetched.meter.0), fit(fetched.meter.1)) {
            (Some(numerator), Some(denominator)) => TimeSignature::new(numerator, denominator),
            _ => {
                return Err(format!(
                    "{}/{} does not fit Hocket's clock",
                    fetched.meter.0, fetched.meter.1
                ));
            },
        };
        if fetched.bpm == 0 {
            return Err("the loop has no tempo".into());
        }
        #[allow(clippy::cast_precision_loss)]
        let bpm = fetched.bpm as f32;
        let bytes = std::fs::read(&fetched.path)
            .map_err(|error| format!("{} is not readable: {error}", fetched.path.display()))?;
        let mix = hocket_project::export::decode_wav_bytes(&bytes).map_err(|error| {
            format!("{} is not a readable WAV: {error}", fetched.path.display())
        })?;

        let track = self.track(now_ms);
        let r = &mut self.recorder;
        let clock = [
            (r.session.bpm != bpm).then_some(Edit::SetBpm {
                from: r.session.bpm,
                to: bpm,
            }),
            (r.session.time_signature != meter).then_some(Edit::SetTimeSignature {
                from: r.session.time_signature,
                to: meter,
            }),
            (r.session.bars_per_phrase != bars).then_some(Edit::SetBarsPerPhrase {
                from: r.session.bars_per_phrase,
                to: bars,
            }),
        ];
        for edit in clock.into_iter().flatten() {
            r.history.commit(edit, &mut r.session, now_ms);
        }
        let phrase = r.append_imported_audio(track, &mix.samples, mix.sample_rate, now_ms)?;
        let t = r
            .session
            .track(track)
            .ok_or("the Guitar loop track is gone")?;
        let layer = t.layers.len() - 1;
        let from = t.playback_mode.active_layer();
        let to = u16::try_from(layer).ok();
        r.history.commit(
            Edit::SelectActiveLayer {
                track_id: track,
                from,
                to,
            },
            &mut r.session,
            now_ms,
        );
        Ok(Imported {
            phrase,
            layer,
            bars,
            bpm,
            meter,
            samples: mix.samples.len(),
            sample_rate: mix.sample_rate,
        })
    }

    /// The `Guitar loop` track, added on first use.
    fn track(&mut self, now_ms: u64) -> TrackId {
        let r = &mut self.recorder;
        if let Some(track) = r.session.tracks.iter().find(|t| t.name == TRACK) {
            return track.id;
        }
        let track = Track::new_with_mode(
            TRACK,
            TrackColor::from_palette_index(0),
            PlaybackMode::SelectOne { active: None },
        );
        let id = track.id;
        r.history
            .commit(Edit::AddTrack { track }, &mut r.session, now_ms);
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ringdown_model::Route;
    use ringdown_session::loopfile::{LoopMeta, fixture};

    /// A complete take as the guitar writes it: the grid length rounded up
    /// to whole 256-sample blocks.
    fn guitar_take(dir: &std::path::Path, bpm: u32, meter: (u32, u32), bars: u32) -> FetchedLoop {
        let rate = 44_100u64;
        let nominal = u64::from(meter.0 * bars) * rate * 60 / u64::from(bpm);
        let samples = nominal.div_ceil(256) * 256;
        let pcm: Vec<i16> = (0..samples).map(|i| ((i % 64) as i16 - 32) * 256).collect();
        let meta = LoopMeta {
            version: 1,
            tempo_bpm: bpm,
            beats_per_bar: meter.0,
            beat_unit: meter.1,
            bars,
            partial: 0,
        };
        let path = dir.join(format!("loop-{bpm}-{bars}.wav"));
        std::fs::write(&path, fixture(meta, 44_100, &pcm)).unwrap();
        FetchedLoop {
            path,
            bpm,
            meter,
            bars,
            partial: Some(false),
            route: Route::Usb,
        }
    }

    /// GUI plan R7 done-condition: a fixture loop WAV imports with the right
    /// bar length. The reference loop's shape, 200 BPM, 7/8, 4 bars.
    #[test]
    fn a_fixture_loop_imports_into_hocket_with_its_own_bar_length() {
        let dir = tempfile::tempdir().unwrap();
        let mut loops = GuitarLoops::default();
        let take = guitar_take(dir.path(), 200, (7, 8), 4);
        let imported = loops.import(&take, 10).unwrap();
        assert_eq!(imported.samples, 370_688, "the reference loop's length");
        assert_eq!((imported.bars, imported.bpm), (4, 200.0));
        assert_eq!(imported.meter, TimeSignature::new(7, 8));
        // Within one 256-sample block of four whole bars.
        let block = 256.0 / 44_100.0 / (7.0 * 60.0 / 200.0);
        assert!(
            (imported.bars_held() - 4.0).abs() <= block,
            "{}",
            imported.bars_held()
        );

        let session = &loops.recorder().session;
        assert_eq!(session.tracks.len(), 1);
        let track = &session.tracks[0];
        assert_eq!(track.name, "Guitar loop");
        assert_eq!(track.playback_mode.active_layer(), Some(0));
        let phrase = &session.phrases[&imported.phrase];
        assert_eq!((phrase.length_bars, phrase.bpm), (4, 200.0));
        assert_eq!(session.time_signature, TimeSignature::new(7, 8));
        let media = loops.recorder().store.get(&phrase.media).unwrap();
        assert_eq!(media.samples.len(), 370_688);
        assert!(
            imported
                .notice()
                .starts_with("Guitar loop in Hocket: take 1")
        );

        // A second take lands as a new, selected layer at its own clock.
        let second = loops
            .import(&guitar_take(dir.path(), 160, (4, 8), 8), 20)
            .unwrap();
        assert_eq!((second.layer, second.bars), (1, 8));
        assert!((second.bars_held() - 8.0).abs() <= 256.0 / 44_100.0 / 1.5);
        let session = &loops.recorder().session;
        assert_eq!(session.tracks[0].layers.len(), 2);
        assert_eq!(session.tracks[0].playback_mode.active_layer(), Some(1));
        assert_eq!(session.phrases[&imported.phrase].length_bars, 4, "kept");
    }

    #[test]
    fn a_loop_that_does_not_fit_is_refused_and_nothing_is_added() {
        let dir = tempfile::tempdir().unwrap();
        let mut loops = GuitarLoops::default();
        let mut take = guitar_take(dir.path(), 120, (4, 4), 4);
        take.bars = 300;
        assert!(loops.import(&take, 1).unwrap_err().contains("300 bars"));
        take.bars = 4;
        std::fs::write(&take.path, b"not a wav").unwrap();
        assert!(loops.import(&take, 2).is_err());
        assert!(loops.recorder().session.phrases.is_empty());
    }
}

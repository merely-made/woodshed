//! Guitar loops in Hocket (GUI plan R7, hosted Hocket plan). A loop copied
//! off the guitar is decoded by Hocket's own WAV reader and appended as the
//! newest, selected layer on the Card-less `Guitar loop` track of the hosted
//! Hocket session that also owns the Looper's Card takes. Hocket owns the
//! take: its media, the phrase and the edit history. It is sealed and saved
//! with the persona's session and exported with it.
//!
//! The phrase carries the loop's bar count and a quarter-note tempo, since
//! Hocket counts tempo in quarter notes and the guitar counts in its meter's
//! beat unit. No session-wide clock edit is made, so Card takes keep their
//! own timing. Woodshed's link records the exact duration.

use hocket_model::{PhraseId, TimeSignature};
use ringdown_session::FetchedLoop;
use woodshed_core::loop_capture::{SECONDS_CLOCK, TakeTiming};

use crate::hosted_recorder::{GUITAR_TRACK as TRACK, HostedRecorder};

/// What landed in Hocket.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub phrase: PhraseId,
    /// Layer index on the [`TRACK`] track, from 0.
    pub layer: usize,
    pub bars: u8,
    /// The guitar's tempo, in its meter's beat unit.
    pub bpm: f32,
    /// The tempo Hocket's phrase carries, in quarter notes.
    pub hocket_bpm: f32,
    pub meter: TimeSignature,
    pub samples: usize,
    pub sample_rate: u32,
}
impl Imported {
    /// The take's length in bars as Hocket counts them: quarter-note tempo,
    /// with a bar of `numerator * 4 / denominator` quarter notes.
    pub fn bars_held(&self) -> f64 {
        let quarters = f64::from(self.meter.numerator) * 4.0 / f64::from(self.meter.denominator);
        let bar_s = quarters * 60.0 / f64::from(self.hocket_bpm);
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

/// Import one fetched loop as the newest, selected guitar take.
///
/// # Errors
/// The file cannot be read or decoded, its header values do not fit
/// Hocket's clock, or the hosted session refuses it (budget).
pub fn import(
    hosted: &mut HostedRecorder,
    fetched: &FetchedLoop,
    now_ms: u64,
) -> Result<Imported, String> {
    let bars = u8::try_from(fetched.bars)
        .ok()
        .filter(|bars| *bars > 0)
        .ok_or_else(|| format!("{} bars do not fit a Hocket phrase", fetched.bars))?;
    let fit = |value: u32| u8::try_from(value).ok().filter(|v| *v > 0);
    let meter = match (fit(fetched.meter.0), fit(fetched.meter.1)) {
        (Some(numerator), Some(denominator)) if numerator <= 16 => {
            TimeSignature::new(numerator, denominator)
        },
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
    let hocket_bpm = bpm * 4.0 / f32::from(meter.denominator);
    let bytes = std::fs::read(&fetched.path)
        .map_err(|error| format!("{} is not readable: {error}", fetched.path.display()))?;
    let mix = hocket_project::export::decode_wav_bytes(&bytes)
        .map_err(|error| format!("{} is not a readable WAV: {error}", fetched.path.display()))?;
    let seconds = mix.samples.len() as f64 / f64::from(mix.sample_rate);
    let timing = TakeTiming {
        bpm: hocket_bpm,
        beats: meter.numerator,
        bars: 0,
        seconds: Some(seconds),
        clock: Some(SECONDS_CLOCK.into()),
    };
    let (phrase, layer) = hosted.accept_guitar(
        &mix.samples,
        mix.sample_rate,
        bars,
        hocket_bpm,
        timing,
        now_ms,
    )?;
    Ok(Imported {
        phrase,
        layer,
        bars,
        bpm,
        hocket_bpm,
        meter,
        samples: mix.samples.len(),
        sample_rate: mix.sample_rate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hocket_project::media::MediaStore as _;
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
        let mut loops = HostedRecorder::default();
        let take = guitar_take(dir.path(), 200, (7, 8), 4);
        let imported = import(&mut loops, &take, 10).unwrap();
        assert_eq!(imported.samples, 370_688, "the reference loop's length");
        assert_eq!((imported.bars, imported.bpm), (4, 200.0));
        // Hocket counts quarter notes: 200 eighths a minute is 100 quarters.
        assert_eq!(imported.hocket_bpm, 100.0);
        assert_eq!(imported.meter, TimeSignature::new(7, 8));
        // Within one 256-sample block of four whole bars, at Hocket's bar
        // length: 3.5 quarter notes at 100 quarters a minute.
        let hocket_bar_s: f64 = 3.5 * 60.0 / 100.0;
        // Hocket's clock: frames per beat = sr * 60 * 4 / (bpm * unit).
        let hocket_beat_s: f64 = 60.0 * 4.0 / (100.0 * 8.0);
        assert!((7.0 * hocket_beat_s - hocket_bar_s).abs() < 1e-9);
        let block = 256.0 / 44_100.0 / hocket_bar_s;
        assert!(
            (imported.bars_held() - 4.0).abs() <= block,
            "{}",
            imported.bars_held()
        );

        let session = &loops.bundle().session;
        assert_eq!(session.tracks.len(), 1);
        let track = &session.tracks[0];
        assert_eq!(track.name, "Guitar loop");
        assert_eq!(track.playback_mode.active_layer(), Some(0));
        let phrase = &session.phrases[&imported.phrase];
        assert_eq!((phrase.length_bars, phrase.bpm), (4, 100.0));
        // No session-wide clock edits: Card takes keep their own timing.
        assert_eq!(session.time_signature, TimeSignature::new(4, 4));
        let link = loops.links().active_guitar().unwrap();
        assert_eq!(link.phrase, imported.phrase);
        assert!((link.timing.seconds.unwrap() - 370_688.0 / 44_100.0).abs() < 1e-9);
        let media = loops.media().get(&phrase.media).unwrap();
        assert_eq!(media.samples.len(), 370_688);
        assert!(
            imported
                .notice()
                .starts_with("Guitar loop in Hocket: take 1")
        );

        // A second take lands as a new, selected layer at its own clock.
        let second = import(&mut loops, &guitar_take(dir.path(), 160, (4, 8), 8), 20).unwrap();
        assert_eq!((second.layer, second.bars), (1, 8));
        assert!((second.bars_held() - 8.0).abs() <= 256.0 / 44_100.0 / 1.5);
        let session = &loops.bundle().session;
        assert_eq!(session.tracks[0].layers.len(), 2);
        assert_eq!(session.tracks[0].playback_mode.active_layer(), Some(1));
        assert_eq!(session.phrases[&imported.phrase].length_bars, 4, "kept");
    }

    #[test]
    fn a_loop_that_does_not_fit_is_refused_and_nothing_is_added() {
        let dir = tempfile::tempdir().unwrap();
        let mut loops = HostedRecorder::default();
        let mut take = guitar_take(dir.path(), 120, (4, 4), 4);
        take.bars = 300;
        assert!(
            import(&mut loops, &take, 1)
                .unwrap_err()
                .contains("300 bars")
        );
        take.bars = 4;
        std::fs::write(&take.path, b"not a wav").unwrap();
        assert!(import(&mut loops, &take, 2).is_err());
        assert!(loops.bundle().session.phrases.is_empty());
        assert!(loops.links().is_empty());
    }
}

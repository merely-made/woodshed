pub mod alignment;
pub mod buffer;
pub mod calibration;
pub mod capture;
pub mod click;
pub mod meter;
pub mod onset;
pub mod stretch;
pub mod timing;
pub mod waveform;

pub use buffer::{apply_gain, normalize, reverse};
pub use calibration::{MATCH_WINDOW, count_matches, estimate_latency_from_pairs};
pub use click::{
    click_sample, frames_per_bar, frames_per_beat, render_click_bar, render_click_bar_in_meter,
};
pub use meter::{MeterBallistics, MeterReading, PeakMeterSmoother};
pub use onset::{OnsetDetector, estimate_bpm};
pub use stretch::{MAX_RATIO, MIN_RATIO, Stretcher};
pub use waveform::{WaveformPeak, min_max_peaks};

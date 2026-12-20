use std::ops::Sub;
use std::time::Duration;

pub trait Moment: Copy + PartialOrd + Sub<Self, Output = Duration> {}
impl<T: Copy + PartialOrd + Sub<T, Output = Duration>> Moment for T {}

pub const MATCH_WINDOW: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LatencyEstimate {
    pub latency: Option<Duration>,
    pub matched_pairs: usize,
}

pub fn estimate_latency_and_count<M: Moment>(
    expected_clicks: &[M],
    detected_onsets: &[M],
    minimum_pairs: usize,
) -> LatencyEstimate {
    let mut deltas_ms: Vec<f32> = Vec::new();
    for &expected in expected_clicks {
        let mut best: Option<(f32, f32)> = None;
        for &onset in detected_onsets {
            let signed_delta_ms = if onset >= expected {
                (onset - expected).as_secs_f32() * 1000.0
            } else {
                -((expected - onset).as_secs_f32() * 1000.0)
            };
            let abs = signed_delta_ms.abs();
            if abs > MATCH_WINDOW.as_secs_f32() * 1000.0 {
                continue;
            }
            match best {
                Some((a, _)) if a <= abs => {},
                _ => best = Some((abs, signed_delta_ms)),
            }
        }
        if let Some((_, signed)) = best {
            if signed >= 0.0 {
                deltas_ms.push(signed);
            }
        }
    }
    let matched_pairs = deltas_ms.len();
    if matched_pairs == 0 || matched_pairs < minimum_pairs {
        return LatencyEstimate {
            latency: None,
            matched_pairs,
        };
    }
    deltas_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median_ms = deltas_ms[matched_pairs / 2];
    LatencyEstimate {
        latency: Some(Duration::from_secs_f32(median_ms / 1000.0)),
        matched_pairs,
    }
}

pub fn estimate_latency_from_pairs<M: Moment>(
    expected_clicks: &[M],
    detected_onsets: &[M],
    minimum_pairs: usize,
) -> Option<Duration> {
    estimate_latency_and_count(expected_clicks, detected_onsets, minimum_pairs).latency
}

pub fn count_matches<M: Moment>(clicks: &[M], onsets: &[M]) -> usize {
    estimate_latency_and_count(clicks, onsets, 0).matched_pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn estimate_latency_finds_median() {
        let now = Instant::now();
        let clicks: Vec<Instant> = (0..4).map(|i| now + ms(1000 * i as u64)).collect();
        let onsets: Vec<Instant> = clicks.iter().map(|&c| c + ms(50)).collect();
        let latency = estimate_latency_from_pairs(&clicks, &onsets, 3).unwrap();
        let ms_value = latency.as_secs_f32() * 1000.0;
        assert!((ms_value - 50.0).abs() < 5.0, "got {ms_value} ms");
    }

    #[test]
    fn estimate_latency_rejects_outliers_via_median() {
        let now = Instant::now();
        let clicks: Vec<Instant> = (0..5).map(|i| now + ms(1000 * i as u64)).collect();
        let mut onsets: Vec<Instant> = clicks.iter().take(4).map(|&c| c + ms(40)).collect();
        onsets.push(clicks[4] + ms(150));
        let latency = estimate_latency_from_pairs(&clicks, &onsets, 3).unwrap();
        let ms_value = latency.as_secs_f32() * 1000.0;
        assert!((ms_value - 40.0).abs() < 5.0, "got {ms_value} ms");
    }

    #[test]
    fn estimate_latency_drops_onsets_outside_match_window() {
        let now = Instant::now();
        let clicks: Vec<Instant> = (0..4).map(|i| now + ms(1000 * i as u64)).collect();
        let onsets: Vec<Instant> = clicks.iter().map(|&c| c + ms(500)).collect();
        assert!(estimate_latency_from_pairs(&clicks, &onsets, 2).is_none());
    }

    #[test]
    fn estimate_latency_returns_none_below_minimum_pairs() {
        let now = Instant::now();
        let clicks: Vec<Instant> = (0..6).map(|i| now + ms(1000 * i as u64)).collect();
        let onsets = vec![clicks[2] + ms(30)];
        assert!(estimate_latency_from_pairs(&clicks, &onsets, 3).is_none());
    }

    #[test]
    fn estimate_latency_filters_negative_offsets() {
        let now = Instant::now();
        let clicks: Vec<Instant> = (0..4).map(|i| now + ms(1000 * i as u64)).collect();
        let onsets: Vec<Instant> = clicks.iter().map(|&c| c - ms(20)).collect();
        assert!(estimate_latency_from_pairs(&clicks, &onsets, 2).is_none());
    }

    #[test]
    fn count_matches_includes_only_within_window() {
        let now = Instant::now();
        let clicks: Vec<Instant> = (0..4).map(|i| now + ms(1000 * i as u64)).collect();
        let onsets = vec![
            clicks[0] + ms(40),
            clicks[1] + ms(60),
            clicks[2] + ms(500),
        ];
        assert_eq!(count_matches(&clicks, &onsets), 2);
    }

    #[test]
    fn nearest_negative_pair_is_not_replaced_by_a_later_positive_pair() {
        let click = Instant::now();
        let onsets = [click - ms(20), click + ms(30)];
        let result = estimate_latency_and_count(&[click], &onsets, 0);
        assert_eq!(result.matched_pairs, 0);
        assert_eq!(result.latency, None);
        assert_eq!(count_matches(&[click], &onsets), 0);
    }

    #[test]
    fn zero_offset_and_match_window_boundary_are_admitted() {
        let now = Instant::now();
        let clicks = [now, now + ms(1000)];
        let onsets = [clicks[0], clicks[1] + MATCH_WINDOW];
        let result = estimate_latency_and_count(&clicks, &onsets, 2);
        assert_eq!(result.matched_pairs, 2);
        let latency_ms = result.latency.unwrap().as_secs_f32() * 1000.0;
        assert!((latency_ms - MATCH_WINDOW.as_secs_f32() * 1000.0).abs() < 0.01);
    }

    #[test]
    fn pairing_result_reports_support_when_insufficient_or_empty() {
        let click = Instant::now();
        let one_pair = estimate_latency_and_count(&[click, click + ms(1000)], &[click], 2);
        assert_eq!(
            one_pair,
            LatencyEstimate {
                latency: None,
                matched_pairs: 1
            }
        );
        let no_pairs = estimate_latency_and_count(&[click], &[click + ms(500)], 1);
        assert_eq!(
            no_pairs,
            LatencyEstimate {
                latency: None,
                matched_pairs: 0
            }
        );
    }
}

//! Windows effect timing in the same 100ns timebase as decoded frames.

pub(super) fn ticks(seconds: f64) -> i64 {
    (seconds * 10_000_000.0).round() as i64
}

pub(super) struct EffectTime {
    boundaries: [i64; 4],
}

impl EffectTime {
    pub(super) fn new(start: f64, end: f64, transition: f64) -> Self {
        let ramp = transition.min((end - start) / 2.0);
        Self {
            boundaries: [
                ticks(start),
                ticks(start + ramp),
                ticks(end - ramp),
                ticks(end),
            ],
        }
    }

    pub(super) fn boundaries(&self) -> [i64; 4] {
        self.boundaries
    }

    pub(super) fn contains(&self, timestamp: i64) -> bool {
        let [start, _, _, end] = self.boundaries;
        timestamp >= start && timestamp < end
    }

    pub(super) fn is_animating(&self, timestamp: i64) -> bool {
        let [_, enter_end, exit_start, _] = self.boundaries;
        self.contains(timestamp) && (timestamp < enter_end || timestamp >= exit_start)
    }

    pub(super) fn eased_progress(&self, timestamp: i64) -> f64 {
        if !self.contains(timestamp) {
            return 0.0;
        }
        let [start, enter_end, exit_start, end] = self.boundaries;
        // Quantize the endpoints, not just the sample time. Otherwise a held
        // VFR frame can miss a ramp or retain a fractional opacity at its edge.
        let entering = if enter_end > start {
            (timestamp - start) as f64 / (enter_end - start) as f64
        } else {
            1.0
        };
        let leaving = if end > exit_start {
            (end - timestamp) as f64 / (end - exit_start) as f64
        } else {
            1.0
        };
        let progress = entering.min(leaving).clamp(0.0, 1.0);
        progress * progress * (3.0 - 2.0 * progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_effect_edges_use_the_same_half_open_ticks_as_frame_splits() {
        for boundary in [10.0 / 30.0, 0.1 + 0.2, 20.0 / 30.0] {
            let starting = EffectTime::new(boundary, 2.0, 0.0);
            let ending = EffectTime::new(0.0, boundary, 0.0);
            let timestamp = ticks(boundary);
            assert!(!starting.contains(timestamp - 1));
            assert!(starting.contains(timestamp));
            assert!(ending.contains(timestamp - 1));
            assert!(!ending.contains(timestamp));
        }
    }

    #[test]
    fn static_effect_splits_a_long_held_vfr_frame_at_rounded_edges() {
        for start in [10.0 / 30.0, 0.1 + 0.2] {
            let timing = EffectTime::new(start, start + 1.0, 0.0);
            let mut boundaries = vec![0, ticks(2.0)];
            boundaries.extend(timing.boundaries());
            boundaries.sort_unstable();
            boundaries.dedup();
            let spans: Vec<_> = boundaries
                .windows(2)
                .map(|span| {
                    assert!(!timing.is_animating(span[0]));
                    (span[0], span[1], timing.contains(span[0]))
                })
                .collect();
            assert_eq!(
                spans,
                vec![
                    (0, ticks(start), false),
                    (ticks(start), ticks(start + 1.0), true),
                    (ticks(start + 1.0), ticks(2.0), false),
                ]
            );
        }
    }

    #[test]
    fn rounded_ramp_edges_start_and_stop_sampling_at_split_ticks() {
        let timing = EffectTime::new(0.0, 2.0, 2.0 / 3.0);
        let [start, enter_end, exit_start, end] = timing.boundaries();
        assert!(timing.is_animating(start));
        assert!(timing.is_animating(enter_end - 1));
        assert!(!timing.is_animating(enter_end));
        assert!(!timing.is_animating(exit_start - 1));
        assert!(timing.is_animating(exit_start));
        assert!(timing.is_animating(end - 1));
        assert!(!timing.is_animating(end));
        assert_eq!(timing.eased_progress(start), 0.0);
        assert_eq!(timing.eased_progress(enter_end), 1.0);
        assert_eq!(timing.eased_progress(exit_start), 1.0);
        assert_eq!(timing.eased_progress(end), 0.0);
    }

    #[test]
    fn held_vfr_exit_ramp_gets_intermediate_fade_samples() {
        let timing = EffectTime::new(0.0, 2.0, 2.0 / 3.0);
        let [_, _, exit_start, end] = timing.boundaries();
        let mut timestamp = exit_start;
        let mut samples = Vec::new();
        while timestamp < end {
            samples.push(timing.eased_progress(timestamp));
            timestamp = if timing.is_animating(timestamp) {
                (timestamp + 333_333).min(end)
            } else {
                end
            };
        }
        assert!(samples.len() > 2);
        assert_eq!(samples[0], 1.0);
        assert!(samples.windows(2).all(|pair| pair[0] > pair[1]));
        assert!(samples.last().unwrap() < &0.01);
    }

    #[test]
    fn easing_uses_quantized_endpoints_and_remains_symmetric() {
        let timing = EffectTime::new(0.1 + 0.2, 2.0, 0.2);
        let [start, enter_end, exit_start, end] = timing.boundaries();
        assert_eq!(timing.eased_progress(start), 0.0);
        assert_eq!(timing.eased_progress((start + enter_end) / 2), 0.5);
        assert_eq!(timing.eased_progress(enter_end), 1.0);
        assert_eq!(timing.eased_progress(exit_start), 1.0);
        assert_eq!(timing.eased_progress((exit_start + end) / 2), 0.5);
        assert_eq!(timing.eased_progress(end), 0.0);
    }

    #[test]
    fn zero_and_sub_tick_ramps_do_not_animate_or_divide_by_zero() {
        for transition in [0.0, 0.000_000_001] {
            let timing = EffectTime::new(0.3, 1.0, transition);
            for timestamp in [ticks(0.3), ticks(0.5), ticks(1.0) - 1] {
                assert!(timing.contains(timestamp));
                assert!(!timing.is_animating(timestamp));
                assert_eq!(timing.eased_progress(timestamp), 1.0);
            }
            assert!(!timing.contains(ticks(1.0)));
        }
        let collapsed = EffectTime::new(0.3, 0.300_000_001, 1.0);
        assert!(!collapsed.contains(ticks(0.3)));
        assert!(!collapsed.is_animating(ticks(0.3)));
        assert_eq!(collapsed.eased_progress(ticks(0.3)), 0.0);
    }

    #[test]
    fn ramps_are_still_clamped_to_half_the_effect_duration() {
        let timing = EffectTime::new(1.0, 2.0, 2.0);
        assert_eq!(
            timing.boundaries(),
            [10_000_000, 15_000_000, 15_000_000, 20_000_000]
        );
        assert_eq!(timing.eased_progress(12_500_000), 0.5);
        assert_eq!(timing.eased_progress(15_000_000), 1.0);
        assert_eq!(timing.eased_progress(17_500_000), 0.5);
    }
}

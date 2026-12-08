//! How a touch scroll carries on after the finger lifts.
//!
//! The release velocity is estimated as Android's `VelocityTracker` does (a
//! least-squares fit over the last 100 ms of movement, nothing if the finger
//! had stopped), and the fling then follows Android's `OverScroller` spline:
//! its duration and distance follow from the velocity, and its position is a
//! function of the time since release. Each frame moves to where the fling is
//! at that frame's time, so an uneven frame does not make an uneven step.

use std::sync::OnceLock;

/// `ln(0.78) / ln(0.9)`: how fast the spline decelerates (Android's `DECELERATION_RATE`).
const DECELERATION_RATE: f64 = 2.358_201_815_9;
/// Where the spline turns from its start to its tail.
const INFLEXION: f64 = 0.35;
const START_TENSION: f64 = 0.5;
const END_TENSION: f64 = 1.0;
/// `ViewConfiguration.getScrollFriction()`
const FRICTION: f64 = 0.015;
/// Android's physical coefficient (earth's gravity in inches, an empirical 0.84),
/// for CSS pixels, of which there are 160 an inch as there are of Android's dp.
const PHYSICAL_COEFF: f64 = 9.806_65 * 39.37 * 160.0 * 0.84;
/// Below this release speed (px/ms) there is no fling; above it the speed is capped
/// (Android's 50 and 8000 dp/s).
const MIN_VELOCITY: f64 = 0.05;
const MAX_VELOCITY: f64 = 8.0;

/// How much of the movement before release the velocity is fitted to, and how long the
/// finger must have been still before release for there to be no fling.
const VELOCITY_HORIZON_MS: f64 = 100.0;
const ASSUME_STOPPED_MS: f64 = 40.0;

const SPLINE_SAMPLES: usize = 100;

/// The share of a fling's distance covered at each hundredth of its duration.
fn spline_position() -> &'static [f64; SPLINE_SAMPLES + 1] {
    static TABLE: OnceLock<[f64; SPLINE_SAMPLES + 1]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let p1 = START_TENSION * INFLEXION;
        let p2 = 1.0 - END_TENSION * (1.0 - INFLEXION);
        let mut table = [0.0; SPLINE_SAMPLES + 1];
        let mut x_min = 0.0;
        for (i, entry) in table.iter_mut().enumerate().take(SPLINE_SAMPLES) {
            let alpha = i as f64 / SPLINE_SAMPLES as f64;
            let mut x_max = 1.0;
            let (mut x, mut coef);
            loop {
                x = x_min + (x_max - x_min) / 2.0;
                coef = 3.0 * x * (1.0 - x);
                let tx = coef * ((1.0 - x) * p1 + x * p2) + x * x * x;
                if (tx - alpha).abs() < 1e-5 {
                    break;
                }
                if tx > alpha {
                    x_max = x;
                } else {
                    x_min = x;
                }
            }
            *entry = coef * ((1.0 - x) * START_TENSION + x) + x * x * x;
        }
        table[SPLINE_SAMPLES] = 1.0;
        table
    })
}

/// A fling under way: where it started, which way it goes, how far and for how long.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FlingState {
    pub(crate) target: crate::NodeId,
    /// The release velocity, in px/ms, the way the finger moved
    pub(crate) x_velocity: f64,
    pub(crate) y_velocity: f64,
    start_time: f64,
    duration: f64,
    /// The whole distance, in px
    distance: f64,
    /// How far it has moved so far
    travelled: f64,
}

impl FlingState {
    /// A fling at the release velocity (px/ms, the way the finger moved), or none if it
    /// is too slow to fling.
    pub(crate) fn new(
        target: crate::NodeId,
        start_time: f64,
        x_velocity: f64,
        y_velocity: f64,
    ) -> Option<Self> {
        let speed = x_velocity.hypot(y_velocity);
        if !speed.is_finite() || speed < MIN_VELOCITY {
            return None;
        }
        let capped = speed.min(MAX_VELOCITY);
        let scale = capped / speed;
        // Android's spline, in px/s
        let l = (INFLEXION * capped * 1000.0 / (FRICTION * PHYSICAL_COEFF)).ln();
        let decel_minus_one = DECELERATION_RATE - 1.0;
        let duration = 1000.0 * (l / decel_minus_one).exp();
        let distance = FRICTION * PHYSICAL_COEFF * (DECELERATION_RATE / decel_minus_one * l).exp();
        Some(Self {
            target,
            x_velocity: x_velocity * scale,
            y_velocity: y_velocity * scale,
            start_time,
            duration,
            distance,
            travelled: 0.0,
        })
    }

    /// The whole move, in px, the way the finger moved
    pub(crate) fn total(&self) -> (f64, f64) {
        let speed = self.x_velocity.hypot(self.y_velocity);
        (
            self.distance * self.x_velocity / speed,
            self.distance * self.y_velocity / speed,
        )
    }

    /// The fling's whole duration, in ms
    #[cfg(test)]
    pub(crate) fn duration(&self) -> f64 {
        self.duration
    }

    /// How far along its path the fling is at `time`
    fn travelled_at(&self, time: f64) -> f64 {
        let t = ((time - self.start_time) / self.duration).clamp(0.0, 1.0);
        let table = spline_position();
        let index = ((SPLINE_SAMPLES as f64 * t) as usize).min(SPLINE_SAMPLES - 1);
        let t_inf = index as f64 / SPLINE_SAMPLES as f64;
        let t_sup = (index + 1) as f64 / SPLINE_SAMPLES as f64;
        let (d_inf, d_sup) = (table[index], table[index + 1]);
        let share = d_inf + (t - t_inf) * (d_sup - d_inf) / (t_sup - t_inf);
        share * self.distance
    }

    /// The step to take at `time` (px, the way the finger moved), and whether the fling
    /// is then over.
    pub(crate) fn advance(&mut self, time: f64) -> ((f64, f64), bool) {
        let travelled = self.travelled_at(time);
        let step = travelled - self.travelled;
        self.travelled = travelled;
        let speed = self.x_velocity.hypot(self.y_velocity);
        let done = time - self.start_time >= self.duration;
        (
            (
                step * self.x_velocity / speed,
                step * self.y_velocity / speed,
            ),
            done,
        )
    }
}

/// The finger's positions (px, from where the pan started) and when it was there, for
/// the release velocity.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct VelocityTracker {
    samples: std::collections::VecDeque<(f64, f64, f64)>,
}

impl VelocityTracker {
    /// The finger is at (`x`, `y`) at `time` (ms)
    pub(crate) fn add(&mut self, time: f64, x: f64, y: f64) {
        // Moves handled together (stamped when handled, not when they happened) are one
        // sample: the last says where the finger got to.
        if let Some(last) = self.samples.back_mut()
            && time - last.0 < 0.5
        {
            *last = (last.0.max(time), x, y);
        } else {
            self.samples.push_back((time, x, y));
        }
        while self
            .samples
            .front()
            .is_some_and(|first| time - first.0 > VELOCITY_HORIZON_MS)
        {
            self.samples.pop_front();
        }
    }

    /// The velocity (px/ms) at release at `time`, or zero if the finger had stopped
    pub(crate) fn velocity(&self, time: f64) -> (f64, f64) {
        let Some(&(last, ..)) = self.samples.back() else {
            return (0.0, 0.0);
        };
        if time - last > ASSUME_STOPPED_MS || self.samples.len() < 2 {
            return (0.0, 0.0);
        }
        let points: Vec<(f64, f64, f64)> = self
            .samples
            .iter()
            .map(|&(t, x, y)| (t - last, x, y))
            .collect();
        (
            slope_at_zero(points.iter().map(|&(t, x, _)| (t, x))),
            slope_at_zero(points.iter().map(|&(t, _, y)| (t, y))),
        )
    }
}

/// The derivative at t = 0 of the least-squares quadratic through `points`, as
/// Android's `LSQ2` velocity strategy fits it; a line through fewer than four, which
/// a quadratic would fit exactly, noise and all.
fn slope_at_zero(points: impl Iterator<Item = (f64, f64)> + Clone) -> f64 {
    let n = points.clone().count() as f64;
    let (mut st, mut st2, mut st3, mut st4) = (0.0, 0.0, 0.0, 0.0);
    let (mut sx, mut stx, mut st2x) = (0.0, 0.0, 0.0);
    for (t, x) in points {
        st += t;
        st2 += t * t;
        st3 += t * t * t;
        st4 += t * t * t * t;
        sx += x;
        stx += t * x;
        st2x += t * t * x;
    }
    let linear = || {
        let denominator = n * st2 - st * st;
        if denominator.abs() < 1e-9 {
            0.0
        } else {
            (n * stx - st * sx) / denominator
        }
    };
    if n < 4.0 {
        return linear();
    }
    // Normal equations for x = a + b t + c t², solved for b by Cramer's rule
    let det =
        n * (st2 * st4 - st3 * st3) - st * (st * st4 - st3 * st2) + st2 * (st * st3 - st2 * st2);
    if det.abs() < 1e-9 {
        return linear();
    }
    let det_b =
        n * (stx * st4 - st3 * st2x) - sx * (st * st4 - st3 * st2) + st2 * (st * st2x - stx * st2);
    det_b / det
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> crate::NodeId {
        crate::NodeId::default()
    }

    #[test]
    fn a_fling_lasts_and_travels_as_on_android() {
        // 3000 dp/s on Android: about 1.25 s and 1300 dp
        let fling = FlingState::new(node(), 0.0, 0.0, 3.0).unwrap();
        assert!(
            (fling.duration() - 1247.0).abs() < 5.0,
            "{}",
            fling.duration()
        );
        let (_, dy) = fling.total();
        assert!((dy - 1309.0).abs() < 5.0, "{dy}");
        // Too slow to fling
        assert!(FlingState::new(node(), 0.0, 0.0, 0.01).is_none());
    }

    #[test]
    fn steps_follow_time_not_frames() {
        let mut even = FlingState::new(node(), 0.0, 0.0, 2.0).unwrap();
        let mut uneven = even.clone();
        let mut even_total = 0.0;
        for frame in 1..=30 {
            even_total += even.advance(frame as f64 * 16.0).0.1;
        }
        // The same half second in two, then many, uneven frames ends at the same place
        let mut uneven_total = uneven.advance(37.0).0.1 + uneven.advance(250.0).0.1;
        for time in [260.0, 301.0, 480.0] {
            uneven_total += uneven.advance(time).0.1;
        }
        assert!((even_total - uneven_total).abs() < 1e-9);
        // It starts at about the release speed, and slows
        let mut fresh = FlingState::new(node(), 0.0, 0.0, 2.0).unwrap();
        let first = fresh.advance(10.0).0.1 / 10.0;
        assert!((1.6..2.4).contains(&first), "{first}");
        let later = fresh.advance(510.0).0.1 / 500.0;
        assert!(later < first);
        let ((_, _), done) = fresh.advance(fresh.duration() + 1.0);
        assert!(done);
    }

    #[test]
    fn the_release_velocity_is_fitted_and_ignores_a_stop() {
        let mut tracker = VelocityTracker::default();
        // 1.5 px/ms, sampled every 8 ms
        for i in 0..12 {
            let t = i as f64 * 8.0;
            tracker.add(t, 0.0, 1.5 * t);
        }
        let (_, vy) = tracker.velocity(88.0);
        assert!((vy - 1.5).abs() < 1e-6, "{vy}");
        // Released 60 ms after the last move: the finger had stopped
        assert_eq!(tracker.velocity(148.0), (0.0, 0.0));
        // Moves handled in one go (a frame was being drawn) count as one sample, at the
        // last position: 1 px/ms, with every other move held back a few milliseconds
        let mut batched = VelocityTracker::default();
        for (t, y) in [
            (0.0, 0.0),
            (8.0, 8.0),
            (20.0, 16.0),
            (20.2, 24.0),
            (32.0, 32.0),
            (40.0, 40.0),
        ] {
            batched.add(t, 0.0, y);
        }
        let (_, vy) = batched.velocity(40.0);
        // Stamped when handled, a batch reads as a jump: the fit is off by about a
        // quarter here. Android's own event times would remove this (winit drops them).
        assert!((0.6..1.3).contains(&vy), "{vy}");
    }
}

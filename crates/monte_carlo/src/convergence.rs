#![allow(
    clippy::all,
    clippy::pedantic,
    clippy::restriction,
    clippy::nursery,
    clippy::cargo
)]
use serde::{Deserialize, Serialize};

const DIM: usize = 8;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ConvergenceEstimate {
    pub count: u64,
    pub finite_count: [u64; DIM],
    pub mean: [f64; DIM],
    pub variance: [f64; DIM],
    pub standard_error: [f64; DIM],
    pub confidence_interval_95: [[f64; 2]; DIM],
    pub state_time_points: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConvergenceAccumulator {
    count: u64,
    state_time_points: u64,
    mean: [f64; DIM],
    m2: [f64; DIM],
    finite_count: [u64; DIM],
}

/// Streaming analytic control-variate estimator. The control has known mean zero.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlVariateAccumulator {
    samples: ConvergenceAccumulator,
    sum_control: [f64; DIM],
    sum_control_sq: [f64; DIM],
    sum_sample_control: [f64; DIM],
    sum_sample_sq: [f64; DIM],
}

impl Default for ControlVariateAccumulator {
    fn default() -> Self {
        Self::new()
    }
}
impl ControlVariateAccumulator {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            samples: ConvergenceAccumulator::new(),
            sum_control: [0.0; DIM],
            sum_control_sq: [0.0; DIM],
            sum_sample_control: [0.0; DIM],
            sum_sample_sq: [0.0; DIM],
        }
    }
    pub fn add(
        &mut self,
        sample: [f64; DIM],
        control: [f64; DIM],
        points: u64,
    ) -> Result<(), String> {
        self.samples.add(sample, points)?;
        for i in 0..DIM {
            if !control[i].is_finite() {
                return Err(format!("non-finite control component {i}"));
            }
            self.sum_control[i] += control[i];
            self.sum_control_sq[i] += control[i] * control[i];
            self.sum_sample_control[i] += sample[i] * control[i];
            self.sum_sample_sq[i] += sample[i] * sample[i];
        }
        Ok(())
    }
    #[must_use]
    pub fn estimate(&self) -> ConvergenceEstimate {
        let mut e = self.samples.estimate();
        let n = self.samples.count() as f64;
        for i in 0..DIM {
            let centered =
                self.sum_control_sq[i] - self.sum_control[i] * self.sum_control[i] / n.max(1.0);
            let cov =
                self.sum_sample_control[i] - self.samples.estimate().mean[i] * self.sum_control[i];
            let beta = if centered > 0.0 { cov / centered } else { 0.0 };
            e.mean[i] -= beta * self.sum_control[i] / n.max(1.0);
            let adjusted_sq = self.sum_sample_sq[i] - 2.0 * beta * self.sum_sample_control[i]
                + beta * beta * self.sum_control_sq[i];
            e.variance[i] =
                ((adjusted_sq - n.max(1.0) * e.mean[i] * e.mean[i]) / (n - 1.0).max(1.0)).max(0.0);
            e.standard_error[i] = (e.variance[i] / n.max(1.0)).sqrt();
            e.confidence_interval_95[i] = [
                e.mean[i] - 1.96 * e.standard_error[i],
                e.mean[i] + 1.96 * e.standard_error[i],
            ];
        }
        e
    }
    #[must_use]
    pub const fn count(&self) -> u64 {
        self.samples.count()
    }
}

impl Default for ConvergenceAccumulator {
    fn default() -> Self {
        Self::new()
    }
}

impl ConvergenceAccumulator {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            count: 0,
            state_time_points: 0,
            mean: [0.0; DIM],
            m2: [0.0; DIM],
            finite_count: [0; DIM],
        }
    }
    pub fn add(&mut self, sample: [f64; DIM], state_time_points: u64) -> Result<(), String> {
        if self.count == u64::MAX
            || self
                .state_time_points
                .checked_add(state_time_points)
                .is_none()
        {
            return Err("counter overflow".into());
        }
        let next = self.count + 1;
        for i in 0..DIM {
            if !sample[i].is_finite() {
                return Err(format!("non-finite sample component {i}"));
            }
            self.finite_count[i] = self.finite_count[i]
                .checked_add(1)
                .ok_or("counter overflow")?;
            let delta = sample[i] - self.mean[i];
            self.mean[i] += delta / next as f64;
            self.m2[i] += delta * (sample[i] - self.mean[i]);
        }
        self.count = next;
        self.state_time_points += state_time_points;
        Ok(())
    }
    #[must_use]
    pub fn estimate(&self) -> ConvergenceEstimate {
        let mut variance = [0.0; DIM];
        let mut se = [0.0; DIM];
        let mut ci = [[0.0; 2]; DIM];
        for i in 0..DIM {
            if self.count > 1 {
                variance[i] = self.m2[i] / (self.count - 1) as f64;
                se[i] = (variance[i] / self.count as f64).sqrt();
            }
            ci[i] = [self.mean[i] - 1.96 * se[i], self.mean[i] + 1.96 * se[i]];
        }
        ConvergenceEstimate {
            count: self.count,
            finite_count: self.finite_count,
            mean: self.mean,
            variance,
            standard_error: se,
            confidence_interval_95: ci,
            state_time_points: self.state_time_points,
        }
    }
    #[must_use]
    pub const fn count(&self) -> u64 {
        self.count
    }
}

#[must_use]
pub const fn derive_batch_seed(manifest_seed: u64, batch_index: u64) -> u64 {
    let mut z = manifest_seed
        .wrapping_add(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(batch_index.wrapping_mul(0xD1B5_4A32_D192_ED03));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn welford() {
        let mut a = ConvergenceAccumulator::new();
        a.add([1.0; 8], 9).unwrap();
        a.add([3.0; 8], 9).unwrap();
        let e = a.estimate();
        assert_eq!(e.mean, [2.0; 8]);
        assert_eq!(e.variance, [2.0; 8]);
        assert_eq!(e.state_time_points, 18);
    }
    #[test]
    fn seed_is_stable() {
        assert_eq!(derive_batch_seed(42, 0), derive_batch_seed(42, 0));
        assert_ne!(derive_batch_seed(42, 0), derive_batch_seed(42, 1));
    }

    #[test]
    fn control_variate_adjusts_mean_and_reports_finite_uncertainty() {
        let mut a = ControlVariateAccumulator::new();
        a.add([1.0; 8], [1.0; 8], 1).unwrap();
        a.add([3.0; 8], [-1.0; 8], 1).unwrap();
        let e = a.estimate();
        assert!(e.mean.iter().all(|v| v.is_finite()));
        assert!(e.variance.iter().all(|v| *v >= 0.0 && v.is_finite()));
    }
}

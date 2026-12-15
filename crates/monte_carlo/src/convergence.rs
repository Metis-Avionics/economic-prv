// Statistical accumulators intentionally use f64 arithmetic and bounded
// fixed-size indexing; these are the only numerical exceptions in this module.
#![allow(
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::missing_errors_doc,
    clippy::needless_range_loop,
    clippy::suboptimal_flops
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

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ConvergenceAccumulator {
    count: u64,
    state_time_points: u64,
    mean: [f64; DIM],
    m2: [f64; DIM],
    finite_count: [u64; DIM],
}

/// Streaming analytic control-variate estimator. The control has known mean zero.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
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

    /// Merges an independently computed batch in deterministic coordinator order.
    pub fn merge(&mut self, other: &Self) -> Result<(), String> {
        if other.count == 0 {
            return Ok(());
        }
        if self.count == 0 {
            *self = other.clone();
            return Ok(());
        }
        let left = self.count as f64;
        let right = other.count as f64;
        let total = self
            .count
            .checked_add(other.count)
            .ok_or("counter overflow")?;
        for i in 0..DIM {
            let delta = other.mean[i] - self.mean[i];
            self.m2[i] += other.m2[i] + delta * delta * left * right / total as f64;
            self.mean[i] += delta * right / total as f64;
            self.finite_count[i] = self.finite_count[i]
                .checked_add(other.finite_count[i])
                .ok_or("counter overflow")?;
        }
        self.count = total;
        self.state_time_points = self
            .state_time_points
            .checked_add(other.state_time_points)
            .ok_or("counter overflow")?;
        Ok(())
    }
}

/// Immutable result produced by one batch before the coordinator commits it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BatchResult {
    pub batch_index: u64,
    pub seed: u64,
    pub raw: ConvergenceAccumulator,
    pub control_variate: ControlVariateAccumulator,
    pub antithetic: ConvergenceAccumulator,
}

impl BatchResult {
    pub fn validate(&self, expected_index: u64, expected_seed: u64) -> Result<(), String> {
        if self.batch_index != expected_index {
            return Err("batch result out of order".into());
        }
        if self.seed != expected_seed {
            return Err("batch result seed mismatch".into());
        }
        Ok(())
    }
}

impl ControlVariateAccumulator {
    /// Merges an independently computed batch in coordinator order.
    pub fn merge(&mut self, other: &Self) -> Result<(), String> {
        self.samples.merge(&other.samples)?;
        for i in 0..DIM {
            self.sum_control[i] += other.sum_control[i];
            self.sum_control_sq[i] += other.sum_control_sq[i];
            self.sum_sample_control[i] += other.sum_sample_control[i];
            self.sum_sample_sq[i] += other.sum_sample_sq[i];
        }
        Ok(())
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

    #[test]
    fn batch_result_round_trips_and_merge_is_stable() {
        let mut left = ConvergenceAccumulator::new();
        let mut right = ConvergenceAccumulator::new();
        left.add([1.0; 8], 2).unwrap();
        right.add([3.0; 8], 2).unwrap();
        let mut merged = left.clone();
        merged.merge(&right).unwrap();
        let mut direct = ConvergenceAccumulator::new();
        direct.add([1.0; 8], 2).unwrap();
        direct.add([3.0; 8], 2).unwrap();
        assert_eq!(merged.estimate(), direct.estimate());
        let batch = BatchResult {
            batch_index: 2,
            seed: 9,
            raw: left,
            control_variate: ControlVariateAccumulator::new(),
            antithetic: right,
        };
        let bytes = serde_json::to_vec(&batch).unwrap();
        assert_eq!(
            serde_json::from_slice::<BatchResult>(&bytes).unwrap(),
            batch
        );
        assert!(batch.validate(2, 9).is_ok());
        assert!(batch.validate(1, 9).is_err());
    }
}

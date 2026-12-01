use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EventStudyConfig {
    pub leads: usize,
    pub lags: usize,
    pub placebo_dates: Vec<String>,
    pub pretrend_threshold: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyntheticControlConfig {
    pub donor_pool: Vec<String>,
    pub outcome: String,
    pub pre_periods: usize,
    pub post_periods: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CausalEstimate {
    pub outcome: String,
    pub estimate: f64,
    pub standard_error: Option<f64>,
    pub pretrend_passed: bool,
    pub donor_validated: bool,
    pub identification_failed: bool,
    pub caveat: String,
}

impl EventStudyConfig {
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.leads > 0
            && self.lags > 0
            && self.pretrend_threshold.is_finite()
            && self.pretrend_threshold >= 0.0
    }
}

impl SyntheticControlConfig {
    #[must_use]
    pub const fn valid(&self) -> bool {
        !self.outcome.is_empty()
            && !self.donor_pool.is_empty()
            && self.pre_periods > 0
            && self.post_periods > 0
    }
}

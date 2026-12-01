use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum PolicyStatus {
    Proposed,
    Announced,
    Enacted,
    Effective,
    Repealed,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum PolicyChannel {
    Immigration,
    LabourMarket,
    Housing,
    Fiscal,
    Monetary,
    Health,
    Energy,
    Pandemic,
    PublicServices,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PolicyEvent {
    pub id: String,
    pub status: PolicyStatus,
    pub announcement_date: Option<NaiveDate>,
    pub enactment_date: Option<NaiveDate>,
    pub effective_date: NaiveDate,
    pub implementation_lag_days: u32,
    pub affected_population: String,
    pub channels: Vec<PolicyChannel>,
    pub source_url: String,
    pub confidence: f64,
    pub outcomes: Vec<String>,
}

impl PolicyEvent {
    /// Validates ordering and confidence constraints before an event enters an experiment.
    ///
    /// # Errors
    ///
    /// Returns an explanatory error when confidence is outside `[0, 1]` or dates overlap
    /// inconsistently.
    pub fn validate(&self) -> Result<(), String> {
        if self.confidence.is_nan() || !(0.0..=1.0).contains(&self.confidence) {
            return Err("confidence must be between 0 and 1".into());
        }
        if self
            .announcement_date
            .is_some_and(|d| d > self.effective_date)
            || self.enactment_date.is_some_and(|d| d > self.effective_date)
        {
            return Err("policy dates must not follow the effective date".into());
        }
        Ok(())
    }
}

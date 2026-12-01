//! Provenance-first, monomorphic records for public-source economic evidence.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use daf_core as daf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Jurisdiction {
    Ireland,
    EuropeanUnion,
    International,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SourceKind {
    Statute,
    Regulation,
    GovernmentGuidance,
    StatisticalRelease,
    Research,
    Proposal,
    Journalism,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceRecord {
    pub id: String,
    pub title: String,
    pub publisher: String,
    pub url: String,
    pub jurisdiction: Jurisdiction,
    pub kind: SourceKind,
    pub published: NaiveDate,
    pub effective_from: Option<NaiveDate>,
    pub effective_to: Option<NaiveDate>,
    pub retrieved: NaiveDate,
    pub content_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PolicyObservation {
    pub source_id: String,
    pub variable: String,
    pub direction: f64,
    pub confidence: f64,
    pub mechanism: String,
}

/// Official Ireland-focused source inventory used by the initial policy model.
/// Dates are publication/retrieval metadata, not claims about causal effects.
#[must_use]
pub fn ireland_source_catalog() -> Vec<SourceRecord> {
    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap_or(NaiveDate::MIN)
    }
    vec![
        SourceRecord { id: "ie-dete-economic-migration".into(), title: "Economic Migration Policy".into(), publisher: "Department of Enterprise, Tourism and Employment".into(), url: "https://enterprise.gov.ie/en/what-we-do/workplace-and-skills/economic-migration-policy/".into(), jurisdiction: Jurisdiction::Ireland, kind: SourceKind::GovernmentGuidance, published: date(2025, 9, 2), effective_from: None, effective_to: None, retrieved: date(2026, 12, 1), content_hash: "catalog-only:verify-at-ingest".into() },
        SourceRecord { id: "ie-justice-work-in-ireland".into(), title: "Work and Immigration Requirements for Ireland".into(), publisher: "Department of Justice, Home Affairs and Migration".into(), url: "https://www.gov.ie/en/department-of-justice-home-affairs-and-migration/organisation-information/work-in-ireland/".into(), jurisdiction: Jurisdiction::Ireland, kind: SourceKind::GovernmentGuidance, published: date(2025, 9, 2), effective_from: None, effective_to: None, retrieved: date(2026, 12, 1), content_hash: "catalog-only:verify-at-ingest".into() },
        SourceRecord { id: "ie-si-17-2026".into(), title: "Immigration Act 2004 (Visas) (Amendment) Order 2026".into(), publisher: "Irish Statute Book".into(), url: "https://www.irishstatutebook.ie/eli/2026/si/17/made/en/pdf".into(), jurisdiction: Jurisdiction::Ireland, kind: SourceKind::Regulation, published: date(2026, 1, 23), effective_from: Some(date(2026, 2, 16)), effective_to: None, retrieved: date(2026, 12, 1), content_hash: "catalog-only:verify-at-ingest".into() },
        SourceRecord { id: "ie-dete-employment-bill-2026".into(), title: "Employment (Miscellaneous Provisions) Bill 2026 — General Scheme".into(), publisher: "Department of Enterprise, Tourism and Employment".into(), url: "https://enterprise.gov.ie/en/legislation/legislation-files/general-scheme-of-employment-miscellaneous-provisions-bill-2026.pdf".into(), jurisdiction: Jurisdiction::Ireland, kind: SourceKind::Research, published: date(2026, 11, 1), effective_from: None, effective_to: None, retrieved: date(2026, 12, 1), content_hash: "catalog-only:verify-at-ingest".into() },
    ]
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EvidenceError {
    #[error("confidence must be in [0, 1]")]
    InvalidConfidence,
    #[error("direction must be finite")]
    NonFiniteDirection,
}

impl PolicyObservation {
    /// Constructs a bounded evidence observation.
    ///
    /// # Errors
    ///
    /// Returns an error when the direction is non-finite or confidence is
    /// outside the closed interval `[0, 1]`.
    pub fn new(
        source_id: impl Into<String>,
        variable: impl Into<String>,
        direction: f64,
        confidence: f64,
        mechanism: impl Into<String>,
    ) -> Result<Self, EvidenceError> {
        if !direction.is_finite() {
            return Err(EvidenceError::NonFiniteDirection);
        }
        if !(0.0..=1.0).contains(&confidence) {
            return Err(EvidenceError::InvalidConfidence);
        }
        Ok(Self {
            source_id: source_id.into(),
            variable: variable.into(),
            direction,
            confidence,
            mechanism: mechanism.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observation_rejects_unbounded_confidence() {
        assert_eq!(
            PolicyObservation::new("x", "labour", 1.0, 1.1, "test"),
            Err(EvidenceError::InvalidConfidence)
        );
    }
}

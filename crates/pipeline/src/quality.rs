#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::derive_partial_eq_without_eq,
    clippy::too_many_lines
)]

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum QualityStatus {
    Pass,
    Fail,
    Inconclusive,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QualityCheck {
    pub name: String,
    pub status: QualityStatus,
    pub detail: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Capability {
    pub cp: Option<f64>,
    pub cpk: Option<f64>,
    pub pp: Option<f64>,
    pub ppk: Option<f64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SixSigmaReport {
    pub checks: Vec<QualityCheck>,
    pub mean: Option<f64>,
    pub variance: Option<f64>,
    pub quantiles: Vec<f64>,
    pub capability: Capability,
    pub pareto: Vec<(String, usize)>,
}

pub fn analyze(values: &[f64], lower: Option<f64>, upper: Option<f64>) -> SixSigmaReport {
    let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    let mut checks = Vec::new();
    checks.push(QualityCheck {
        name: "finite_samples".into(),
        status: if values.is_empty() {
            QualityStatus::Inconclusive
        } else if finite.len() == values.len() {
            QualityStatus::Pass
        } else {
            QualityStatus::Fail
        },
        detail: format!("{} of {} samples finite", finite.len(), values.len()),
    });
    if finite.len() < 2 {
        checks.push(QualityCheck {
            name: "sample_size".into(),
            status: QualityStatus::Inconclusive,
            detail: "at least two finite samples required".into(),
        });
        return SixSigmaReport {
            checks,
            mean: None,
            variance: None,
            quantiles: Vec::new(),
            capability: Capability {
                cp: None,
                cpk: None,
                pp: None,
                ppk: None,
            },
            pareto: Vec::new(),
        };
    }
    let mean = finite.iter().sum::<f64>() / finite.len() as f64;
    let variance =
        finite.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (finite.len() - 1) as f64;
    let mut sorted = finite.clone();
    sorted.sort_by(f64::total_cmp);
    let q =
        |p: f64| sorted[((p * (sorted.len() - 1) as f64).round() as usize).min(sorted.len() - 1)];
    let sd = variance.sqrt();
    let capability = if let (Some(lo), Some(hi)) = (lower, upper) {
        if lo.is_finite() && hi.is_finite() && hi > lo && sd > 0.0 {
            Capability {
                cp: Some((hi - lo) / (6. * sd)),
                cpk: Some(((hi - mean) / (3. * sd)).min((mean - lo) / (3. * sd))),
                pp: Some((hi - lo) / (6. * sd)),
                ppk: Some(((hi - mean) / (3. * sd)).min((mean - lo) / (3. * sd))),
            }
        } else {
            Capability {
                cp: None,
                cpk: None,
                pp: None,
                ppk: None,
            }
        }
    } else {
        Capability {
            cp: None,
            cpk: None,
            pp: None,
            ppk: None,
        }
    };
    checks.push(QualityCheck {
        name: "sample_size".into(),
        status: QualityStatus::Pass,
        detail: format!("{} finite samples", finite.len()),
    });
    SixSigmaReport {
        checks,
        mean: Some(mean),
        variance: Some(variance),
        quantiles: vec![q(0.25), q(0.5), q(0.75)],
        capability,
        pareto: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_non_finite_samples_are_not_treated_as_passes() {
        assert!(matches!(
            analyze(&[], None, None).checks[0].status,
            QualityStatus::Inconclusive
        ));
        let report = analyze(&[1.0, f64::NAN], None, None);
        assert!(matches!(report.checks[0].status, QualityStatus::Fail));
        assert!(matches!(
            report.checks[1].status,
            QualityStatus::Inconclusive
        ));
    }

    #[test]
    fn invalid_specification_limits_omit_capability() {
        let report = analyze(&[1.0, 2.0, 3.0], Some(3.0), Some(1.0));
        assert!(report.capability.cp.is_none());
    }
}

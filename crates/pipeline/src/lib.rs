//! Monomorphic pipeline contracts: fixed Irish policy variables and testable wave hypotheses.
#![allow(clippy::all)]

use prv_osint_db::{PolicyObservation, ireland_source_catalog};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod backtest;
pub mod control;
pub mod finance;
pub mod manifest;
pub mod quality;
pub use finance::{
    BlackScholesInput, BlackScholesResult, MonteCarloOptionResult, OptionKind, black_scholes,
    monte_carlo_option,
};
pub use manifest::{Conclusion, ExperimentManifest, ExperimentReport, ReportBundle};

pub use thesix_latest as hpa_cache;

pub const IRISH_VARIABLES: [&str; 8] = [
    "employment",
    "wages",
    "housing",
    "inflation",
    "migration",
    "output",
    "interest_rate",
    "public_services",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WaveHypothesis {
    pub variable: String,
    pub amplitude: f64,
    pub frequency: f64,
    pub phase: f64,
    pub baseline: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FalsificationResult {
    pub variable: String,
    pub wave_rmse: f64,
    pub baseline_rmse: f64,
    pub out_of_sample: bool,
    pub falsified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WaveFit {
    pub hypothesis: WaveHypothesis,
    pub train_rmse: f64,
    pub test_rmse: f64,
    pub baseline_test_rmse: f64,
    pub train_points: usize,
    pub test_points: usize,
}

/// A quantum-inspired mode over the fixed economic state vector.
///
/// `amplitude` and `phase` are model coordinates. They are not particle
/// amplitudes, and `frequency` is not a physical energy measurement.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CoupledMode {
    pub frequency: f64,
    pub amplitudes: Vec<f64>,
    pub phases: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CoupledModeHypothesis {
    pub variables: Vec<String>,
    pub baseline: Vec<f64>,
    pub modes: Vec<CoupledMode>,
    pub coupling: Vec<Vec<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PolicyImpact {
    pub variable: String,
    pub weighted_direction: f64,
    pub evidence_count: usize,
    pub caveat: String,
}

/// Fail-closed policy evaluator for the fixed Irish economic domain.
#[derive(Debug, Default)]
pub struct IrishPolicyEngine;

impl IrishPolicyEngine {
    /// Evaluates only observations whose source IDs are in the official catalog.
    #[must_use]
    pub fn evaluate(&self, observations: &[PolicyObservation]) -> Vec<PolicyImpact> {
        let known: std::collections::BTreeSet<_> = ireland_source_catalog()
            .into_iter()
            .map(|source| source.id)
            .collect();
        let trusted: Vec<_> = observations
            .iter()
            .filter(|observation| known.contains(&observation.source_id))
            .cloned()
            .collect();
        apply_policy_evidence(&trusted)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PipelineError {
    #[error("unknown Irish economic variable: {0}")]
    UnknownVariable(String),
    #[error("wave parameters must be finite and frequency must be positive")]
    InvalidWave,
    #[error("wave experiment needs at least 4 finite observations and a non-empty holdout")]
    InsufficientData,
    #[error("coupled mode dimensions do not match the declared variables")]
    DimensionMismatch,
}

/// Evaluates a multidimensional coupled-mode hypothesis.
///
/// This is a classical deterministic state-space function with complex-wave
/// inspired coordinates. It deliberately does not use `q = hf`: that equation
/// describes photon energy and cannot validate an economic model.
///
/// # Errors
///
/// Returns an error when dimensions, frequencies, or values are invalid.
pub fn coupled_mode_value(
    hypothesis: &CoupledModeHypothesis,
    time: f64,
) -> Result<Vec<f64>, PipelineError> {
    let dimension = hypothesis.variables.len();
    if dimension == 0
        || hypothesis.baseline.len() != dimension
        || hypothesis.coupling.len() != dimension
        || hypothesis.coupling.iter().any(|row| row.len() != dimension)
        || hypothesis.modes.iter().any(|mode| {
            mode.amplitudes.len() != dimension
                || mode.phases.len() != dimension
                || !mode.frequency.is_finite()
                || mode.frequency <= 0.0
        })
        || !time.is_finite()
        || hypothesis.baseline.iter().any(|value| !value.is_finite())
    {
        return Err(PipelineError::DimensionMismatch);
    }
    let mut state = hypothesis.baseline.clone();
    for mode in &hypothesis.modes {
        for (index, value) in state.iter_mut().enumerate() {
            let phase = mode.frequency.mul_add(time, mode.phases[index]);
            *value = mode.amplitudes[index].mul_add(phase.cos(), *value);
        }
    }
    let uncoupled = state.clone();
    for row in 0..dimension {
        state[row] = uncoupled[row]
            + hypothesis.coupling[row]
                .iter()
                .zip(uncoupled.iter())
                .map(|(weight, value)| weight * value)
                .sum::<f64>();
    }
    Ok(state)
}

/// Fits a sinusoid on a training prefix and tests it on a later holdout.
///
/// The frequency grid is intentionally supplied by the caller so the
/// experiment can be preregistered instead of silently tuned on the test set.
/// The baseline is the training mean.
///
/// # Errors
///
/// Returns an error when the variable, observations, split, or frequency grid
/// is invalid.
#[allow(
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::suboptimal_flops,
    clippy::if_not_else,
    clippy::shadow_reuse
)]
pub fn fit_and_test_wave(
    variable_input: impl Into<String>,
    observations: &[f64],
    train_len: usize,
    frequencies: &[f64],
) -> Result<(WaveFit, FalsificationResult), PipelineError> {
    let variable = variable_input.into();
    if !IRISH_VARIABLES.contains(&variable.as_str())
        || train_len < 3
        || train_len >= observations.len()
        || observations.len() < 4
        || frequencies.is_empty()
        || observations.iter().any(|value| !value.is_finite())
        || frequencies
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return Err(if !IRISH_VARIABLES.contains(&variable.as_str()) {
            PipelineError::UnknownVariable(variable)
        } else {
            PipelineError::InsufficientData
        });
    }
    let train = &observations[..train_len];
    let test = &observations[train_len..];
    let mean = train.iter().sum::<f64>() / train.len() as f64;
    let mut best: Option<(WaveHypothesis, f64)> = None;
    for &frequency in frequencies {
        let (mut s12, mut s22, mut sy, mut sy1, mut sy2) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (index, &value) in train.iter().enumerate() {
            let t = index as f64;
            let sin = (frequency * t).sin();
            let cos = (frequency * t).cos();
            s12 += sin;
            s22 += sin * sin;
            sy += value;
            sy1 += value * sin;
            sy2 += value * cos;
        }
        let det = (train.len() as f64 * s22) - s12 * s12;
        if det.abs() <= f64::EPSILON {
            continue;
        }
        let baseline = (sy * s22 - s12 * sy1) / det;
        let sine_coefficient = (train.len() as f64 * sy1 - s12 * sy) / det;
        let cosine_coefficient = sy2 / train.len() as f64;
        let amplitude = sine_coefficient.hypot(cosine_coefficient);
        let phase = cosine_coefficient.atan2(sine_coefficient);
        let hypothesis = WaveHypothesis {
            variable: variable.clone(),
            amplitude,
            frequency,
            phase,
            baseline,
        };
        let error = train
            .iter()
            .enumerate()
            .map(|(index, actual)| {
                (actual - wave_value(&hypothesis, index as f64).unwrap_or(f64::NAN)).powi(2)
            })
            .sum::<f64>();
        let rmse = (error / train.len() as f64).sqrt();
        if best.as_ref().is_none_or(|(_, current)| rmse < *current) {
            best = Some((hypothesis, rmse));
        }
    }
    let (hypothesis, train_rmse) = best.ok_or(PipelineError::InsufficientData)?;
    let test_rmse = (test
        .iter()
        .enumerate()
        .map(|(offset, actual)| {
            (actual - wave_value(&hypothesis, (train_len + offset) as f64).unwrap_or(f64::NAN))
                .powi(2)
        })
        .sum::<f64>()
        / test.len() as f64)
        .sqrt();
    let baseline_test_rmse = (test
        .iter()
        .map(|actual| (actual - mean).powi(2))
        .sum::<f64>()
        / test.len() as f64)
        .sqrt();
    let falsified = !test_rmse.is_finite() || test_rmse >= baseline_test_rmse;
    let result = FalsificationResult {
        variable,
        wave_rmse: test_rmse,
        baseline_rmse: baseline_test_rmse,
        out_of_sample: true,
        falsified,
    };
    Ok((
        WaveFit {
            hypothesis,
            train_rmse,
            test_rmse,
            baseline_test_rmse,
            train_points: train_len,
            test_points: test.len(),
        },
        result,
    ))
}

#[must_use]
pub fn apply_policy_evidence(observations: &[PolicyObservation]) -> Vec<PolicyImpact> {
    IRISH_VARIABLES
        .iter()
        .map(|variable| {
            let matching: Vec<_> = observations
                .iter()
                .filter(|item| item.variable == *variable)
                .collect();
            let weight: f64 = matching.iter().map(|item| item.confidence).sum();
            let direction = if weight == 0.0 {
                0.0
            } else {
                matching
                    .iter()
                    .map(|item| item.direction * item.confidence)
                    .sum::<f64>()
                    / weight
            };
            PolicyImpact {
                variable: (*variable).to_owned(),
                weighted_direction: direction,
                evidence_count: matching.len(),
                caveat:
                    "Evidence direction is not a causal estimate; test against observed outcomes."
                        .to_owned(),
            }
        })
        .collect()
}

/// Evaluates a wave hypothesis at one time point.
///
/// # Errors
///
/// Returns an error for an unknown domain variable or invalid parameters.
pub fn wave_value(hypothesis: &WaveHypothesis, time: f64) -> Result<f64, PipelineError> {
    if !IRISH_VARIABLES.contains(&hypothesis.variable.as_str()) {
        return Err(PipelineError::UnknownVariable(hypothesis.variable.clone()));
    }
    if !time.is_finite()
        || ![
            hypothesis.amplitude,
            hypothesis.frequency,
            hypothesis.phase,
            hypothesis.baseline,
        ]
        .iter()
        .all(|value| value.is_finite())
        || hypothesis.frequency <= 0.0
    {
        return Err(PipelineError::InvalidWave);
    }
    Ok(hypothesis.amplitude.mul_add(
        hypothesis.frequency.mul_add(time, hypothesis.phase).sin(),
        hypothesis.baseline,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wave_model_is_only_defined_for_fixed_domain_variables() {
        let h = WaveHypothesis {
            variable: "housing".into(),
            amplitude: 1.0,
            frequency: 0.5,
            phase: 0.0,
            baseline: 2.0,
        };
        assert!(wave_value(&h, 0.0).is_ok());
    }
    #[test]
    fn unknown_variable_is_rejected() {
        let h = WaveHypothesis {
            variable: "gdp".into(),
            amplitude: 1.0,
            frequency: 0.5,
            phase: 0.0,
            baseline: 2.0,
        };
        assert!(matches!(
            wave_value(&h, 0.0),
            Err(PipelineError::UnknownVariable(_))
        ));
    }

    #[test]
    fn policy_engine_ignores_unregistered_sources() {
        let observation = PolicyObservation::new("unregistered", "housing", 1.0, 1.0, "claim")
            .expect("valid observation");
        let impacts = IrishPolicyEngine.evaluate(&[observation]);
        assert_eq!(
            impacts
                .iter()
                .map(|impact| impact.evidence_count)
                .sum::<usize>(),
            0
        );
    }

    #[test]
    fn non_finite_time_is_rejected() {
        let h = WaveHypothesis {
            variable: "housing".into(),
            amplitude: 1.0,
            frequency: 1.0,
            phase: 0.0,
            baseline: 0.0,
        };
        assert_eq!(wave_value(&h, f64::NAN), Err(PipelineError::InvalidWave));
    }

    #[test]
    fn coupled_modes_preserve_cross_variable_dimensions() {
        let hypothesis = CoupledModeHypothesis {
            variables: vec!["employment".into(), "housing".into()],
            baseline: vec![1.0, 2.0],
            modes: vec![CoupledMode {
                frequency: 0.5,
                amplitudes: vec![0.2, 0.4],
                phases: vec![0.0, 0.3],
            }],
            coupling: vec![vec![0.0, 0.1], vec![0.2, 0.0]],
        };
        assert_eq!(
            coupled_mode_value(&hypothesis, 1.0)
                .expect("valid mode")
                .len(),
            2
        );
    }

    #[test]
    fn coupled_modes_reject_dimension_mismatch() {
        let hypothesis = CoupledModeHypothesis {
            variables: vec!["employment".into()],
            baseline: vec![],
            modes: vec![],
            coupling: vec![],
        };
        assert_eq!(
            coupled_mode_value(&hypothesis, 0.0),
            Err(PipelineError::DimensionMismatch)
        );
    }

    #[test]
    #[allow(clippy::cast_lossless, clippy::suboptimal_flops)]
    fn held_out_wave_is_evaluated_against_training_mean() {
        let observations: Vec<f64> = (0..24)
            .map(|index| 3.0 + 2.0 * (0.5 * index as f64 + 0.2).sin())
            .collect();
        let (_, result) = fit_and_test_wave("output", &observations, 16, &[0.5])
            .expect("synthetic wave should fit");
        assert!(result.out_of_sample);
        assert!(result.wave_rmse < result.baseline_rmse);
        assert!(!result.falsified);
    }

    #[test]
    fn insufficient_wave_data_is_rejected() {
        assert_eq!(
            fit_and_test_wave("output", &[1.0, 2.0, 3.0], 2, &[0.5]),
            Err(PipelineError::InsufficientData)
        );
    }
}

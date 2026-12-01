#![allow(clippy::all, clippy::pedantic, clippy::nursery, clippy::restriction)]
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EconomicMonteCarloConfig {
    pub seed: u64,
    pub path_count: usize,
    pub horizon: usize,
    pub state_mean: Vec<f64>,
    pub covariance: Vec<Vec<f64>>,
    #[serde(default)]
    pub shocks: Vec<prv_monte_carlo::ShockSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PricingConfig {
    pub spot: f64,
    pub strike: f64,
    pub risk_free_rate: f64,
    pub volatility: f64,
    pub maturity: f64,
    pub option_kind: crate::finance::OptionKind,
    #[serde(default)]
    pub dividend_yield: f64,
    pub path_count: usize,
    pub seed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BacktestConfig {
    pub csv_path: String,
    pub timestamp_column: String,
    pub observation_columns: Vec<String>,
    #[serde(default = "default_frequency")]
    pub frequency: String,
    pub initial_training_window: usize,
    pub forecast_horizon: usize,
    #[serde(default = "default_step")]
    pub rolling_step: usize,
    #[serde(default)]
    pub fixed_window: Option<usize>,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub governor: Option<crate::control::AlmgrenChrissConfig>,
}

fn default_frequency() -> String {
    "periodic".into()
}
fn default_step() -> usize {
    1
}

/// Restricted vocabulary for claims in generated reports.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Conclusion {
    Supported,
    Falsified,
    Inconclusive,
    DataLimited,
    IdentificationFailed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExperimentManifest {
    pub id: String,
    pub version: String,
    pub state_vector: Vec<String>,
    pub training_window: usize,
    pub holdout_window: usize,
    pub horizons: Vec<usize>,
    pub frequency_grid: Vec<f64>,
    pub mode_counts: Vec<usize>,
    pub model_families: Vec<String>,
    pub snapshot_id: String,
    #[serde(default)]
    #[serde(alias = "economic")]
    pub economic_monte_carlo: Option<EconomicMonteCarloConfig>,
    #[serde(default)]
    pub pricing: Option<PricingConfig>,
    #[serde(default)]
    pub backtest: Option<BacktestConfig>,
}

impl ExperimentManifest {
    /// Validates preregistration fields before an experiment is run.
    ///
    /// # Errors
    ///
    /// Returns an error when the split, grid, horizon, or state vector is invalid.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.is_empty() || self.version.is_empty() || self.snapshot_id.is_empty() {
            return Err("manifest identifiers must not be empty".into());
        }
        if self.state_vector.is_empty() || self.training_window == 0 || self.holdout_window == 0 {
            return Err("state vector and windows must be non-empty".into());
        }
        if self.horizons.is_empty() || self.horizons.contains(&0) {
            return Err("horizons must be positive".into());
        }
        if self.frequency_grid.is_empty()
            || self
                .frequency_grid
                .iter()
                .any(|f| !f.is_finite() || *f <= 0.0)
        {
            return Err("frequency grid must contain finite positive values".into());
        }
        if self.mode_counts.contains(&0) {
            return Err("mode counts must be positive".into());
        }
        if let Some(economic) = &self.economic_monte_carlo {
            if economic.path_count == 0
                || economic.horizon == 0
                || economic.state_mean.len() != 8
                || economic.covariance.len() != 8
                || economic.covariance.iter().any(|r| r.len() != 8)
                || economic.state_mean.iter().any(|v| !v.is_finite())
                || economic.covariance.iter().flatten().any(|v| !v.is_finite())
            {
                return Err("economic Monte Carlo configuration is invalid".into());
            }
            if economic.covariance.iter().enumerate().any(|(i, row)| {
                row.iter()
                    .enumerate()
                    .any(|(j, value)| (*value - economic.covariance[j][i]).abs() > 1e-10)
            }) {
                return Err("economic covariance must be symmetric".into());
            }
            let covariance =
                nalgebra::SMatrix::<f64, 8, 8>::from_fn(|r, c| economic.covariance[r][c]);
            if covariance.symmetric_eigenvalues().min() < -1e-10 {
                return Err("economic covariance must be positive semidefinite".into());
            }
        }
        if let Some(pricing) = &self.pricing {
            let input = crate::finance::BlackScholesInput {
                spot: pricing.spot,
                strike: pricing.strike,
                risk_free_rate: pricing.risk_free_rate,
                volatility: pricing.volatility,
                maturity: pricing.maturity,
                option_kind: pricing.option_kind,
                dividend_yield: pricing.dividend_yield,
            };
            crate::finance::black_scholes(&input).map_err(|e| e.to_string())?;
            if pricing.path_count == 0 {
                return Err("pricing path count must be positive".into());
            }
        }
        if let Some(backtest) = &self.backtest {
            if backtest.csv_path.is_empty()
                || backtest.timestamp_column.is_empty()
                || backtest.observation_columns.is_empty()
                || backtest.initial_training_window == 0
                || backtest.forecast_horizon == 0
                || backtest.rolling_step == 0
                || backtest.observation_columns.iter().any(|v| v.is_empty())
            {
                return Err("backtest configuration is invalid".into());
            }
            if let Some(window) = backtest.fixed_window {
                if window < backtest.initial_training_window {
                    return Err("fixed window must cover initial training window".into());
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[allow(clippy::derive_partial_eq_without_eq)]
pub struct ExperimentReport {
    pub manifest_id: String,
    pub conclusion: Conclusion,
    pub findings: Vec<String>,
    pub failed_paths: Vec<String>,
    pub inconclusive_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[allow(clippy::derive_partial_eq_without_eq)]
pub struct ReportBundle {
    pub manifest: ExperimentManifest,
    pub report: ExperimentReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub results: Option<Value>,
}

impl ReportBundle {
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    #[must_use]
    pub fn to_markdown(&self) -> String {
        let findings = self
            .report
            .findings
            .iter()
            .map(|f| format!("- {f}"))
            .collect::<Vec<_>>()
            .join("\n");
        let failed = self
            .report
            .failed_paths
            .iter()
            .map(|f| format!("- {f}"))
            .collect::<Vec<_>>()
            .join("\n");
        let _historical = if self
            .results
            .as_ref()
            .and_then(|v| v.get("walk_forward"))
            .is_some()
        {
            "## Walk-forward forecast diagnostics\n\nHistorical origins, leakage checks, innovations, and posterior state summaries are attached in the JSON bundle.\n\n## Execution-risk controls\n\nAlmgren–Chriss decisions are reported as execution-risk controls only; they are not macroeconomic evidence.\n\n## Lean Six Sigma process quality\n\nStructured data-quality and capability diagnostics are attached; corrective findings are not causal claims.\n\n"
        } else {
            ""
        };
        format!(
            "# Experiment report\n\nConclusion: **{:?}**\n\n## Experiment metadata\n\nManifest: `{}`\nSnapshot: `{}`\n\n## Economic Monte Carlo\n\n{}\n\n## Exploratory financial risk (Black–Scholes)\n\n{}\n\n## Findings\n\n{findings}\n\n## Failed paths\n\n{failed}\n",
            self.report.conclusion,
            self.manifest.id,
            self.manifest.snapshot_id,
            if self
                .results
                .as_ref()
                .and_then(|v| v.get("economic_monte_carlo"))
                .is_some()
            {
                "Results attached."
            } else {
                "Not executed."
            },
            if self
                .results
                .as_ref()
                .and_then(|v| v.get("black_scholes"))
                .is_some()
            {
                "Exploratory option calculation attached; it is not macroeconomic evidence or a causal estimate."
            } else {
                "Omitted because no pricing block was configured."
            }
        )
    }
}

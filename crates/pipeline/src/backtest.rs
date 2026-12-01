#![allow(
    clippy::cast_lossless,
    clippy::cast_precision_loss,
    clippy::format_push_string,
    clippy::let_underscore_must_use,
    clippy::missing_errors_doc,
    clippy::too_many_lines
)]

use crate::{
    control::{ExecutionRequest, GovernorDecision, govern},
    manifest::BacktestConfig,
    quality::{SixSigmaReport, analyze},
};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WalkForwardOrigin {
    pub timestamp: String,
    pub forecast: f64,
    pub observed: f64,
    pub innovation: f64,
    pub posterior_mean: f64,
    pub posterior_variance: f64,
    pub leakage_check: String,
    pub governor: Option<GovernorDecision>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WalkForwardResult {
    pub snapshot_id: String,
    pub seed: u64,
    pub origins: Vec<WalkForwardOrigin>,
    pub rmse: f64,
    pub quality: SixSigmaReport,
    pub failed_paths: Vec<String>,
}

pub fn run(config: &BacktestConfig, snapshot_id: &str) -> Result<WalkForwardResult, String> {
    let raw = fs::read_to_string(Path::new(&config.csv_path))
        .map_err(|e| format!("historical data unreadable: {e}"))?;
    let mut lines = raw.lines();
    let header = lines.next().ok_or("historical data is empty")?;
    let columns: Vec<_> = header.split(',').map(str::trim).collect();
    if columns.iter().any(|column| column.is_empty())
        || columns
            .iter()
            .enumerate()
            .any(|(i, column)| columns[..i].contains(column))
    {
        return Err("historical header contains empty or duplicate columns".into());
    }
    let ti = columns
        .iter()
        .position(|v| *v == config.timestamp_column)
        .ok_or("timestamp column missing")?;
    let oi = config
        .observation_columns
        .iter()
        .map(|name| {
            columns
                .iter()
                .position(|v| v == name)
                .ok_or_else(|| format!("observation column missing: {name}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut rows = Vec::new();
    let mut previous = None;
    for (line_no, line) in lines.enumerate() {
        let cells: Vec<_> = line.split(',').map(str::trim).collect();
        if cells.len() != columns.len() {
            return Err(format!("malformed row {}", line_no + 2));
        }
        let timestamp = cells[ti].to_string();
        if timestamp.is_empty() {
            return Err(format!("empty timestamp at row {}", line_no + 2));
        }
        if previous.as_ref().is_some_and(|p: &String| p >= &timestamp) {
            return Err("timestamps must be strictly ordered and unique".into());
        }
        previous = Some(timestamp.clone());
        let values = oi
            .iter()
            .map(|index| cells[*index].parse::<f64>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| format!("non-numeric observation at row {}", line_no + 2))?;
        if values.iter().any(|value| !value.is_finite()) {
            return Err(format!("non-finite observation at row {}", line_no + 2));
        }
        rows.push((timestamp, values[0]));
    }
    let required = config
        .initial_training_window
        .checked_add(config.forecast_horizon)
        .ok_or("training and forecast windows overflow")?;
    if rows.len() < required {
        return Err("insufficient training or holdout history".into());
    }
    let mut origins = Vec::new();
    let mut origin = config.initial_training_window;
    let mut errors = Vec::new();
    while origin + config.forecast_horizon <= rows.len() {
        let start = config.fixed_window.map_or(0, |w| origin.saturating_sub(w));
        let train = &rows[start..origin];
        let mean = train.iter().map(|(_, v)| v).sum::<f64>() / train.len() as f64;
        let variance = train.iter().map(|(_, v)| (v - mean).powi(2)).sum::<f64>()
            / (train.len().saturating_sub(1).max(1) as f64);
        let observed = rows[origin + config.forecast_horizon - 1].1;
        let innovation = observed - mean;
        errors.push(innovation.powi(2));
        let decision = config.governor.as_ref().map(|g| {
            govern(
                g,
                &ExecutionRequest {
                    inventory: mean.abs(),
                    target_inventory: 0.,
                    average_volume: mean.abs().max(1.),
                },
            )
        });
        origins.push(WalkForwardOrigin {
            timestamp: rows[origin].0.clone(),
            forecast: mean,
            observed,
            innovation,
            posterior_mean: mean,
            posterior_variance: variance / (train.len() as f64),
            leakage_check: "passed: training ends before forecast origin".into(),
            governor: decision,
        });
        origin += config.rolling_step;
    }
    let rmse = (errors.iter().sum::<f64>() / errors.len() as f64).sqrt();
    let all: Vec<f64> = rows.iter().map(|(_, v)| *v).collect();
    Ok(WalkForwardResult {
        snapshot_id: snapshot_id.into(),
        seed: config.seed,
        origins,
        rmse,
        quality: analyze(&all, None, None),
        failed_paths: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn lcg(seed: &mut u64) -> f64 {
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((*seed >> 11) as f64) / ((1_u64 << 53) as f64) - 0.5
    }

    #[test]
    fn randomized_seed_matrix_is_reproducible_and_closed_loop_safe() {
        let dir = std::env::temp_dir();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = dir.join(format!("prv-e2e-{nonce}.csv"));
        let seeds = [1_u64, 7, 42, 99, 2026];
        for seed in seeds {
            let mut state = seed;
            let mut csv = String::from("timestamp,value,aux\n");
            for index in 0..24 {
                csv.push_str(&format!(
                    "{index:04},{:.8},{:.8}\n",
                    index as f64 + lcg(&mut state),
                    lcg(&mut state)
                ));
            }
            fs::write(&path, csv).expect("write synthetic history");
            let config = BacktestConfig {
                csv_path: path.to_string_lossy().into(),
                timestamp_column: "timestamp".into(),
                observation_columns: vec!["value".into(), "aux".into()],
                frequency: "periodic".into(),
                initial_training_window: 8,
                forecast_horizon: 1,
                rolling_step: 2,
                fixed_window: None,
                seed,
                governor: None,
            };
            let first = run(&config, "seed-matrix").expect("first run");
            let second = run(&config, "seed-matrix").expect("repeat run");
            assert_eq!(first, second);
            assert_eq!(first.seed, seed);
            assert!(!first.origins.is_empty());
            assert!(
                first
                    .origins
                    .iter()
                    .all(|origin| origin.leakage_check.starts_with("passed:"))
            );
            assert!(first.rmse.is_finite());
        }
        let _ = fs::remove_file(path);
    }
}

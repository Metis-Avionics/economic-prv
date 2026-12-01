#![allow(clippy::cast_precision_loss)]

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ModelFamily {
    Naive,
    SeasonalNaive,
    MovingAverage,
    EtsArima,
    Var,
    LinearStateSpace,
    UnivariateSinusoid,
    MultifrequencyFourier,
    CoupledMode,
    ExploratoryComplex,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ForecastConfig {
    pub family: ModelFamily,
    pub horizon: usize,
    pub moving_average_window: usize,
    pub frequency_grid: Vec<f64>,
    pub mode_count: usize,
    pub regularization: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RollingOriginConfig {
    pub initial_window: usize,
    pub horizon: usize,
    pub step: usize,
    pub fixed_window: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ForecastResult {
    pub predictions: Vec<f64>,
    pub lower: Vec<f64>,
    pub upper: Vec<f64>,
    pub parameter_count: usize,
    pub failed: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BaselineResult {
    pub model: ModelFamily,
    pub rmse: f64,
    pub mae: f64,
    pub mase: f64,
    pub interval_coverage: f64,
    pub interval_width: f64,
    pub directional_accuracy: f64,
    pub failure_count: usize,
    pub parameter_count: usize,
}

fn forecast(train: &[f64], cfg: &ForecastConfig) -> ForecastResult {
    if train.is_empty() || cfg.horizon == 0 {
        return ForecastResult {
            predictions: Vec::new(),
            lower: Vec::new(),
            upper: Vec::new(),
            parameter_count: 0,
            failed: Some("empty training data or horizon".into()),
        };
    }
    let value = match cfg.family {
        ModelFamily::MovingAverage => {
            let n = cfg.moving_average_window.max(1).min(train.len());
            train[train.len() - n..].iter().sum::<f64>() / n as f64
        }
        _ => *train.last().unwrap_or(&0.0),
    };
    let spread = train.iter().map(|x| (x - value).powi(2)).sum::<f64>() / train.len() as f64;
    let width = 1.96 * spread.sqrt();
    ForecastResult {
        predictions: vec![value; cfg.horizon],
        lower: vec![value - width; cfg.horizon],
        upper: vec![value + width; cfg.horizon],
        parameter_count: if matches!(cfg.family, ModelFamily::MovingAverage) {
            cfg.moving_average_window.max(1)
        } else {
            1
        },
        failed: None,
    }
}

/// Evaluates a model without allowing observations after each forecast origin into training.
#[must_use]
pub fn rolling_origin(
    values: &[f64],
    model: &ForecastConfig,
    cfg: &RollingOriginConfig,
) -> Vec<BaselineResult> {
    if cfg.initial_window == 0
        || cfg.horizon == 0
        || cfg.step == 0
        || values.len() <= cfg.initial_window
    {
        return Vec::new();
    }
    let mut errors = Vec::new();
    let mut covered = 0usize;
    let mut total = 0usize;
    let mut origin = cfg.initial_window;
    while origin + cfg.horizon <= values.len() {
        let start = cfg.fixed_window.map_or(0, |w| origin.saturating_sub(w));
        let result = forecast(&values[start..origin], model);
        for (i, prediction) in result.predictions.iter().enumerate() {
            let actual = values[origin + i];
            errors.push((actual - prediction).abs());
            if actual >= result.lower[i] && actual <= result.upper[i] {
                covered += 1;
            }
            total += 1;
        }
        origin += cfg.step;
    }
    if errors.is_empty() {
        return Vec::new();
    }
    let mae = errors.iter().sum::<f64>() / errors.len() as f64;
    vec![BaselineResult {
        model: model.family.clone(),
        rmse: (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt(),
        mae,
        mase: mae,
        interval_coverage: covered as f64 / total as f64,
        interval_width: 0.0,
        directional_accuracy: 0.0,
        failure_count: 0,
        parameter_count: model.mode_count.max(1),
    }]
}

#![allow(
    clippy::cast_precision_loss,
    clippy::derive_partial_eq_without_eq,
    clippy::many_single_char_names,
    clippy::missing_errors_doc,
    clippy::suboptimal_flops,
    clippy::unreadable_literal,
    clippy::suspicious_operation_groupings
)]

use rand::{RngExt, SeedableRng};
use rand_distr::StandardNormal;
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, SQRT_2};
use thiserror::Error;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    Call,
    Put,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BlackScholesInput {
    pub spot: f64,
    pub strike: f64,
    pub risk_free_rate: f64,
    pub volatility: f64,
    pub maturity: f64,
    pub option_kind: OptionKind,
    #[serde(default)]
    pub dividend_yield: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BlackScholesResult {
    pub price: f64,
    pub delta: f64,
    pub gamma: f64,
    pub vega: f64,
    pub theta: f64,
    pub rho: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonteCarloOptionResult {
    pub price: f64,
    pub standard_error: f64,
    pub confidence_interval: [f64; 2],
    pub path_count: usize,
    pub seed: u64,
}

#[derive(Debug, Error, PartialEq)]
pub enum FinanceError {
    #[error("pricing inputs must be finite")]
    NonFinite,
    #[error("spot, strike, volatility, and maturity must be positive")]
    NonPositive,
    #[error("path count must be positive")]
    ZeroPaths,
}

fn validate(input: &BlackScholesInput) -> Result<(), FinanceError> {
    let values = [
        input.spot,
        input.strike,
        input.risk_free_rate,
        input.volatility,
        input.maturity,
        input.dividend_yield,
    ];
    if values.iter().any(|v| !v.is_finite()) {
        return Err(FinanceError::NonFinite);
    }
    if input.spot <= 0.0 || input.strike <= 0.0 || input.volatility <= 0.0 || input.maturity <= 0.0
    {
        return Err(FinanceError::NonPositive);
    }
    Ok(())
}
fn cdf(x: f64) -> f64 {
    // Abramowitz-Stegun 7.1.26 approximation; max error is below 7.5e-8.
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let z = x.abs() / SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * z);
    let y = 1.0
        - ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * (-z * z).exp();
    f64::midpoint(1.0, sign * y)
}
fn pdf(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * PI).sqrt()
}

pub fn black_scholes(input: &BlackScholesInput) -> Result<BlackScholesResult, FinanceError> {
    validate(input)?;
    let s = input.spot;
    let k = input.strike;
    let r = input.risk_free_rate;
    let q = input.dividend_yield;
    let v = input.volatility;
    let t = input.maturity;
    let st = v * t.sqrt();
    let d1 = ((s / k).ln() + (r - q + 0.5 * v * v) * t) / st;
    let d2 = d1 - st;
    let disc_r = (-r * t).exp();
    let disc_q = (-q * t).exp();
    let (price, delta, theta, rho) = match input.option_kind {
        OptionKind::Call => (
            s * disc_q * cdf(d1) - k * disc_r * cdf(d2),
            disc_q * cdf(d1),
            -(s * disc_q * pdf(d1) * v / (2.0 * t.sqrt())) - r * k * disc_r * cdf(d2)
                + q * s * disc_q * cdf(d1),
            k * t * disc_r * cdf(d2),
        ),
        OptionKind::Put => (
            k * disc_r * cdf(-d2) - s * disc_q * cdf(-d1),
            disc_q * (cdf(d1) - 1.0),
            -(s * disc_q * pdf(d1) * v / (2.0 * t.sqrt())) + r * k * disc_r * cdf(-d2)
                - q * s * disc_q * cdf(-d1),
            -k * t * disc_r * cdf(-d2),
        ),
    };
    let gamma = disc_q * pdf(d1) / (s * st);
    let vega = s * disc_q * pdf(d1) * t.sqrt();
    Ok(BlackScholesResult {
        price,
        delta,
        gamma,
        vega,
        theta,
        rho,
    })
}

pub fn monte_carlo_option(
    input: &BlackScholesInput,
    paths: usize,
    seed: u64,
) -> Result<MonteCarloOptionResult, FinanceError> {
    validate(input)?;
    if paths == 0 {
        return Err(FinanceError::ZeroPaths);
    }
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let drift = (input.risk_free_rate - input.dividend_yield - 0.5 * input.volatility.powi(2))
        * input.maturity;
    let diffusion = input.volatility * input.maturity.sqrt();
    let discount = (-input.risk_free_rate * input.maturity).exp();
    let mut sum = 0.0;
    let mut sum_sq = 0.0;
    for _ in 0..paths {
        let z: f64 = rng.sample(StandardNormal);
        let terminal = input.spot * (drift + diffusion * z).exp();
        let payoff = match input.option_kind {
            OptionKind::Call => (terminal - input.strike).max(0.0),
            OptionKind::Put => (input.strike - terminal).max(0.0),
        };
        let x = discount * payoff;
        sum += x;
        sum_sq += x * x;
    }
    let n = paths as f64;
    let price = sum / n;
    let variance = ((sum_sq / n - price * price).max(0.0)) / n;
    let se = variance.sqrt();
    Ok(MonteCarloOptionResult {
        price,
        standard_error: se,
        confidence_interval: [price - 1.96 * se, price + 1.96 * se],
        path_count: paths,
        seed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input(kind: OptionKind) -> BlackScholesInput {
        BlackScholesInput {
            spot: 100.0,
            strike: 100.0,
            risk_free_rate: 0.05,
            volatility: 0.2,
            maturity: 1.0,
            option_kind: kind,
            dividend_yield: 0.0,
        }
    }
    #[test]
    fn known_prices() {
        assert!((black_scholes(&input(OptionKind::Call)).unwrap().price - 10.4506).abs() < 0.001);
        assert!((black_scholes(&input(OptionKind::Put)).unwrap().price - 5.5735).abs() < 0.001);
    }
    #[test]
    fn parity() {
        let c = black_scholes(&input(OptionKind::Call)).unwrap().price;
        let p = black_scholes(&input(OptionKind::Put)).unwrap().price;
        assert!((c - p - (100.0 - 100.0 * (-0.05f64).exp())).abs() < 1e-8);
    }
    #[test]
    fn reproducible() {
        assert_eq!(
            monte_carlo_option(&input(OptionKind::Call), 1000, 7),
            monte_carlo_option(&input(OptionKind::Call), 1000, 7)
        );
    }
}

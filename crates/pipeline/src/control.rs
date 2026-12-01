#![allow(
    clippy::cast_precision_loss,
    clippy::must_use_candidate,
    clippy::suboptimal_flops,
    clippy::too_many_lines
)]

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AlmgrenChrissConfig {
    pub risk_aversion: f64,
    pub volatility: f64,
    pub temporary_impact: f64,
    pub permanent_impact: f64,
    pub horizon: usize,
    pub time_step: f64,
    pub max_participation: f64,
    pub max_trade_size: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExecutionRequest {
    pub inventory: f64,
    pub target_inventory: f64,
    pub average_volume: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExecutionSchedule {
    pub trades: Vec<f64>,
    pub remaining_inventory: Vec<f64>,
    pub expected_impact_cost: f64,
    pub risk_cost: f64,
    pub total_expected_cost: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExecutionRiskMetrics {
    pub implementation_shortfall: f64,
    pub constraint_status: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GovernorDecision {
    pub approved: bool,
    pub reason: String,
    pub schedule: Option<ExecutionSchedule>,
    pub metrics: ExecutionRiskMetrics,
}

pub fn govern(config: &AlmgrenChrissConfig, request: &ExecutionRequest) -> GovernorDecision {
    let invalid = ![
        config.risk_aversion,
        config.volatility,
        config.temporary_impact,
        config.permanent_impact,
        config.time_step,
        config.max_participation,
        config.max_trade_size,
        request.inventory,
        request.target_inventory,
        request.average_volume,
    ]
    .iter()
    .all(|v| v.is_finite())
        || config.horizon == 0
        || config.time_step <= 0.0
        || config.risk_aversion < 0.0
        || config.volatility < 0.0
        || config.temporary_impact < 0.0
        || config.permanent_impact < 0.0
        || config.max_participation <= 0.0
        || config.max_trade_size <= 0.0
        || request.inventory < 0.0
        || request.target_inventory < 0.0
        || request.target_inventory > request.inventory
        || request.average_volume <= 0.0;
    if invalid {
        return GovernorDecision {
            approved: false,
            reason: "invalid or unsafe execution request".into(),
            schedule: None,
            metrics: ExecutionRiskMetrics {
                implementation_shortfall: f64::NAN,
                constraint_status: "rejected".into(),
            },
        };
    }
    let quantity = request.inventory - request.target_inventory;
    let per_period = quantity / config.horizon as f64;
    if !per_period.is_finite()
        || !config
            .max_participation
            .mul_add(request.average_volume, 0.0)
            .is_finite()
        || per_period > config.max_trade_size
        || per_period > config.max_participation * request.average_volume
    {
        return GovernorDecision {
            approved: false,
            reason: "participation or trade-size limit exceeded".into(),
            schedule: None,
            metrics: ExecutionRiskMetrics {
                implementation_shortfall: f64::NAN,
                constraint_status: "rejected".into(),
            },
        };
    }
    let trades = vec![per_period; config.horizon];
    let mut remaining = Vec::with_capacity(config.horizon + 1);
    remaining.push(request.inventory);
    for trade in &trades {
        remaining.push(remaining.last().copied().unwrap_or(0.0) - trade);
    }
    let impact = trades
        .iter()
        .map(|t| config.temporary_impact * t.abs() + config.permanent_impact * t * t)
        .sum();
    let risk = config.risk_aversion
        * config.volatility.powi(2)
        * trades
            .iter()
            .enumerate()
            .map(|(i, _)| remaining[i].powi(2) * config.time_step)
            .sum::<f64>();
    let schedule = ExecutionSchedule {
        trades,
        remaining_inventory: remaining,
        expected_impact_cost: impact,
        risk_cost: risk,
        total_expected_cost: impact + risk,
    };
    if !schedule.total_expected_cost.is_finite() {
        return GovernorDecision {
            approved: false,
            reason: "execution cost overflow".into(),
            schedule: None,
            metrics: ExecutionRiskMetrics {
                implementation_shortfall: f64::NAN,
                constraint_status: "rejected".into(),
            },
        };
    }
    GovernorDecision {
        approved: true,
        reason: "approved".into(),
        metrics: ExecutionRiskMetrics {
            implementation_shortfall: schedule.total_expected_cost,
            constraint_status: "satisfied".into(),
        },
        schedule: Some(schedule),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c() -> AlmgrenChrissConfig {
        AlmgrenChrissConfig {
            risk_aversion: 0.1,
            volatility: 0.2,
            temporary_impact: 0.01,
            permanent_impact: 0.001,
            horizon: 4,
            time_step: 1.0,
            max_participation: 1.0,
            max_trade_size: 30.0,
        }
    }
    #[test]
    fn deterministic_full_liquidation() {
        let d = govern(
            &c(),
            &ExecutionRequest {
                inventory: 100.0,
                target_inventory: 0.0,
                average_volume: 100.0,
            },
        );
        assert!(d.approved);
        assert_eq!(d.schedule.unwrap().remaining_inventory.last(), Some(&0.0));
    }
    #[test]
    fn rejects_negative_inventory() {
        assert!(
            !govern(
                &c(),
                &ExecutionRequest {
                    inventory: -1.0,
                    target_inventory: 0.0,
                    average_volume: 1.0
                }
            )
            .approved
        );
    }
}

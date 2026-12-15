//! Deterministic coordination and durable checkpoints for PRV simulations.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AssuranceError {
    #[error("batch {0} is not the next contiguous batch")]
    OutOfOrder(u64),
    #[error("batch {0} was already committed")]
    Duplicate(u64),
    #[error("batch {0} is stale")]
    Stale(u64),
    #[error("missing batch {0}")]
    Missing(u64),
    #[error("checkpoint is incompatible: {0}")]
    Incompatible(String),
    #[error("invalid checkpoint: {0}")]
    Invalid(String),
    #[error("I/O error: {0}")]
    Io(String),
}

/// Mechanical transaction boundaries used by `cargo xtask` assurance checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boundary {
    Acid,
    Cia,
    Saga,
    Enqueue,
}

/// A boundary assertion emitted by a coordinator or gate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoundaryEvent {
    pub boundary: Boundary,
    pub operation: String,
    pub committed: bool,
}

impl BoundaryEvent {
    #[must_use]
    pub fn committed(boundary: Boundary, operation: impl Into<String>) -> Self {
        Self {
            boundary,
            operation: operation.into(),
            committed: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BatchResult {
    pub batch_index: u64,
    pub derived_seed: u64,
    pub path_count: u64,
    pub result: Value,
    pub digest: String,
}

impl BatchResult {
    #[allow(clippy::missing_errors_doc)]
    pub fn new(
        batch_index: u64,
        derived_seed: u64,
        path_count: u64,
        result: Value,
    ) -> Result<Self, AssuranceError> {
        let payload = serde_json::to_vec(&(batch_index, derived_seed, path_count, &result))
            .map_err(|e| AssuranceError::Invalid(e.to_string()))?;
        Ok(Self {
            batch_index,
            derived_seed,
            path_count,
            result,
            digest: hex_digest(&payload),
        })
    }
    fn verify(&self) -> Result<(), AssuranceError> {
        let expected = Self::new(
            self.batch_index,
            self.derived_seed,
            self.path_count,
            self.result.clone(),
        )?
        .digest;
        if expected == self.digest {
            Ok(())
        } else {
            Err(AssuranceError::Invalid("batch digest mismatch".into()))
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BatchCoordinator {
    next: u64,
    committed: Vec<BatchResult>,
}

impl BatchCoordinator {
    #[allow(clippy::missing_errors_doc)]
    pub fn commit(&mut self, batch: BatchResult) -> Result<(), AssuranceError> {
        batch.verify()?;
        if batch.batch_index < self.next {
            return Err(
                if self
                    .committed
                    .iter()
                    .any(|b| b.batch_index == batch.batch_index)
                {
                    AssuranceError::Duplicate(batch.batch_index)
                } else {
                    AssuranceError::Stale(batch.batch_index)
                },
            );
        }
        if batch.batch_index != self.next {
            return Err(AssuranceError::OutOfOrder(batch.batch_index));
        }
        self.next += 1;
        self.committed.push(batch);
        Ok(())
    }
    #[allow(clippy::missing_errors_doc)]
    pub const fn require_complete(&self, expected_batches: u64) -> Result<(), AssuranceError> {
        if self.next == expected_batches {
            Ok(())
        } else {
            Err(AssuranceError::Missing(self.next))
        }
    }
    #[must_use]
    pub const fn completed_batches(&self) -> u64 {
        self.next
    }
    #[must_use]
    pub fn batches(&self) -> &[BatchResult] {
        &self.committed
    }
    #[must_use]
    pub fn total_paths(&self) -> u64 {
        self.committed.iter().map(|b| b.path_count).sum()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CheckpointEnvelope {
    pub schema_version: u32,
    pub manifest_id: String,
    pub snapshot_id: String,
    pub seed: u64,
    pub total_paths: u64,
    pub batch_size: u64,
    pub horizon: usize,
    pub completed_batch_index: u64,
    pub accumulator_state: Value,
    pub report_metadata: Value,
    pub checksum: String,
}

impl CheckpointEnvelope {
    pub const VERSION: u32 = 2;
    #[allow(clippy::missing_errors_doc, clippy::too_many_arguments)]
    pub fn new(
        manifest_id: String,
        snapshot_id: String,
        seed: u64,
        total_paths: u64,
        batch_size: u64,
        horizon: usize,
        completed_batch_index: u64,
        accumulator_state: Value,
        report_metadata: Value,
    ) -> Result<Self, AssuranceError> {
        let mut value = Self {
            schema_version: Self::VERSION,
            manifest_id,
            snapshot_id,
            seed,
            total_paths,
            batch_size,
            horizon,
            completed_batch_index,
            accumulator_state,
            report_metadata,
            checksum: String::new(),
        };
        value.checksum = value.calculate_checksum()?;
        Ok(value)
    }
    fn calculate_checksum(&self) -> Result<String, AssuranceError> {
        let mut copy = self.clone();
        copy.checksum.clear();
        Ok(hex_digest(
            &serde_json::to_vec(&copy).map_err(|e| AssuranceError::Invalid(e.to_string()))?,
        ))
    }
    #[allow(clippy::missing_errors_doc)]
    pub fn validate(&self) -> Result<(), AssuranceError> {
        if self.schema_version != Self::VERSION {
            return Err(AssuranceError::Incompatible(format!(
                "schema version {}",
                self.schema_version
            )));
        }
        if self.total_paths == 0
            || self.batch_size == 0
            || !self.total_paths.is_multiple_of(self.batch_size)
        {
            return Err(AssuranceError::Invalid(
                "invalid path or batch dimensions".into(),
            ));
        }
        if self.calculate_checksum()? != self.checksum {
            return Err(AssuranceError::Invalid(
                "checkpoint checksum mismatch".into(),
            ));
        }
        Ok(())
    }
}

#[allow(clippy::missing_errors_doc)]
pub fn write_checkpoint(
    path: &Path,
    checkpoint: &CheckpointEnvelope,
) -> Result<(), AssuranceError> {
    checkpoint.validate()?;
    let tmp = path.with_extension("tmp");
    let bytes = serde_json::to_vec_pretty(checkpoint)
        .map_err(|e| AssuranceError::Invalid(e.to_string()))?;
    fs::write(&tmp, bytes).map_err(|e| AssuranceError::Io(e.to_string()))?;
    fs::rename(&tmp, path).map_err(|e| AssuranceError::Io(e.to_string()))
}

#[allow(clippy::missing_errors_doc)]
pub fn read_checkpoint(path: &Path) -> Result<CheckpointEnvelope, AssuranceError> {
    let bytes = fs::read(path).map_err(|e| AssuranceError::Io(e.to_string()))?;
    let checkpoint: CheckpointEnvelope =
        serde_json::from_slice(&bytes).map_err(|e| AssuranceError::Invalid(e.to_string()))?;
    checkpoint.validate()?;
    Ok(checkpoint)
}

#[allow(clippy::missing_errors_doc)]
pub fn migrate_v1(v1: &Value) -> Result<CheckpointEnvelope, AssuranceError> {
    let get = |name: &str| {
        v1.get(name)
            .ok_or_else(|| AssuranceError::Invalid(format!("missing v1 field {name}")))
    };
    CheckpointEnvelope::new(
        get("manifest_id")?
            .as_str()
            .ok_or_else(|| AssuranceError::Invalid("manifest_id".into()))?
            .into(),
        get("snapshot_id")?
            .as_str()
            .ok_or_else(|| AssuranceError::Invalid("snapshot_id".into()))?
            .into(),
        get("seed")?
            .as_u64()
            .ok_or_else(|| AssuranceError::Invalid("seed".into()))?,
        get("total_paths")?
            .as_u64()
            .ok_or_else(|| AssuranceError::Invalid("total_paths".into()))?,
        get("batch_paths")?
            .as_u64()
            .ok_or_else(|| AssuranceError::Invalid("batch_paths".into()))?,
        usize::try_from(
            get("horizon")?
                .as_u64()
                .ok_or_else(|| AssuranceError::Invalid("horizon".into()))?,
        )
        .map_err(|_| AssuranceError::Invalid("horizon is too large".into()))?,
        get("completed_batches")?
            .as_u64()
            .ok_or_else(|| AssuranceError::Invalid("completed_batches".into()))?,
        serde_json::json!({"raw": v1.get("raw"), "control_variate": v1.get("control_variate"), "antithetic": v1.get("antithetic")}),
        serde_json::json!({"migrated_from": 1}),
    )
}

fn hex_digest(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(index: u64) -> BatchResult {
        BatchResult::new(index, 100 + index, 10, serde_json::json!({"value": index}))
            .expect("test batch")
    }

    #[test]
    fn coordinator_rejects_reordered_duplicate_and_missing_batches() {
        let mut coordinator = BatchCoordinator::default();
        assert_eq!(
            coordinator.commit(batch(1)),
            Err(AssuranceError::OutOfOrder(1))
        );
        coordinator.commit(batch(0)).expect("first batch");
        assert_eq!(
            coordinator.commit(batch(0)),
            Err(AssuranceError::Duplicate(0))
        );
        assert_eq!(
            coordinator.require_complete(2),
            Err(AssuranceError::Missing(1))
        );
        coordinator.commit(batch(1)).expect("second batch");
        assert!(coordinator.require_complete(2).is_ok());
    }

    #[test]
    fn tampered_batch_and_checkpoint_fail_closed() {
        let mut value = batch(0);
        value.result = serde_json::json!({"tampered": true});
        let mut coordinator = BatchCoordinator::default();
        assert!(matches!(
            coordinator.commit(value),
            Err(AssuranceError::Invalid(_))
        ));

        let mut checkpoint = CheckpointEnvelope::new(
            "m".into(),
            "s".into(),
            7,
            100,
            10,
            4,
            2,
            serde_json::json!({}),
            serde_json::json!({}),
        )
        .expect("checkpoint");
        checkpoint.checksum = "bad".into();
        assert!(matches!(
            checkpoint.validate(),
            Err(AssuranceError::Invalid(_))
        ));
    }

    #[test]
    fn v1_migration_produces_valid_v2_checkpoint() {
        let legacy = serde_json::json!({"version": 1, "manifest_id": "m", "snapshot_id": "s", "seed": 7, "total_paths": 100, "batch_paths": 10, "horizon": 4, "completed_batches": 2});
        let migrated = migrate_v1(&legacy).expect("migration");
        assert_eq!(migrated.schema_version, CheckpointEnvelope::VERSION);
        assert!(migrated.validate().is_ok());
    }
}

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Classification of evidence used by a reproducible snapshot.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum SourceClassification {
    Official,
    Research,
    Commentary,
    Derived,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TransformSpec {
    pub seasonal_adjustment: Option<String>,
    pub normalization: Option<String>,
    pub missing_value: Option<String>,
    pub outlier: Option<String>,
    pub frequency_alignment: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SeriesMetadata {
    pub name: String,
    pub unit: String,
    pub frequency: String,
    pub release_vintage: Option<String>,
    pub publication_date: Option<DateTime<Utc>>,
    pub effective_date: Option<DateTime<Utc>>,
    pub retrieval_date: DateTime<Utc>,
    pub url: String,
    pub source_classification: SourceClassification,
    pub sha256: String,
    pub revision_metadata: Option<String>,
    pub transform: TransformSpec,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DatasetSnapshot {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub series: Vec<SeriesMetadata>,
    pub raw_bytes_sha256: String,
    pub manifest_version: String,
}

impl DatasetSnapshot {
    #[must_use]
    pub fn contains_series(&self, name: &str) -> bool {
        self.series.iter().any(|s| s.name == name)
    }
}

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Container {
    pub container_id: String,
    pub name: Option<String>,
    pub rootfs_path: String,
    pub command: Vec<String>,
    pub state: String,
    pub pid: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub snapshot_id: String,
    pub parent_snapshot_id: Option<String>,
    pub source_container_id: String,
    pub rootfs_path: String,
    pub consistency_mode: String,
    pub network_mode: String,
    pub volume_mode: String,
    pub labels: serde_json::Value,
    pub pinned: bool,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub size_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Operation {
    pub operation_id: String,
    pub operation_type: String,
    pub status: String,
    pub snapshot_id: Option<String>,
    pub container_id: Option<String>,
    pub result_container_id: Option<String>,
    pub reason_code: Option<String>,
    pub reason_message: Option<String>,
    pub warnings: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub completed_at: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct CreateContainerRequest {
    pub name: Option<String>,
    pub rootfs_path: String,
    pub command: Vec<String>,
    #[serde(default)]
    pub start_immediately: bool,
}

#[derive(Debug, Serialize)]
pub struct ListContainersResponse {
    pub containers: Vec<Container>,
}

#[derive(Debug, Deserialize)]
pub struct SnapshotContainerRequest {
    #[serde(default = "default_consistency_mode")]
    pub consistency_mode: String,
    #[serde(default = "default_network_mode")]
    pub network_mode: String,
    #[serde(default = "default_volume_mode")]
    pub volume_mode: String,
    #[serde(default)]
    pub ttl_seconds: Option<i64>,
    #[serde(default)]
    pub labels: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct ForkContainerRequest {
    #[serde(default = "default_consistency_mode")]
    pub consistency_mode: String,
    #[serde(default = "default_network_mode")]
    pub network_mode: String,
    #[serde(default = "default_volume_mode")]
    pub volume_mode: String,
    #[serde(default = "default_resume_policy")]
    pub resume_policy: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub labels: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct CloneSnapshotRequest {
    #[serde(default = "default_resume_policy")]
    pub resume_policy: String,
    #[serde(default)]
    pub name: Option<String>,
    #[allow(dead_code)]
    #[serde(default)]
    pub labels: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct ListSnapshotsQuery {
    pub container_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ListSnapshotsResponse {
    pub snapshots: Vec<Snapshot>,
}

#[derive(Debug, Serialize)]
pub struct SnapshotLineageResponse {
    pub lineage: Vec<Snapshot>,
}

#[derive(Debug, Serialize)]
pub struct SuccessResponse {
    pub success: bool,
    pub message: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ErrorResponse {
    pub error: String,
}

impl ErrorResponse {
    pub fn new(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
        }
    }
}

pub fn default_consistency_mode() -> String {
    "crash-consistent".to_string()
}

pub fn default_network_mode() -> String {
    "reset".to_string()
}

pub fn default_volume_mode() -> String {
    "exclude".to_string()
}

pub fn default_resume_policy() -> String {
    "immediate".to_string()
}

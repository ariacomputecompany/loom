use crate::fs::{copy_dir_recursive, dir_size_bytes};
use crate::models::{
    CloneSnapshotRequest, Container, CreateContainerRequest, ForkContainerRequest, Operation,
    Snapshot, SnapshotContainerRequest,
};
use crate::store::{NewContainer, NewSnapshot, Store};
use std::path::{Path, PathBuf};
use tokio::process::Command;

#[derive(Clone)]
pub struct LoomService {
    pub store: Store,
    pub data_dir: PathBuf,
}

impl LoomService {
    pub async fn new(database_url: &str, data_dir: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir.join("containers"))
            .map_err(|e| format!("failed to create containers data dir: {}", e))?;
        std::fs::create_dir_all(data_dir.join("snapshots"))
            .map_err(|e| format!("failed to create snapshots data dir: {}", e))?;
        let store = Store::new(database_url).await?;
        Ok(Self { store, data_dir })
    }

    pub async fn create_container(
        &self,
        req: &CreateContainerRequest,
    ) -> Result<(Container, Option<Operation>), String> {
        validate_command(&req.command)?;
        if req.rootfs_path.trim().is_empty() {
            return Err("rootfs_path is required".to_string());
        }
        let src_rootfs = PathBuf::from(&req.rootfs_path);
        if !src_rootfs.exists() {
            return Err(format!(
                "rootfs path does not exist: {}",
                src_rootfs.display()
            ));
        }

        let container_id = uuid::Uuid::new_v4().to_string();
        let dst_rootfs = self.container_rootfs_path(&container_id);
        copy_dir_recursive(&src_rootfs, &dst_rootfs)?;

        let command_json = serde_json::to_string(&req.command)
            .map_err(|e| format!("failed to serialize command: {}", e))?;
        self.store
            .create_container(NewContainer {
                container_id: &container_id,
                name: req.name.as_deref(),
                rootfs_path: &dst_rootfs.to_string_lossy(),
                command_json: &command_json,
                state: "created",
                pid: None,
            })
            .await?;

        let container = self.store.get_container(&container_id).await?;
        if req.start_immediately {
            let op = self.resume_container(&container_id).await?;
            let updated = self.store.get_container(&container_id).await?;
            return Ok((updated, Some(op)));
        }
        Ok((container, None))
    }

    pub async fn list_containers(&self) -> Result<Vec<Container>, String> {
        self.store.list_containers().await
    }

    pub async fn get_container(&self, container_id: &str) -> Result<Container, String> {
        self.store.get_container(container_id).await
    }

    pub async fn kill_container(&self, container_id: &str) -> Result<(), String> {
        let c = self.store.get_container(container_id).await?;
        if let Some(pid) = c.pid {
            let _ = Command::new("kill")
                .arg("-TERM")
                .arg(pid.to_string())
                .status()
                .await;
        }
        self.store
            .update_container_state(container_id, "exited", None)
            .await
    }

    pub async fn delete_container(&self, container_id: &str) -> Result<(), String> {
        let c = self.store.get_container(container_id).await?;
        if c.pid.is_some() {
            self.kill_container(container_id).await?;
        }
        self.store.delete_container(container_id).await?;
        let rootfs = PathBuf::from(c.rootfs_path);
        let _ = std::fs::remove_dir_all(rootfs);
        Ok(())
    }

    pub async fn snapshot_container(
        &self,
        container_id: &str,
        req: &SnapshotContainerRequest,
    ) -> Result<Operation, String> {
        validate_snapshot_modes(&req.consistency_mode, &req.network_mode, &req.volume_mode)?;
        let operation_id = uuid::Uuid::new_v4().to_string();
        self.store
            .create_operation(&operation_id, "snapshot", Some(container_id), None)
            .await?;
        self.store
            .update_operation(&operation_id, "running", None, None, None, None)
            .await?;

        let result: Result<String, String> = async {
            let container = self.store.get_container(container_id).await?;
            let snapshot_id = uuid::Uuid::new_v4().to_string();
            let snapshot_rootfs = self.snapshot_rootfs_path(&snapshot_id);
            copy_dir_recursive(Path::new(&container.rootfs_path), &snapshot_rootfs)?;
            let size_bytes = dir_size_bytes(&snapshot_rootfs);
            let labels_json = serde_json::to_string(&req.labels)
                .map_err(|e| format!("failed to serialize labels: {}", e))?;
            let expires_at = req
                .ttl_seconds
                .map(|ttl| chrono::Utc::now().timestamp() + ttl);
            self.store
                .create_snapshot(NewSnapshot {
                    snapshot_id: &snapshot_id,
                    parent_snapshot_id: None,
                    source_container_id: container_id,
                    rootfs_path: &snapshot_rootfs.to_string_lossy(),
                    consistency_mode: &req.consistency_mode,
                    network_mode: &req.network_mode,
                    volume_mode: &req.volume_mode,
                    labels_json: &labels_json,
                    expires_at,
                    size_bytes,
                })
                .await?;
            Ok(snapshot_id)
        }
        .await;

        match result {
            Ok(snapshot_id) => {
                self.store
                    .update_operation(
                        &operation_id,
                        "succeeded",
                        Some(&snapshot_id),
                        None,
                        None,
                        None,
                    )
                    .await?;
            }
            Err(e) => {
                self.store
                    .update_operation(
                        &operation_id,
                        "failed",
                        None,
                        None,
                        Some("SNAPSHOT_FAILED"),
                        Some(&e),
                    )
                    .await?;
                return Err(e);
            }
        }

        self.store.get_operation(&operation_id).await
    }

    pub async fn fork_container(
        &self,
        container_id: &str,
        req: &ForkContainerRequest,
    ) -> Result<Operation, String> {
        validate_snapshot_modes(&req.consistency_mode, &req.network_mode, &req.volume_mode)?;
        validate_resume_policy(&req.resume_policy)?;

        let operation_id = uuid::Uuid::new_v4().to_string();
        self.store
            .create_operation(&operation_id, "fork", Some(container_id), None)
            .await?;
        self.store
            .update_operation(&operation_id, "running", None, None, None, None)
            .await?;

        let result: Result<(String, String), String> = async {
            let container = self.store.get_container(container_id).await?;

            let snapshot_id = uuid::Uuid::new_v4().to_string();
            let snapshot_rootfs = self.snapshot_rootfs_path(&snapshot_id);
            copy_dir_recursive(Path::new(&container.rootfs_path), &snapshot_rootfs)?;
            let labels_json = serde_json::to_string(&req.labels)
                .map_err(|e| format!("failed to serialize labels: {}", e))?;
            self.store
                .create_snapshot(NewSnapshot {
                    snapshot_id: &snapshot_id,
                    parent_snapshot_id: None,
                    source_container_id: container_id,
                    rootfs_path: &snapshot_rootfs.to_string_lossy(),
                    consistency_mode: &req.consistency_mode,
                    network_mode: &req.network_mode,
                    volume_mode: &req.volume_mode,
                    labels_json: &labels_json,
                    expires_at: None,
                    size_bytes: dir_size_bytes(&snapshot_rootfs),
                })
                .await?;

            let child_id = uuid::Uuid::new_v4().to_string();
            let child_rootfs = self.container_rootfs_path(&child_id);
            copy_dir_recursive(&snapshot_rootfs, &child_rootfs)?;

            let command_json = serde_json::to_string(&container.command)
                .map_err(|e| format!("failed to serialize command: {}", e))?;
            self.store
                .create_container(NewContainer {
                    container_id: &child_id,
                    name: req.name.as_deref(),
                    rootfs_path: &child_rootfs.to_string_lossy(),
                    command_json: &command_json,
                    state: "created",
                    pid: None,
                })
                .await?;

            if req.resume_policy == "immediate" {
                let _ = self.resume_container(&child_id).await?;
            }

            Ok((snapshot_id, child_id))
        }
        .await;

        match result {
            Ok((snapshot_id, child_id)) => {
                self.store
                    .update_operation(
                        &operation_id,
                        "succeeded",
                        Some(&snapshot_id),
                        Some(&child_id),
                        None,
                        None,
                    )
                    .await?;
            }
            Err(e) => {
                self.store
                    .update_operation(
                        &operation_id,
                        "failed",
                        None,
                        None,
                        Some("FORK_FAILED"),
                        Some(&e),
                    )
                    .await?;
                return Err(e);
            }
        }

        self.store.get_operation(&operation_id).await
    }

    pub async fn clone_snapshot(
        &self,
        snapshot_id: &str,
        req: &CloneSnapshotRequest,
    ) -> Result<Operation, String> {
        validate_resume_policy(&req.resume_policy)?;

        let operation_id = uuid::Uuid::new_v4().to_string();
        self.store
            .create_operation(&operation_id, "clone", None, Some(snapshot_id))
            .await?;
        self.store
            .update_operation(
                &operation_id,
                "running",
                Some(snapshot_id),
                None,
                None,
                None,
            )
            .await?;

        let result: Result<String, String> = async {
            let snapshot = self.store.get_snapshot(snapshot_id).await?;
            let child_id = uuid::Uuid::new_v4().to_string();
            let child_rootfs = self.container_rootfs_path(&child_id);
            copy_dir_recursive(Path::new(&snapshot.rootfs_path), &child_rootfs)?;

            let source = self
                .store
                .get_container(&snapshot.source_container_id)
                .await?;
            let command_json = serde_json::to_string(&source.command)
                .map_err(|e| format!("failed to serialize command: {}", e))?;

            self.store
                .create_container(NewContainer {
                    container_id: &child_id,
                    name: req.name.as_deref(),
                    rootfs_path: &child_rootfs.to_string_lossy(),
                    command_json: &command_json,
                    state: "created",
                    pid: None,
                })
                .await?;

            if req.resume_policy == "immediate" {
                let _ = self.resume_container(&child_id).await?;
            }

            Ok(child_id)
        }
        .await;

        match result {
            Ok(child_id) => {
                self.store
                    .update_operation(
                        &operation_id,
                        "succeeded",
                        Some(snapshot_id),
                        Some(&child_id),
                        None,
                        None,
                    )
                    .await?;
            }
            Err(e) => {
                self.store
                    .update_operation(
                        &operation_id,
                        "failed",
                        Some(snapshot_id),
                        None,
                        Some("CLONE_FAILED"),
                        Some(&e),
                    )
                    .await?;
                return Err(e);
            }
        }

        self.store.get_operation(&operation_id).await
    }

    pub async fn resume_container(&self, container_id: &str) -> Result<Operation, String> {
        let operation_id = uuid::Uuid::new_v4().to_string();
        self.store
            .create_operation(&operation_id, "resume", Some(container_id), None)
            .await?;
        self.store
            .update_operation(&operation_id, "running", None, None, None, None)
            .await?;

        let result: Result<(), String> = async {
            let c = self.store.get_container(container_id).await?;
            validate_command(&c.command)?;
            if !Path::new(&c.rootfs_path).exists() {
                return Err(format!("container rootfs missing: {}", c.rootfs_path));
            }

            let mut cmd = Command::new(&c.command[0]);
            if c.command.len() > 1 {
                cmd.args(&c.command[1..]);
            }
            cmd.current_dir(&c.rootfs_path);
            cmd.stdin(std::process::Stdio::null());
            cmd.stdout(std::process::Stdio::null());
            cmd.stderr(std::process::Stdio::null());
            let child = cmd
                .spawn()
                .map_err(|e| format!("failed to spawn process: {}", e))?;
            let pid = child.id().map(|v| v as i64);
            tokio::spawn(async move {
                let mut child = child;
                let _ = child.wait().await;
            });
            self.store
                .update_container_state(container_id, "running", pid)
                .await?;
            Ok(())
        }
        .await;

        match result {
            Ok(()) => {
                self.store
                    .update_operation(
                        &operation_id,
                        "succeeded",
                        None,
                        Some(container_id),
                        None,
                        None,
                    )
                    .await?;
            }
            Err(e) => {
                self.store
                    .update_operation(
                        &operation_id,
                        "failed",
                        None,
                        None,
                        Some("RESUME_FAILED"),
                        Some(&e),
                    )
                    .await?;
                return Err(e);
            }
        }

        self.store.get_operation(&operation_id).await
    }

    pub async fn get_snapshot(&self, snapshot_id: &str) -> Result<Snapshot, String> {
        self.store.get_snapshot(snapshot_id).await
    }

    pub async fn list_snapshots(
        &self,
        container_id: Option<&str>,
    ) -> Result<Vec<Snapshot>, String> {
        self.store.list_snapshots(container_id).await
    }

    pub async fn lineage(&self, snapshot_id: &str) -> Result<Vec<Snapshot>, String> {
        self.store.lineage(snapshot_id).await
    }

    pub async fn pin_snapshot(&self, snapshot_id: &str, pinned: bool) -> Result<Snapshot, String> {
        self.store.set_snapshot_pin(snapshot_id, pinned).await?;
        self.store.get_snapshot(snapshot_id).await
    }

    pub async fn delete_snapshot(&self, snapshot_id: &str) -> Result<(), String> {
        let snapshot = self.store.get_snapshot(snapshot_id).await?;
        self.store.delete_snapshot(snapshot_id).await?;
        let root = PathBuf::from(snapshot.rootfs_path)
            .parent()
            .map(|p| p.to_path_buf());
        if let Some(root) = root {
            let _ = std::fs::remove_dir_all(root);
        }
        Ok(())
    }

    pub async fn get_operation(&self, operation_id: &str) -> Result<Operation, String> {
        self.store.get_operation(operation_id).await
    }

    fn container_rootfs_path(&self, container_id: &str) -> PathBuf {
        self.data_dir
            .join("containers")
            .join(container_id)
            .join("rootfs")
    }

    fn snapshot_rootfs_path(&self, snapshot_id: &str) -> PathBuf {
        self.data_dir
            .join("snapshots")
            .join(snapshot_id)
            .join("rootfs")
    }
}

fn validate_command(command: &[String]) -> Result<(), String> {
    if command.is_empty() {
        return Err("command cannot be empty".to_string());
    }
    if command[0].trim().is_empty() {
        return Err("command program cannot be empty".to_string());
    }
    Ok(())
}

fn validate_snapshot_modes(
    consistency_mode: &str,
    network_mode: &str,
    volume_mode: &str,
) -> Result<(), String> {
    if !["crash-consistent", "app-consistent"].contains(&consistency_mode) {
        return Err("consistency_mode must be crash-consistent or app-consistent".to_string());
    }
    if !["reset", "preserve_ns", "preserve_conn_best_effort"].contains(&network_mode) {
        return Err(
            "network_mode must be reset, preserve_ns, or preserve_conn_best_effort".to_string(),
        );
    }
    if !["exclude", "include_named", "include_all_allowed"].contains(&volume_mode) {
        return Err(
            "volume_mode must be exclude, include_named, or include_all_allowed".to_string(),
        );
    }
    Ok(())
}

fn validate_resume_policy(policy: &str) -> Result<(), String> {
    if !["manual", "immediate"].contains(&policy) {
        return Err("resume_policy must be manual or immediate".to_string());
    }
    Ok(())
}

use crate::models::{Container, Operation, Snapshot};
use sqlx::{Row, SqlitePool};

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
}

pub struct NewContainer<'a> {
    pub container_id: &'a str,
    pub name: Option<&'a str>,
    pub rootfs_path: &'a str,
    pub command_json: &'a str,
    pub state: &'a str,
    pub pid: Option<i64>,
}

pub struct NewSnapshot<'a> {
    pub snapshot_id: &'a str,
    pub parent_snapshot_id: Option<&'a str>,
    pub source_container_id: &'a str,
    pub rootfs_path: &'a str,
    pub consistency_mode: &'a str,
    pub network_mode: &'a str,
    pub volume_mode: &'a str,
    pub labels_json: &'a str,
    pub expires_at: Option<i64>,
    pub size_bytes: i64,
}

impl Store {
    pub async fn new(database_url: &str) -> Result<Self, String> {
        let pool = SqlitePool::connect(database_url)
            .await
            .map_err(|e| format!("failed to connect sqlite: {}", e))?;
        let s = Self { pool };
        s.init().await?;
        Ok(s)
    }

    async fn init(&self) -> Result<(), String> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS containers (
                id TEXT PRIMARY KEY,
                name TEXT,
                rootfs_path TEXT NOT NULL,
                command TEXT NOT NULL,
                state TEXT NOT NULL,
                pid INTEGER,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            )
        "#,
        )
        .execute(&self.pool)
        .await
        .map_err(|e| format!("failed to create containers table: {}", e))?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS snapshots (
                id TEXT PRIMARY KEY,
                parent_snapshot_id TEXT,
                source_container_id TEXT NOT NULL,
                rootfs_path TEXT NOT NULL,
                consistency_mode TEXT NOT NULL,
                network_mode TEXT NOT NULL,
                volume_mode TEXT NOT NULL,
                labels TEXT NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                expires_at INTEGER,
                size_bytes INTEGER NOT NULL
            )
        "#,
        )
        .execute(&self.pool)
        .await
        .map_err(|e| format!("failed to create snapshots table: {}", e))?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS operations (
                id TEXT PRIMARY KEY,
                operation_type TEXT NOT NULL,
                status TEXT NOT NULL,
                snapshot_id TEXT,
                container_id TEXT,
                result_container_id TEXT,
                reason_code TEXT,
                reason_message TEXT,
                warnings TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                completed_at INTEGER
            )
        "#,
        )
        .execute(&self.pool)
        .await
        .map_err(|e| format!("failed to create operations table: {}", e))?;

        Ok(())
    }

    pub async fn create_container(&self, new: NewContainer<'_>) -> Result<(), String> {
        let now = now_ts();
        sqlx::query(
            "INSERT INTO containers (id, name, rootfs_path, command, state, pid, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(new.container_id)
        .bind(new.name)
        .bind(new.rootfs_path)
        .bind(new.command_json)
        .bind(new.state)
        .bind(new.pid)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| format!("failed to create container: {}", e))?;
        Ok(())
    }

    pub async fn update_container_state(
        &self,
        container_id: &str,
        state: &str,
        pid: Option<i64>,
    ) -> Result<(), String> {
        let now = now_ts();
        let result =
            sqlx::query("UPDATE containers SET state = ?, pid = ?, updated_at = ? WHERE id = ?")
                .bind(state)
                .bind(pid)
                .bind(now)
                .bind(container_id)
                .execute(&self.pool)
                .await
                .map_err(|e| format!("failed to update container state: {}", e))?;
        if result.rows_affected() == 0 {
            return Err(format!("container not found: {}", container_id));
        }
        Ok(())
    }

    pub async fn delete_container(&self, container_id: &str) -> Result<(), String> {
        sqlx::query("DELETE FROM containers WHERE id = ?")
            .bind(container_id)
            .execute(&self.pool)
            .await
            .map_err(|e| format!("failed to delete container: {}", e))?;
        Ok(())
    }

    pub async fn get_container(&self, container_id: &str) -> Result<Container, String> {
        let row = sqlx::query("SELECT * FROM containers WHERE id = ?")
            .bind(container_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| format!("failed to read container: {}", e))?
            .ok_or_else(|| format!("container not found: {}", container_id))?;
        row_to_container(&row)
    }

    pub async fn list_containers(&self) -> Result<Vec<Container>, String> {
        let rows = sqlx::query("SELECT * FROM containers ORDER BY created_at DESC")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| format!("failed to list containers: {}", e))?;
        rows.iter().map(row_to_container).collect()
    }

    pub async fn create_snapshot(&self, new: NewSnapshot<'_>) -> Result<(), String> {
        let now = now_ts();
        sqlx::query(
            "INSERT INTO snapshots (id, parent_snapshot_id, source_container_id, rootfs_path, consistency_mode, network_mode, volume_mode, labels, pinned, created_at, expires_at, size_bytes) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?)",
        )
        .bind(new.snapshot_id)
        .bind(new.parent_snapshot_id)
        .bind(new.source_container_id)
        .bind(new.rootfs_path)
        .bind(new.consistency_mode)
        .bind(new.network_mode)
        .bind(new.volume_mode)
        .bind(new.labels_json)
        .bind(now)
        .bind(new.expires_at)
        .bind(new.size_bytes)
        .execute(&self.pool)
        .await
        .map_err(|e| format!("failed to create snapshot: {}", e))?;
        Ok(())
    }

    pub async fn get_snapshot(&self, snapshot_id: &str) -> Result<Snapshot, String> {
        let row = sqlx::query("SELECT * FROM snapshots WHERE id = ?")
            .bind(snapshot_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| format!("failed to read snapshot: {}", e))?
            .ok_or_else(|| format!("snapshot not found: {}", snapshot_id))?;
        row_to_snapshot(&row)
    }

    pub async fn list_snapshots(
        &self,
        container_id: Option<&str>,
    ) -> Result<Vec<Snapshot>, String> {
        let rows = if let Some(container_id) = container_id {
            sqlx::query(
                "SELECT * FROM snapshots WHERE source_container_id = ? ORDER BY created_at DESC",
            )
            .bind(container_id)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| format!("failed to list snapshots: {}", e))?
        } else {
            sqlx::query("SELECT * FROM snapshots ORDER BY created_at DESC")
                .fetch_all(&self.pool)
                .await
                .map_err(|e| format!("failed to list snapshots: {}", e))?
        };
        rows.iter().map(row_to_snapshot).collect()
    }

    pub async fn lineage(&self, snapshot_id: &str) -> Result<Vec<Snapshot>, String> {
        let mut out = Vec::new();
        let mut cursor = Some(snapshot_id.to_string());
        while let Some(id) = cursor {
            let snap = self.get_snapshot(&id).await?;
            cursor = snap.parent_snapshot_id.clone();
            out.push(snap);
        }
        Ok(out)
    }

    pub async fn set_snapshot_pin(&self, snapshot_id: &str, pinned: bool) -> Result<(), String> {
        let result = sqlx::query("UPDATE snapshots SET pinned = ? WHERE id = ?")
            .bind(if pinned { 1 } else { 0 })
            .bind(snapshot_id)
            .execute(&self.pool)
            .await
            .map_err(|e| format!("failed to set pin: {}", e))?;
        if result.rows_affected() == 0 {
            return Err(format!("snapshot not found: {}", snapshot_id));
        }
        Ok(())
    }

    pub async fn delete_snapshot(&self, snapshot_id: &str) -> Result<(), String> {
        let snapshot = self.get_snapshot(snapshot_id).await?;
        if snapshot.pinned {
            return Err("snapshot is pinned".to_string());
        }
        sqlx::query("DELETE FROM snapshots WHERE id = ?")
            .bind(snapshot_id)
            .execute(&self.pool)
            .await
            .map_err(|e| format!("failed to delete snapshot: {}", e))?;
        Ok(())
    }

    pub async fn create_operation(
        &self,
        operation_id: &str,
        operation_type: &str,
        container_id: Option<&str>,
        snapshot_id: Option<&str>,
    ) -> Result<(), String> {
        let now = now_ts();
        sqlx::query("INSERT INTO operations (id, operation_type, status, container_id, snapshot_id, warnings, created_at, updated_at) VALUES (?, ?, 'pending', ?, ?, '[]', ?, ?)")
            .bind(operation_id)
            .bind(operation_type)
            .bind(container_id)
            .bind(snapshot_id)
            .bind(now)
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(|e| format!("failed to create operation: {}", e))?;
        Ok(())
    }

    pub async fn update_operation(
        &self,
        operation_id: &str,
        status: &str,
        snapshot_id: Option<&str>,
        result_container_id: Option<&str>,
        reason_code: Option<&str>,
        reason_message: Option<&str>,
    ) -> Result<(), String> {
        let now = now_ts();
        let completed_at = if status == "succeeded" || status == "failed" {
            Some(now)
        } else {
            None
        };
        let result = sqlx::query("UPDATE operations SET status = ?, snapshot_id = COALESCE(?, snapshot_id), result_container_id = ?, reason_code = ?, reason_message = ?, updated_at = ?, completed_at = ? WHERE id = ?")
            .bind(status)
            .bind(snapshot_id)
            .bind(result_container_id)
            .bind(reason_code)
            .bind(reason_message)
            .bind(now)
            .bind(completed_at)
            .bind(operation_id)
            .execute(&self.pool)
            .await
            .map_err(|e| format!("failed to update operation: {}", e))?;
        if result.rows_affected() == 0 {
            return Err(format!("operation not found: {}", operation_id));
        }
        Ok(())
    }

    pub async fn get_operation(&self, operation_id: &str) -> Result<Operation, String> {
        let row = sqlx::query("SELECT * FROM operations WHERE id = ?")
            .bind(operation_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| format!("failed to read operation: {}", e))?
            .ok_or_else(|| format!("operation not found: {}", operation_id))?;
        row_to_operation(&row)
    }
}

fn now_ts() -> i64 {
    chrono::Utc::now().timestamp()
}

fn row_to_container(row: &sqlx::sqlite::SqliteRow) -> Result<Container, String> {
    let command_json: String = row.get("command");
    let command: Vec<String> = serde_json::from_str(&command_json)
        .map_err(|e| format!("invalid container command format: {}", e))?;
    Ok(Container {
        container_id: row.get("id"),
        name: row.get("name"),
        rootfs_path: row.get("rootfs_path"),
        command,
        state: row.get("state"),
        pid: row.get("pid"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    })
}

fn row_to_snapshot(row: &sqlx::sqlite::SqliteRow) -> Result<Snapshot, String> {
    Ok(Snapshot {
        snapshot_id: row.get("id"),
        parent_snapshot_id: row.get("parent_snapshot_id"),
        source_container_id: row.get("source_container_id"),
        rootfs_path: row.get("rootfs_path"),
        consistency_mode: row.get("consistency_mode"),
        network_mode: row.get("network_mode"),
        volume_mode: row.get("volume_mode"),
        labels: serde_json::from_str::<serde_json::Value>(&row.get::<String, _>("labels"))
            .unwrap_or_else(|_| serde_json::json!({})),
        pinned: row.get::<i64, _>("pinned") != 0,
        created_at: row.get("created_at"),
        expires_at: row.get("expires_at"),
        size_bytes: row.get("size_bytes"),
    })
}

fn row_to_operation(row: &sqlx::sqlite::SqliteRow) -> Result<Operation, String> {
    Ok(Operation {
        operation_id: row.get("id"),
        operation_type: row.get("operation_type"),
        status: row.get("status"),
        snapshot_id: row.get("snapshot_id"),
        container_id: row.get("container_id"),
        result_container_id: row.get("result_container_id"),
        reason_code: row.get("reason_code"),
        reason_message: row.get("reason_message"),
        warnings: serde_json::from_str::<Vec<String>>(&row.get::<String, _>("warnings"))
            .unwrap_or_default(),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
        completed_at: row.get("completed_at"),
    })
}

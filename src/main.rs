mod fs;
mod models;
mod service;
mod store;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use models::{
    CloneSnapshotRequest, CreateContainerRequest, ErrorResponse, ForkContainerRequest,
    ListContainersResponse, ListSnapshotsQuery, ListSnapshotsResponse, SnapshotContainerRequest,
    SnapshotLineageResponse, SuccessResponse,
};
use service::LoomService;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
struct AppState {
    service: Arc<LoomService>,
}

#[tokio::main]
async fn main() -> Result<(), String> {
    init_tracing();

    let data_dir = std::env::var("LOOM_DATA_DIR").unwrap_or_else(|_| "./data".to_string());
    let data_dir = PathBuf::from(data_dir);
    std::fs::create_dir_all(&data_dir)
        .map_err(|e| format!("failed to create LOOM_DATA_DIR: {}", e))?;

    let db_path = data_dir.join("loom.db");
    if !db_path.exists() {
        std::fs::File::create(&db_path)
            .map_err(|e| format!("failed to create sqlite file {}: {}", db_path.display(), e))?;
    }
    let db_url = format!("sqlite://{}", db_path.to_string_lossy());
    let service = Arc::new(LoomService::new(&db_url, data_dir).await?);

    let state = AppState { service };
    let app = Router::new()
        .route("/health", get(health))
        .route(
            "/api/containers",
            post(create_container).get(list_containers),
        )
        .route(
            "/api/containers/{id}",
            get(get_container).delete(delete_container),
        )
        .route("/api/containers/{id}/kill", post(kill_container))
        .route("/api/containers/{id}/snapshot", post(snapshot_container))
        .route("/api/containers/{id}/fork", post(fork_container))
        .route("/api/containers/{id}/resume", post(resume_container))
        .route("/api/snapshots", get(list_snapshots))
        .route(
            "/api/snapshots/{id}",
            get(get_snapshot).delete(delete_snapshot),
        )
        .route("/api/snapshots/{id}/lineage", get(get_lineage))
        .route("/api/snapshots/{id}/pin", post(pin_snapshot))
        .route("/api/snapshots/{id}/unpin", post(unpin_snapshot))
        .route("/api/snapshots/{id}/clone", post(clone_snapshot))
        .route("/api/operations/{id}", get(get_operation))
        .with_state(state);

    let addr = std::env::var("LOOM_HTTP_ADDR").unwrap_or_else(|_| "127.0.0.1:18090".to_string());
    let addr: SocketAddr = addr
        .parse()
        .map_err(|e| format!("invalid LOOM_HTTP_ADDR '{}': {}", addr, e))?;

    tracing::info!("loom listening on {}", addr);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("failed to bind: {}", e))?;
    axum::serve(listener, app)
        .await
        .map_err(|e| format!("server error: {}", e))
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

async fn health() -> Json<SuccessResponse> {
    Json(SuccessResponse {
        success: true,
        message: Some("ok".to_string()),
    })
}

async fn create_container(
    State(state): State<AppState>,
    Json(req): Json<CreateContainerRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .create_container(&req)
        .await
        .map(|(container, operation)| {
            let body = serde_json::json!({
                "container": container,
                "operation": operation,
            });
            (StatusCode::CREATED, Json(body))
        })
        .map_err(internal_error)
}

async fn list_containers(
    State(state): State<AppState>,
) -> Result<Json<ListContainersResponse>, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .list_containers()
        .await
        .map(|containers| Json(ListContainersResponse { containers }))
        .map_err(internal_error)
}

async fn get_container(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<models::Container>, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .get_container(&id)
        .await
        .map(Json)
        .map_err(not_found_or_internal)
}

async fn kill_container(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<SuccessResponse>, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .kill_container(&id)
        .await
        .map(|_| {
            Json(SuccessResponse {
                success: true,
                message: Some("container killed".to_string()),
            })
        })
        .map_err(not_found_or_internal)
}

async fn delete_container(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .delete_container(&id)
        .await
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(not_found_or_internal)
}

async fn snapshot_container(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SnapshotContainerRequest>,
) -> Result<(StatusCode, Json<models::Operation>), (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .snapshot_container(&id, &req)
        .await
        .map(|op| (StatusCode::ACCEPTED, Json(op)))
        .map_err(internal_error)
}

async fn fork_container(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<ForkContainerRequest>,
) -> Result<(StatusCode, Json<models::Operation>), (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .fork_container(&id, &req)
        .await
        .map(|op| (StatusCode::ACCEPTED, Json(op)))
        .map_err(internal_error)
}

async fn clone_snapshot(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<CloneSnapshotRequest>,
) -> Result<(StatusCode, Json<models::Operation>), (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .clone_snapshot(&id, &req)
        .await
        .map(|op| (StatusCode::ACCEPTED, Json(op)))
        .map_err(internal_error)
}

async fn resume_container(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<models::Operation>, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .resume_container(&id)
        .await
        .map(Json)
        .map_err(internal_error)
}

async fn get_snapshot(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<models::Snapshot>, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .get_snapshot(&id)
        .await
        .map(Json)
        .map_err(not_found_or_internal)
}

async fn list_snapshots(
    State(state): State<AppState>,
    Query(query): Query<ListSnapshotsQuery>,
) -> Result<Json<ListSnapshotsResponse>, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .list_snapshots(query.container_id.as_deref())
        .await
        .map(|snapshots| Json(ListSnapshotsResponse { snapshots }))
        .map_err(internal_error)
}

async fn get_lineage(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<SnapshotLineageResponse>, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .lineage(&id)
        .await
        .map(|lineage| Json(SnapshotLineageResponse { lineage }))
        .map_err(not_found_or_internal)
}

async fn pin_snapshot(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<models::Snapshot>, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .pin_snapshot(&id, true)
        .await
        .map(Json)
        .map_err(not_found_or_internal)
}

async fn unpin_snapshot(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<models::Snapshot>, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .pin_snapshot(&id, false)
        .await
        .map(Json)
        .map_err(not_found_or_internal)
}

async fn delete_snapshot(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .delete_snapshot(&id)
        .await
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(not_found_or_internal)
}

async fn get_operation(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<models::Operation>, (StatusCode, Json<ErrorResponse>)> {
    state
        .service
        .get_operation(&id)
        .await
        .map(Json)
        .map_err(not_found_or_internal)
}

fn internal_error(e: String) -> (StatusCode, Json<ErrorResponse>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorResponse::new(e)),
    )
}

fn not_found_or_internal(e: String) -> (StatusCode, Json<ErrorResponse>) {
    if e.contains("not found") {
        (StatusCode::NOT_FOUND, Json(ErrorResponse::new(e)))
    } else if e.contains("pinned") {
        (StatusCode::CONFLICT, Json(ErrorResponse::new(e)))
    } else {
        internal_error(e)
    }
}

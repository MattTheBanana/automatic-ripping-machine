use std::net::SocketAddr;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Html;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use tower_http::trace::TraceLayer;

use crate::config::ArmConfig;
use crate::drive::{scan_drives, DriveInfo};
use crate::store::{JobSummary, Store};

#[derive(Clone)]
struct AppState {
    store: Store,
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
    version: &'static str,
}

pub async fn serve(config: ArmConfig, store: Store) -> anyhow::Result<()> {
    let host = if config.webserver_ip == "x.x.x.x" || config.webserver_ip.trim().is_empty() {
        "0.0.0.0"
    } else {
        config.webserver_ip.as_str()
    };
    let address: SocketAddr = format!("{host}:{}", config.webserver_port).parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    let state = AppState { store };

    let app = Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/api/v1/drives", get(list_drives))
        .route("/api/v1/jobs", get(list_jobs))
        .with_state(state)
        .layer(TraceLayer::new_for_http());

    tracing::info!(%address, "starting experimental Rust ARM read-only web service");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn index() -> Html<&'static str> {
    Html(include_str!("../static/index.html"))
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "arm-rs",
        version: env!("CARGO_PKG_VERSION"),
    })
}

async fn list_drives() -> Result<Json<Vec<DriveInfo>>, (StatusCode, String)> {
    scan_drives()
        .map(Json)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))
}

async fn list_jobs(
    State(state): State<AppState>,
) -> Result<Json<Vec<JobSummary>>, (StatusCode, String)> {
    state
        .store
        .list_jobs(100)
        .await
        .map(Json)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))
}

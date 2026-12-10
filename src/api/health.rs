use axum::response::IntoResponse;
use axum::Json;
use serde::Serialize;

#[derive(Serialize)]
struct HealthBody {
    status: &'static str,
}

/// Process liveness. Does not check Postgres, Redis, or Solana.
pub async fn health() -> impl IntoResponse {
    Json(HealthBody { status: "ok" })
}

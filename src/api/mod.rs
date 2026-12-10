mod error;
mod health;
mod service;
mod withdrawals;

#[cfg(test)]
mod tests;

use axum::routing::{get, post};
use axum::Router;

use crate::db::WithdrawalRepository;
use crate::queue::WithdrawalQueue;

#[derive(Clone)]
pub struct AppState {
    pub repo: WithdrawalRepository,
    pub queue: WithdrawalQueue,
}

/// HTTP surface: liveness plus the withdrawal request API.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/health", get(health::health))
        .route("/withdrawals", post(withdrawals::create))
        .route("/withdrawals/{id}", get(withdrawals::show))
}

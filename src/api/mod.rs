mod error;
mod health;
mod service;
mod withdrawals;

#[cfg(test)]
mod tests;

use axum::routing::{get, post};
use axum::Router;

use crate::db::WithdrawalRepository;

/// HTTP surface: liveness plus the withdrawal request API.
pub fn router() -> Router<WithdrawalRepository> {
    Router::new()
        .route("/health", get(health::health))
        .route("/withdrawals", post(withdrawals::create))
        .route("/withdrawals/{id}", get(withdrawals::show))
}

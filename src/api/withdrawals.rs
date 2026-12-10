use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use uuid::Uuid;

use crate::domain::{CreateWithdrawal, Withdrawal, WithdrawalStatus};

use super::error::ApiError;
use super::service::{create_withdrawal, CreateError, CreateOutcome};
use super::AppState;

#[derive(Serialize)]
struct WithdrawalBody {
    id: Uuid,
    amount: String,
    mint: String,
    destination: String,
    status: WithdrawalStatus,
    settlement_ref: Option<String>,
    last_error: Option<String>,
}

impl From<Withdrawal> for WithdrawalBody {
    fn from(withdrawal: Withdrawal) -> Self {
        Self {
            id: withdrawal.id,
            amount: withdrawal.amount.to_string(),
            mint: withdrawal.mint,
            destination: withdrawal.destination,
            status: withdrawal.status,
            settlement_ref: withdrawal.settlement_ref,
            last_error: withdrawal.last_error,
        }
    }
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<CreateWithdrawal>, JsonRejection>,
) -> Result<Response, ApiError> {
    let key = idempotency_key(&headers)?;
    let Json(request) = body.map_err(|error| {
        tracing::debug!(%error, "rejected withdrawal body");
        ApiError::BadRequest("invalid body")
    })?;

    match create_withdrawal(&state.repo, &state.queue, &key, request).await {
        Ok(CreateOutcome::Created(withdrawal)) => {
            Ok((StatusCode::CREATED, Json(WithdrawalBody::from(withdrawal))).into_response())
        }
        Ok(CreateOutcome::Replay(withdrawal)) => {
            Ok((StatusCode::OK, Json(WithdrawalBody::from(withdrawal))).into_response())
        }
        Err(CreateError::Invalid(message)) => Err(ApiError::BadRequest(message)),
        Err(CreateError::BodyMismatch) => Err(ApiError::BodyMismatch),
        Err(CreateError::Db(error)) => Err(ApiError::from(error)),
        Err(CreateError::Queue(error)) => Err(ApiError::Internal(error.into())),
    }
}

pub async fn show(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    match state.repo.find_by_id(id).await {
        Ok(Some(withdrawal)) => Ok(Json(WithdrawalBody::from(withdrawal)).into_response()),
        Ok(None) => Err(ApiError::NotFound),
        Err(error) => Err(ApiError::from(error)),
    }
}

fn idempotency_key(headers: &HeaderMap) -> Result<String, ApiError> {
    let Some(value) = headers.get("idempotency-key") else {
        return Err(ApiError::BadRequest("Idempotency-Key header is required"));
    };
    let Ok(raw) = value.to_str() else {
        return Err(ApiError::BadRequest("Idempotency-Key header is required"));
    };
    let key = raw.trim();
    if key.is_empty() || key.len() > 255 {
        return Err(ApiError::BadRequest("Idempotency-Key header is required"));
    }
    Ok(key.to_string())
}

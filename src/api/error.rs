use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;

pub enum ApiError {
    BadRequest(&'static str),
    NotFound,
    BodyMismatch,
    Internal(anyhow::Error),
}

#[derive(Serialize)]
struct ErrorBody {
    error: &'static str,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message),
            Self::NotFound => (StatusCode::NOT_FOUND, "withdrawal not found"),
            Self::BodyMismatch => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "idempotency key already used with a different body",
            ),
            Self::Internal(error) => {
                tracing::error!(%error, "withdrawal request failed");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error")
            }
        };
        (status, Json(ErrorBody { error: message })).into_response()
    }
}

impl From<crate::db::RepoError> for ApiError {
    fn from(error: crate::db::RepoError) -> Self {
        Self::Internal(error.into())
    }
}

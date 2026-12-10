use crate::db::{InsertError, RepoError, WithdrawalRepository};
use crate::domain::{CreateWithdrawal, NewWithdrawal, Withdrawal};

pub enum CreateOutcome {
    Created(Withdrawal),
    Replay(Withdrawal),
}

pub enum CreateError {
    Invalid(&'static str),
    BodyMismatch,
    Db(RepoError),
}

/// Accept a withdrawal or replay the existing row.
///
/// The queue is intentionally not used here. Phase 2 enqueues after a new insert.
pub async fn create_withdrawal(
    repo: &WithdrawalRepository,
    idempotency_key: &str,
    request: CreateWithdrawal,
) -> Result<CreateOutcome, CreateError> {
    let request = request.validate().map_err(CreateError::Invalid)?;
    if let Some(existing) = repo
        .find_by_idempotency_key(idempotency_key)
        .await
        .map_err(CreateError::Db)?
    {
        return same_or_mismatch(existing, &request);
    }

    match repo.insert_accepted(idempotency_key, &request).await {
        Ok(created) => Ok(CreateOutcome::Created(created)),
        Err(InsertError::Duplicate) => {
            let existing = repo
                .find_by_idempotency_key(idempotency_key)
                .await
                .map_err(CreateError::Db)?
                .ok_or_else(|| {
                    CreateError::Db(RepoError::StoredRow(
                        "unique idempotency key disappeared before reread".into(),
                    ))
                })?;
            same_or_mismatch(existing, &request)
        }
        Err(InsertError::Other(error)) => Err(CreateError::Db(error)),
    }
}

fn same_or_mismatch(
    existing: Withdrawal,
    request: &NewWithdrawal,
) -> Result<CreateOutcome, CreateError> {
    if existing.same_request(request) {
        Ok(CreateOutcome::Replay(existing))
    } else {
        Err(CreateError::BodyMismatch)
    }
}

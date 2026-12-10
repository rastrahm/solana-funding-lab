use crate::db::{InsertError, RepoError, WithdrawalRepository};
use crate::domain::{CreateWithdrawal, NewWithdrawal, Withdrawal};
use crate::queue::{QueueError, WithdrawalJob, WithdrawalQueue};

pub enum CreateOutcome {
    Created(Withdrawal),
    Replay(Withdrawal),
}

pub enum CreateError {
    Invalid(&'static str),
    BodyMismatch,
    Db(RepoError),
    Queue(QueueError),
}

/// Accept a withdrawal or replay the existing row.
///
/// A new row is enqueued only after the insert commits. A replay does not enqueue.
pub async fn create_withdrawal(
    repo: &WithdrawalRepository,
    queue: &WithdrawalQueue,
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
        Ok(created) => {
            queue
                .enqueue(&WithdrawalJob::first(created.id))
                .await
                .map_err(CreateError::Queue)?;
            Ok(CreateOutcome::Created(created))
        }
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

use crate::db::{RepoError, WithdrawalRepository};
use crate::queue::{QueueError, WithdrawalJob, WithdrawalQueue};
use crate::rail::{SettlementOutcome, SettlementRail};

/// A transient failure may be tried this many times. A definitive failure stops at once.
pub const MAX_ATTEMPTS: u32 = 3;

pub struct WithdrawalWorker<R> {
    repo: WithdrawalRepository,
    queue: WithdrawalQueue,
    rail: R,
    max_attempts: u32,
}

#[derive(Debug)]
pub enum WorkerError {
    Db(RepoError),
    Queue(QueueError),
}

impl std::fmt::Display for WorkerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Db(error) => write!(formatter, "{error}"),
            Self::Queue(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for WorkerError {}

impl<R> WithdrawalWorker<R>
where
    R: SettlementRail,
{
    pub fn new(repo: WithdrawalRepository, queue: WithdrawalQueue, rail: R) -> Self {
        Self {
            repo,
            queue,
            rail,
            max_attempts: MAX_ATTEMPTS,
        }
    }

    pub async fn run(self) {
        loop {
            match self.queue.dequeue().await {
                Ok(Some(job)) => {
                    if let Err(error) = self.handle(job).await {
                        tracing::error!(%error, "withdrawal job failed");
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::error!(%error, "withdrawal queue read failed");
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            }
        }
    }

    pub async fn handle(&self, job: WithdrawalJob) -> Result<(), WorkerError> {
        let Some(current) = self
            .repo
            .find_by_id(job.withdrawal_id)
            .await
            .map_err(WorkerError::Db)?
        else {
            tracing::warn!(id = %job.withdrawal_id, "withdrawal job has no row");
            return Ok(());
        };
        if current.status.is_terminal() {
            return Ok(());
        }

        let Some(claimed) = self
            .repo
            .claim_attempt(job.withdrawal_id, job.attempt)
            .await
            .map_err(WorkerError::Db)?
        else {
            return Ok(());
        };

        match self.rail.settle(&claimed).await {
            SettlementOutcome::Confirmed { settlement_ref } => {
                let updated = self
                    .repo
                    .mark_settled(claimed.id, job.attempt, &settlement_ref)
                    .await
                    .map_err(WorkerError::Db)?;
                if updated {
                    tracing::info!(id = %claimed.id, %settlement_ref, "withdrawal settled");
                }
            }
            SettlementOutcome::Definitive { reason } => {
                self.fail(claimed.id, job.attempt, &reason).await?;
            }
            SettlementOutcome::Transient { reason } => {
                if job.attempt >= self.max_attempts {
                    self.fail(claimed.id, job.attempt, &reason).await?;
                } else {
                    let _ = self
                        .repo
                        .record_retry_error(claimed.id, job.attempt, &reason)
                        .await;
                    let next = WithdrawalJob {
                        withdrawal_id: claimed.id,
                        attempt: job.attempt + 1,
                    };
                    self.queue
                        .enqueue(&next)
                        .await
                        .map_err(WorkerError::Queue)?;
                    tracing::info!(id = %claimed.id, attempt = job.attempt, "withdrawal retry scheduled");
                }
            }
        }
        Ok(())
    }

    async fn fail(&self, id: uuid::Uuid, attempt: u32, reason: &str) -> Result<(), WorkerError> {
        self.repo
            .mark_failed(id, attempt, reason)
            .await
            .map_err(WorkerError::Db)?;
        tracing::info!(%id, attempt, %reason, "withdrawal failed");
        Ok(())
    }
}

mod worker;

use redis::aio::MultiplexedConnection;
use uuid::Uuid;

pub use worker::WithdrawalWorker;

#[cfg(test)]
pub use worker::MAX_ATTEMPTS;

/// One delivery of a withdrawal. `attempt` starts at 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithdrawalJob {
    pub withdrawal_id: Uuid,
    pub attempt: u32,
}

impl WithdrawalJob {
    pub fn first(withdrawal_id: Uuid) -> Self {
        Self {
            withdrawal_id,
            attempt: 1,
        }
    }

    pub(crate) fn encode(&self) -> String {
        format!("{}:{}", self.withdrawal_id, self.attempt)
    }

    pub(crate) fn decode(raw: &str) -> Result<Self, QueueError> {
        let (id, attempt) = raw.split_once(':').ok_or_else(|| {
            QueueError::Payload(format!("withdrawal job {raw} is missing an attempt"))
        })?;
        let withdrawal_id = Uuid::parse_str(id)
            .map_err(|_| QueueError::Payload(format!("withdrawal job {raw} has a bad id")))?;
        let attempt: u32 = attempt
            .parse()
            .map_err(|_| QueueError::Payload(format!("withdrawal job {raw} has a bad attempt")))?;
        if attempt == 0 {
            return Err(QueueError::Payload(format!(
                "withdrawal job {raw} has attempt 0"
            )));
        }
        Ok(Self {
            withdrawal_id,
            attempt,
        })
    }
}

#[derive(Clone)]
pub struct WithdrawalQueue {
    connection: MultiplexedConnection,
    key: String,
}

#[derive(Debug)]
pub enum QueueError {
    Redis(redis::RedisError),
    Payload(String),
}

impl std::fmt::Display for QueueError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Redis(error) => write!(formatter, "{error}"),
            Self::Payload(message) => write!(formatter, "{message}"),
        }
    }
}

impl std::error::Error for QueueError {}

impl WithdrawalQueue {
    pub async fn connect(redis_url: &str, key: &str) -> anyhow::Result<Self> {
        let client = redis::Client::open(redis_url)?;
        let connection = client.get_multiplexed_async_connection().await?;
        Ok(Self {
            connection,
            key: key.to_string(),
        })
    }

    pub async fn enqueue(&self, job: &WithdrawalJob) -> Result<(), QueueError> {
        let mut connection = self.connection.clone();
        let _: i64 = redis::cmd("RPUSH")
            .arg(&self.key)
            .arg(job.encode())
            .query_async(&mut connection)
            .await
            .map_err(QueueError::Redis)?;
        Ok(())
    }

    /// Block for up to five seconds. `Ok(None)` means the list stayed empty.
    pub async fn dequeue(&self) -> Result<Option<WithdrawalJob>, QueueError> {
        let mut connection = self.connection.clone();
        let popped: Option<(String, String)> = redis::cmd("BLPOP")
            .arg(&self.key)
            .arg(5i64)
            .query_async(&mut connection)
            .await
            .map_err(QueueError::Redis)?;
        match popped {
            Some((_key, payload)) => Ok(Some(WithdrawalJob::decode(&payload)?)),
            None => Ok(None),
        }
    }

    #[cfg(test)]
    pub async fn try_dequeue(&self) -> Result<Option<WithdrawalJob>, QueueError> {
        let mut connection = self.connection.clone();
        let payload: Option<String> = redis::cmd("LPOP")
            .arg(&self.key)
            .query_async(&mut connection)
            .await
            .map_err(QueueError::Redis)?;
        payload
            .map(|payload| WithdrawalJob::decode(&payload))
            .transpose()
    }

    #[cfg(test)]
    pub async fn len(&self) -> Result<u64, QueueError> {
        let mut connection = self.connection.clone();
        redis::cmd("LLEN")
            .arg(&self.key)
            .query_async(&mut connection)
            .await
            .map_err(QueueError::Redis)
    }
}

#[cfg(test)]
mod tests;

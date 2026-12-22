const COLUMNS: &str = "id, amount::text AS amount, mint, destination, status, settlement_ref, last_error, idempotency_key";

use sqlx::PgPool;
use uuid::Uuid;

use crate::domain::{NewWithdrawal, PendingTransfer, Withdrawal, WithdrawalStatus};

#[derive(Clone)]
pub struct WithdrawalRepository {
    pool: PgPool,
}

#[derive(Debug)]
pub enum InsertError {
    Duplicate,
    Other(RepoError),
}

#[derive(Debug)]
pub enum RepoError {
    Db(sqlx::Error),
    StoredRow(String),
}

impl WithdrawalRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find_by_idempotency_key(
        &self,
        key: &str,
    ) -> Result<Option<Withdrawal>, RepoError> {
        self.find_one(
            &format!("SELECT {COLUMNS} FROM withdrawals WHERE idempotency_key = $1"),
            key,
        )
        .await
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Withdrawal>, RepoError> {
        let sql = format!("SELECT {COLUMNS} FROM withdrawals WHERE id = $1");
        let row = sqlx::query_as::<_, WithdrawalRow>(&sql)
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(RepoError::Db)?;
        row.map(WithdrawalRow::into_withdrawal).transpose()
    }

    pub async fn insert_accepted(
        &self,
        key: &str,
        request: &NewWithdrawal,
    ) -> Result<Withdrawal, InsertError> {
        let id = Uuid::new_v4();
        let sql = format!(
            r#"
            INSERT INTO withdrawals (id, idempotency_key, amount, mint, destination, status)
            VALUES ($1, $2, CAST($3 AS NUMERIC(20, 0)), $4, $5, 'accepted')
            RETURNING {COLUMNS}
            "#
        );
        let row = sqlx::query_as::<_, WithdrawalRow>(&sql)
            .bind(id)
            .bind(key)
            .bind(request.amount.to_string())
            .bind(&request.mint)
            .bind(&request.destination)
            .fetch_one(&self.pool)
            .await
            .map_err(|error| {
                if error
                    .as_database_error()
                    .is_some_and(|db| db.is_unique_violation())
                {
                    InsertError::Duplicate
                } else {
                    InsertError::Other(RepoError::Db(error))
                }
            })?;
        row.into_withdrawal().map_err(InsertError::Other)
    }

    /// Claim attempt 1 from `accepted`, or a later attempt from `processing`.
    ///
    /// The update is a compare-and-set: a second worker asking for the same attempt gets nothing.
    pub async fn claim_attempt(
        &self,
        id: Uuid,
        attempt: u32,
    ) -> Result<Option<Withdrawal>, RepoError> {
        let attempt = i32::try_from(attempt)
            .map_err(|_| RepoError::StoredRow("attempt does not fit in the database".into()))?;
        if attempt < 1 {
            return Err(RepoError::StoredRow("attempt must be at least 1".into()));
        }
        if attempt == 1 {
            self.claim_first(id).await
        } else {
            self.claim_retry(id, attempt).await
        }
    }

    pub async fn mark_settled(
        &self,
        id: Uuid,
        attempt: u32,
        settlement_ref: &str,
    ) -> Result<bool, RepoError> {
        let attempt = attempt_as_i32(attempt)?;
        let result = sqlx::query(
            r#"
            UPDATE withdrawals
            SET status = 'settled',
                settlement_ref = $3,
                last_error = NULL,
                updated_at = now()
            WHERE id = $1 AND status = 'processing' AND attempt_count = $2
            "#,
        )
        .bind(id)
        .bind(attempt)
        .bind(settlement_ref)
        .execute(&self.pool)
        .await
        .map_err(RepoError::Db)?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn mark_failed(
        &self,
        id: Uuid,
        attempt: u32,
        reason: &str,
    ) -> Result<bool, RepoError> {
        let attempt = attempt_as_i32(attempt)?;
        let result = sqlx::query(
            r#"
            UPDATE withdrawals
            SET status = 'failed',
                last_error = $3,
                updated_at = now()
            WHERE id = $1 AND status = 'processing' AND attempt_count = $2
            "#,
        )
        .bind(id)
        .bind(attempt)
        .bind(reason)
        .execute(&self.pool)
        .await
        .map_err(RepoError::Db)?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn record_retry_error(
        &self,
        id: Uuid,
        attempt: u32,
        reason: &str,
    ) -> Result<bool, RepoError> {
        let attempt = attempt_as_i32(attempt)?;
        let result = sqlx::query(
            r#"
            UPDATE withdrawals
            SET last_error = $3, updated_at = now()
            WHERE id = $1 AND status = 'processing' AND attempt_count = $2
            "#,
        )
        .bind(id)
        .bind(attempt)
        .bind(reason)
        .execute(&self.pool)
        .await
        .map_err(RepoError::Db)?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn load_pending(&self, id: Uuid) -> Result<Option<PendingTransfer>, RepoError> {
        let row = sqlx::query_as::<_, PendingRow>(
            r#"
            SELECT pending_signature, signed_tx, last_valid_block_height
            FROM withdrawals
            WHERE id = $1
            "#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(RepoError::Db)?;
        match row {
            Some(row) => row.into_pending(),
            None => Ok(None),
        }
    }

    /// Replace the pending transfer. Call this only while the row is `processing`,
    /// and only before the transaction is broadcast.
    pub async fn save_pending(&self, id: Uuid, pending: &PendingTransfer) -> Result<(), RepoError> {
        let height = i64::try_from(pending.last_valid_block_height).map_err(|_| {
            RepoError::StoredRow("last valid block height does not fit in the database".into())
        })?;
        let result = sqlx::query(
            r#"
            UPDATE withdrawals
            SET pending_signature = $2,
                signed_tx = $3,
                last_valid_block_height = $4,
                updated_at = now()
            WHERE id = $1 AND status = 'processing'
            "#,
        )
        .bind(id)
        .bind(&pending.signature)
        .bind(&pending.signed_tx)
        .bind(height)
        .execute(&self.pool)
        .await
        .map_err(RepoError::Db)?;
        if result.rows_affected() == 1 {
            Ok(())
        } else {
            Err(RepoError::StoredRow(
                "pending transfer was not stored".into(),
            ))
        }
    }

    async fn claim_first(&self, id: Uuid) -> Result<Option<Withdrawal>, RepoError> {
        let sql = format!(
            r#"
            UPDATE withdrawals
            SET status = 'processing', attempt_count = 1, updated_at = now()
            WHERE id = $1 AND status = 'accepted' AND attempt_count = 0
            RETURNING {COLUMNS}
            "#
        );
        self.fetch_updated(&sql, id, None).await
    }

    async fn claim_retry(&self, id: Uuid, attempt: i32) -> Result<Option<Withdrawal>, RepoError> {
        let sql = format!(
            r#"
            UPDATE withdrawals
            SET attempt_count = $2, updated_at = now()
            WHERE id = $1 AND status = 'processing' AND attempt_count = $2 - 1
            RETURNING {COLUMNS}
            "#
        );
        self.fetch_updated(&sql, id, Some(attempt)).await
    }

    async fn fetch_updated(
        &self,
        sql: &str,
        id: Uuid,
        attempt: Option<i32>,
    ) -> Result<Option<Withdrawal>, RepoError> {
        let mut query = sqlx::query_as::<_, WithdrawalRow>(sql).bind(id);
        if let Some(attempt) = attempt {
            query = query.bind(attempt);
        }
        let row = query
            .fetch_optional(&self.pool)
            .await
            .map_err(RepoError::Db)?;
        row.map(WithdrawalRow::into_withdrawal).transpose()
    }

    async fn find_one(&self, sql: &str, key: &str) -> Result<Option<Withdrawal>, RepoError> {
        let row = sqlx::query_as::<_, WithdrawalRow>(sql)
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(RepoError::Db)?;
        row.map(WithdrawalRow::into_withdrawal).transpose()
    }

    #[cfg(test)]
    pub async fn count_by_key(&self, key: &str) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT count(*) FROM withdrawals WHERE idempotency_key = $1")
            .bind(key)
            .fetch_one(&self.pool)
            .await
    }

    #[cfg(test)]
    pub async fn count_by_mint(&self, mint: &str) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT count(*) FROM withdrawals WHERE mint = $1")
            .bind(mint)
            .fetch_one(&self.pool)
            .await
    }
}

#[derive(sqlx::FromRow)]
struct WithdrawalRow {
    id: Uuid,
    amount: String,
    mint: String,
    destination: String,
    status: String,
    settlement_ref: Option<String>,
    last_error: Option<String>,
    idempotency_key: String,
}

#[derive(sqlx::FromRow)]
struct PendingRow {
    pending_signature: Option<String>,
    signed_tx: Option<Vec<u8>>,
    last_valid_block_height: Option<i64>,
}

impl PendingRow {
    fn into_pending(self) -> Result<Option<PendingTransfer>, RepoError> {
        match (
            self.pending_signature,
            self.signed_tx,
            self.last_valid_block_height,
        ) {
            (None, None, None) => Ok(None),
            (Some(signature), Some(signed_tx), Some(height)) => {
                let last_valid_block_height = u64::try_from(height)
                    .map_err(|_| RepoError::StoredRow("stored block height is negative".into()))?;
                Ok(Some(PendingTransfer {
                    signature,
                    signed_tx,
                    last_valid_block_height,
                }))
            }
            _ => Err(RepoError::StoredRow(
                "pending transfer columns are incomplete".into(),
            )),
        }
    }
}

impl WithdrawalRow {
    fn into_withdrawal(self) -> Result<Withdrawal, RepoError> {
        let amount = parse_stored_amount(&self.amount).map_err(RepoError::StoredRow)?;
        let status = WithdrawalStatus::from_db(&self.status).ok_or_else(|| {
            RepoError::StoredRow(format!("unknown withdrawal status {}", self.status))
        })?;
        Ok(Withdrawal {
            id: self.id,
            amount,
            mint: self.mint,
            destination: self.destination,
            idempotency_key: self.idempotency_key,
            status,
            settlement_ref: self.settlement_ref,
            last_error: self.last_error,
        })
    }
}

impl std::fmt::Display for RepoError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Db(error) => write!(formatter, "{error}"),
            Self::StoredRow(message) => write!(formatter, "{message}"),
        }
    }
}

impl std::error::Error for RepoError {}

fn attempt_as_i32(attempt: u32) -> Result<i32, RepoError> {
    i32::try_from(attempt)
        .map_err(|_| RepoError::StoredRow("attempt does not fit in the database".into()))
}

fn parse_stored_amount(raw: &str) -> Result<u64, String> {
    if let Ok(amount) = raw.parse::<u64>() {
        return Ok(amount);
    }
    let Some((whole, fraction)) = raw.split_once('.') else {
        return Err(raw.to_string());
    };
    if !fraction.is_empty() && fraction.bytes().all(|byte| byte == b'0') {
        whole.parse::<u64>().map_err(|_| raw.to_string())
    } else {
        Err(raw.to_string())
    }
}

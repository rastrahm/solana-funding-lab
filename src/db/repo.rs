use sqlx::PgPool;
use uuid::Uuid;

use crate::domain::{NewWithdrawal, Withdrawal, WithdrawalStatus};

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
        self.find_one("SELECT id, amount::text AS amount, mint, destination, status FROM withdrawals WHERE idempotency_key = $1", key)
            .await
    }

    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Withdrawal>, RepoError> {
        let row = sqlx::query_as::<_, WithdrawalRow>(
            "SELECT id, amount::text AS amount, mint, destination, status FROM withdrawals WHERE id = $1",
        )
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
        let row = sqlx::query_as::<_, WithdrawalRow>(
            r#"
            INSERT INTO withdrawals (id, idempotency_key, amount, mint, destination, status)
            VALUES ($1, $2, CAST($3 AS NUMERIC(20, 0)), $4, $5, 'accepted')
            RETURNING id, amount::text AS amount, mint, destination, status
            "#,
        )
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
            status,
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

mod repo;

pub use repo::{InsertError, RepoError, WithdrawalRepository};

use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

/// Open a pool and apply the embedded sqlx migrations.
pub async fn connect_and_migrate(database_url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(database_url)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

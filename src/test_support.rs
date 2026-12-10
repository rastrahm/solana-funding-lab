use sqlx::postgres::PgConnection;
use sqlx::Connection;

use crate::db::{connect_and_migrate, WithdrawalRepository};
use crate::queue::WithdrawalQueue;

pub async fn repository() -> WithdrawalRepository {
    dotenvy::dotenv().ok();
    let base = std::env::var("DATABASE_URL").expect("DATABASE_URL is required for API tests");
    let test_url = database_url_with_name(&base, "solana_funding_lab_test");
    ensure_database(&test_url).await;
    let pool = connect_and_migrate(&test_url)
        .await
        .expect("migrate test database");
    WithdrawalRepository::new(pool)
}

pub async fn shared_queue() -> WithdrawalQueue {
    connect_queue("solana_funding_lab:test:shared").await
}

pub async fn isolated_queue() -> WithdrawalQueue {
    connect_queue(&format!("solana_funding_lab:test:{}", uuid::Uuid::new_v4())).await
}

async fn connect_queue(key: &str) -> WithdrawalQueue {
    dotenvy::dotenv().ok();
    let redis_url =
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string());
    WithdrawalQueue::connect(&redis_url, key)
        .await
        .expect("connect to redis")
}

fn database_url_with_name(url: &str, name: &str) -> String {
    let (without_query, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    let slash = without_query
        .rfind('/')
        .expect("database url has a database name");
    let mut out = String::new();
    out.push_str(&without_query[..=slash]);
    out.push_str(name);
    if let Some(query) = query {
        out.push('?');
        out.push_str(query);
    }
    out
}

async fn ensure_database(test_url: &str) {
    let admin = database_url_with_name(test_url, "postgres");
    let mut connection = PgConnection::connect(&admin)
        .await
        .expect("connect to postgres maintenance database");
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'solana_funding_lab_test')",
    )
    .fetch_one(&mut connection)
    .await
    .expect("lookup test database");
    if exists {
        return;
    }
    sqlx::Executor::execute(
        &mut connection,
        r#"CREATE DATABASE "solana_funding_lab_test""#,
    )
    .await
    .expect("create test database");
}

#[cfg(test)]
mod tests {
    use super::database_url_with_name;

    #[test]
    fn replaces_database_name_and_keeps_the_query() {
        let url = "postgres://user:secret@127.0.0.1:5432/solana_funding_lab?sslmode=disable";
        assert_eq!(
            database_url_with_name(url, "solana_funding_lab_test"),
            "postgres://user:secret@127.0.0.1:5432/solana_funding_lab_test?sslmode=disable"
        );
    }
}

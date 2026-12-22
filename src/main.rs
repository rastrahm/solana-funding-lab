mod api;
mod db;
mod domain;
mod queue;
mod rail;

#[cfg(test)]
mod test_support;

use anyhow::Context;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let database_url = std::env::var("DATABASE_URL").context("DATABASE_URL is required")?;
    let bind_addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_string());

    let pool = db::connect_and_migrate(&database_url).await?;
    let redis_url =
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string());
    let queue_key =
        std::env::var("QUEUE_KEY").unwrap_or_else(|_| "solana_funding_lab:withdrawals".to_string());
    let queue = queue::WithdrawalQueue::connect(&redis_url, &queue_key).await?;
    let repo = db::WithdrawalRepository::new(pool);
    let rail = rail::active_from_env(repo.clone()).await;
    let worker = queue::WithdrawalWorker::new(repo.clone(), queue.clone(), rail);
    tokio::spawn(async move {
        worker.run().await;
    });
    let app = api::router().with_state(api::AppState { repo, queue });

    let listener = TcpListener::bind(&bind_addr).await?;
    tracing::info!(%bind_addr, "listening");
    axum::serve(listener, app).await?;
    Ok(())
}

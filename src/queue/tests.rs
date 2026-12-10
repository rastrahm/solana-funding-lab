use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use uuid::Uuid;

use crate::api::{router, AppState};
use crate::queue::{WithdrawalJob, WithdrawalWorker, MAX_ATTEMPTS};
use crate::rail::StubRail;
use crate::test_support;

async fn http_app(queue: crate::queue::WithdrawalQueue) -> Router {
    router().with_state(AppState {
        repo: test_support::repository().await,
        queue,
    })
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap();
    (status, body)
}

fn post(key: &str, mint: &str) -> Request<Body> {
    let body = serde_json::json!({
        "amount": "1000",
        "mint": mint,
        "destination": "dest-a",
    })
    .to_string();
    Request::builder()
        .method("POST")
        .uri("/withdrawals")
        .header("content-type", "application/json")
        .header("idempotency-key", key)
        .body(Body::from(body))
        .unwrap()
}

async fn create(queue: &crate::queue::WithdrawalQueue) -> (Router, String) {
    let app = http_app(queue.clone()).await;
    let key = format!("key-{}", Uuid::new_v4());
    let mint = format!("mint-{}", Uuid::new_v4());
    let (status, body) = send(&app, post(&key, &mint)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["status"], "accepted");
    (app, body["id"].as_str().unwrap().to_string())
}

#[tokio::test]
async fn post_then_worker_settles_with_stub_ref() {
    let queue = test_support::isolated_queue().await;
    let rail = StubRail::confirm();
    let (app, id) = create(&queue).await;
    assert_eq!(queue.len().await.unwrap(), 1);

    let worker = WithdrawalWorker::new(
        test_support::repository().await,
        queue.clone(),
        rail.clone(),
    );
    let job = queue.try_dequeue().await.unwrap().unwrap();
    worker.handle(job.clone()).await.unwrap();
    worker.handle(job).await.unwrap();

    let (status, body) = send(
        &app,
        Request::builder()
            .uri(format!("/withdrawals/{id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "settled");
    assert_eq!(body["settlement_ref"], format!("stub:{id}"));
    assert_eq!(rail.calls(), 1);
    assert_eq!(queue.len().await.unwrap(), 0);
}

#[tokio::test]
async fn concurrent_jobs_settle_once() {
    let queue = test_support::isolated_queue().await;
    let rail = StubRail::confirm();
    let (_app, id) = create(&queue).await;
    let job = queue.try_dequeue().await.unwrap().unwrap();
    let worker = Arc::new(WithdrawalWorker::new(
        test_support::repository().await,
        queue.clone(),
        rail.clone(),
    ));

    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let worker = Arc::clone(&worker);
        let job = job.clone();
        tasks.spawn(async move {
            worker.handle(job).await.unwrap();
        });
    }
    while let Some(joined) = tasks.join_next().await {
        joined.unwrap();
    }

    let stored = test_support::repository()
        .await
        .find_by_id(Uuid::parse_str(&id).unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.status, crate::domain::WithdrawalStatus::Settled);
    assert_eq!(
        stored.settlement_ref.as_deref(),
        Some(format!("stub:{id}").as_str())
    );
    assert_eq!(rail.calls(), 1);
}

#[tokio::test]
async fn definitive_failure_does_not_retry() {
    let queue = test_support::isolated_queue().await;
    let rail = StubRail::definitive();
    let (app, id) = create(&queue).await;
    let worker = WithdrawalWorker::new(
        test_support::repository().await,
        queue.clone(),
        rail.clone(),
    );
    let job = queue.try_dequeue().await.unwrap().unwrap();
    worker.handle(job.clone()).await.unwrap();
    worker.handle(job).await.unwrap();

    let (status, body) = send(
        &app,
        Request::builder()
            .uri(format!("/withdrawals/{id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "failed");
    assert!(body["settlement_ref"].is_null());
    assert_eq!(rail.calls(), 1);
    assert_eq!(queue.len().await.unwrap(), 0);
}

#[tokio::test]
async fn transient_failure_stops_at_three_attempts() {
    assert_eq!(MAX_ATTEMPTS, 3);
    let queue = test_support::isolated_queue().await;
    let rail = StubRail::transient();
    let (_app, id) = create(&queue).await;
    let worker = WithdrawalWorker::new(
        test_support::repository().await,
        queue.clone(),
        rail.clone(),
    );

    for _ in 0..MAX_ATTEMPTS {
        let job = queue.try_dequeue().await.unwrap().expect("retry job");
        worker.handle(job).await.unwrap();
    }

    let stored = test_support::repository()
        .await
        .find_by_id(Uuid::parse_str(&id).unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.status, crate::domain::WithdrawalStatus::Failed);
    assert_eq!(rail.calls(), MAX_ATTEMPTS);
    assert!(queue.try_dequeue().await.unwrap().is_none());
}

#[test]
fn job_payload_roundtrip() {
    let job = WithdrawalJob::first(Uuid::new_v4());
    let decoded = WithdrawalJob::decode(&job.encode()).unwrap();
    assert_eq!(decoded, job);
}

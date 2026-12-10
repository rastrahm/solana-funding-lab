use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use uuid::Uuid;

use super::{router, AppState};
use crate::test_support;

async fn app() -> Router {
    router().with_state(AppState {
        repo: test_support::repository().await,
        queue: test_support::shared_queue().await,
    })
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

fn post(key: Option<&str>, body: &str) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/withdrawals")
        .header("content-type", "application/json");
    if let Some(key) = key {
        builder = builder.header("idempotency-key", key);
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

fn withdrawal_json(amount: &str, mint: &str, destination: &str) -> String {
    serde_json::json!({
        "amount": amount,
        "mint": mint,
        "destination": destination,
    })
    .to_string()
}

#[tokio::test]
async fn get_health_returns_ok() {
    let (status, body) = send(
        &app().await,
        Request::builder()
            .uri("/health")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, serde_json::json!({"status": "ok"}));
}

#[tokio::test]
async fn post_without_key_is_400_and_inserts_nothing() {
    let repo = test_support::repository().await;
    let mint = format!("mint-{}", Uuid::new_v4());
    let body = withdrawal_json("10", &mint, "dest-a");
    let (status, _) = send(&app().await, post(None, &body)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(repo.count_by_mint(&mint).await.unwrap(), 0);
}

#[tokio::test]
async fn post_with_invalid_amount_is_400() {
    let repo = test_support::repository().await;
    let mint = format!("mint-{}", Uuid::new_v4());
    let body = withdrawal_json("0", &mint, "dest-a");
    let (status, _) = send(&app().await, post(Some("key-zero"), &body)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(repo.count_by_mint(&mint).await.unwrap(), 0);
}

#[tokio::test]
async fn replay_returns_the_same_id_and_one_row() {
    let repo = test_support::repository().await;
    let app = app().await;
    let key = format!("key-{}", Uuid::new_v4());
    let mint = format!("mint-{}", Uuid::new_v4());
    let body = withdrawal_json("1000", &mint, "dest-a");

    let (first_status, first) = send(&app, post(Some(&key), &body)).await;
    let (second_status, second) = send(&app, post(Some(&key), &body)).await;

    assert_eq!(first_status, StatusCode::CREATED);
    assert_eq!(second_status, StatusCode::OK);
    assert_eq!(first["id"], second["id"]);
    assert_eq!(first["status"], "accepted");
    assert_eq!(second["amount"], "1000");
    assert_eq!(repo.count_by_key(&key).await.unwrap(), 1);
}

#[tokio::test]
async fn same_key_with_a_different_body_is_422() {
    let repo = test_support::repository().await;
    let app = app().await;
    let key = format!("key-{}", Uuid::new_v4());
    let mint = format!("mint-{}", Uuid::new_v4());
    let original = withdrawal_json("1000", &mint, "dest-a");
    let changed = withdrawal_json("1001", &mint, "dest-a");

    let (created, original_body) = send(&app, post(Some(&key), &original)).await;
    let (conflict, _) = send(&app, post(Some(&key), &changed)).await;
    let id = original_body["id"].as_str().unwrap();
    let (shown, current) = send(
        &app,
        Request::builder()
            .uri(format!("/withdrawals/{id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(created, StatusCode::CREATED);
    assert_eq!(conflict, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(shown, StatusCode::OK);
    assert_eq!(current["amount"], "1000");
    assert_eq!(repo.count_by_key(&key).await.unwrap(), 1);
}

#[tokio::test]
async fn get_missing_withdrawal_is_404() {
    let id = Uuid::new_v4();
    let (status, _) = send(
        &app().await,
        Request::builder()
            .uri(format!("/withdrawals/{id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn concurrent_posts_with_the_same_key_create_one_row() {
    let repo = test_support::repository().await;
    let key = format!("key-{}", Uuid::new_v4());
    let mint = format!("mint-{}", Uuid::new_v4());
    let body = withdrawal_json("50", &mint, "dest-a");

    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let app = app().await;
        let key = key.clone();
        let body = body.clone();
        tasks.spawn(async move {
            let (status, json) = send(&app, post(Some(&key), &body)).await;
            (status, json)
        });
    }

    let mut ids = Vec::new();
    while let Some(joined) = tasks.join_next().await {
        let (status, json) = joined.unwrap();
        assert!(status == StatusCode::CREATED || status == StatusCode::OK);
        ids.push(json["id"].as_str().unwrap().to_string());
    }

    assert!(ids.iter().all(|id| id == &ids[0]));
    assert_eq!(repo.count_by_key(&key).await.unwrap(), 1);
}

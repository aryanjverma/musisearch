//! Production hardening: configurable CORS, per-IP rate limiting, request limits,
//! compression. Uses tower `oneshot`/`call` (no network).

use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, Response};
use http_body_util::BodyExt;
use musisearch_engine::Catalog;
use musisearch_engine::api::{self, AllowedOrigins, ServerConfig};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use tower::{Service, ServiceExt};

fn catalog() -> Arc<Catalog> {
    static CAT: OnceLock<Arc<Catalog>> = OnceLock::new();
    CAT.get_or_init(|| {
        Arc::new(Catalog::build(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus")).unwrap())
    })
    .clone()
}

fn app(cfg: ServerConfig) -> Router {
    api::router_with_config(catalog(), &cfg).unwrap()
}

async fn body_json(resp: Response<Body>) -> Value {
    let b = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&b).unwrap_or(Value::Null)
}

fn search_req() -> axum::http::request::Builder {
    Request::post("/api/search").header("content-type", "application/json")
}

fn twinkle_body() -> String {
    let pitches = [60, 60, 67, 67, 69, 69, 67, 65, 65, 64, 64, 62, 62, 60];
    let notes: Vec<Value> = pitches
        .iter()
        .map(|p| json!({"midi": p, "duration": 1.0}))
        .collect();
    json!({"notes": notes, "mode": "exact"}).to_string()
}

fn health_with_origin(origin: &str) -> Request<Body> {
    Request::get("/api/health")
        .header("origin", origin)
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn cors_configured_origins() {
    let cfg = ServerConfig {
        allowed_origins: AllowedOrigins::from_list(["https://musisearch.pages.dev"]),
        ..ServerConfig::default()
    };
    let resp = app(cfg.clone())
        .oneshot(health_with_origin("https://musisearch.pages.dev"))
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(
        resp.headers()["access-control-allow-origin"],
        "https://musisearch.pages.dev"
    );
    // Configuring origins replaces the dev defaults.
    for other in ["http://localhost:5173", "https://evil.example"] {
        let resp = app(cfg.clone())
            .oneshot(health_with_origin(other))
            .await
            .unwrap();
        assert!(
            resp.headers().get("access-control-allow-origin").is_none(),
            "{other} must not be allowed"
        );
    }
    // Preflight for the search POST.
    let resp = app(cfg)
        .oneshot(
            Request::options("/api/search")
                .header("origin", "https://musisearch.pages.dev")
                .header("access-control-request-method", "POST")
                .header("access-control-request-headers", "content-type")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        resp.headers()["access-control-allow-origin"],
        "https://musisearch.pages.dev"
    );
}

#[tokio::test]
async fn cors_defaults_and_wildcard() {
    assert_eq!(
        AllowedOrigins::from_list(Vec::<String>::new()),
        AllowedOrigins::default()
    );
    let resp = app(ServerConfig::default())
        .oneshot(health_with_origin("http://localhost:5173"))
        .await
        .unwrap();
    assert_eq!(
        resp.headers()["access-control-allow-origin"],
        "http://localhost:5173"
    );
    let cfg = ServerConfig {
        allowed_origins: AllowedOrigins::from_list(["*"]),
        ..ServerConfig::default()
    };
    let resp = app(cfg)
        .oneshot(health_with_origin("https://anything.example"))
        .await
        .unwrap();
    assert_eq!(resp.headers()["access-control-allow-origin"], "*");
}

#[tokio::test]
async fn invalid_origin_is_rejected() {
    let cfg = ServerConfig {
        allowed_origins: AllowedOrigins::List(vec!["https://bad\norigin".into()]),
        ..ServerConfig::default()
    };
    assert!(api::router_with_config(catalog(), &cfg).is_err());
}

#[tokio::test]
async fn search_rate_limited_per_peer_ip() {
    let cfg = ServerConfig {
        rate_limit: 3,
        ..ServerConfig::default()
    };
    let peer: SocketAddr = "198.51.100.1:4000".parse().unwrap();
    let mut svc = app(cfg).layer(MockConnectInfo(peer)).into_service::<Body>();
    for i in 0..3 {
        let req = search_req()
            .header("origin", "http://localhost:5173")
            .body(Body::from(twinkle_body()))
            .unwrap();
        let resp = svc.ready().await.unwrap().call(req).await.unwrap();
        assert_eq!(resp.status(), 200, "request {i} should pass");
    }
    let req = search_req()
        .header("origin", "http://localhost:5173")
        .body(Body::from(twinkle_body()))
        .unwrap();
    let resp = svc.ready().await.unwrap().call(req).await.unwrap();
    assert_eq!(resp.status(), 429);
    assert!(resp.headers().contains_key("retry-after"));
    // CORS headers present so the browser can read the 429.
    assert_eq!(
        resp.headers()["access-control-allow-origin"],
        "http://localhost:5173"
    );
    let v = body_json(resp).await;
    assert_eq!(v["error"]["code"], "rate_limited", "{v}");
    assert!(v["error"]["message"].is_string());
    // GET routes have their own, looser bucket.
    let resp = svc
        .ready()
        .await
        .unwrap()
        .call(Request::get("/api/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn rate_limit_uses_forwarded_for_only_when_trusted() {
    let peer: SocketAddr = "10.0.0.1:4000".parse().unwrap(); // the proxy
    let send = |svc: &mut axum::routing::RouterIntoService<Body>, xff: &'static str| {
        let req = search_req()
            .header("x-forwarded-for", xff)
            .body(Body::from(twinkle_body()))
            .unwrap();
        let fut = svc.call(req);
        async move { fut.await.unwrap().status().as_u16() }
    };

    // Trusted: distinct X-Forwarded-For clients get distinct buckets.
    let cfg = ServerConfig {
        rate_limit: 1,
        trust_proxy: true,
        ..ServerConfig::default()
    };
    let mut svc = app(cfg).layer(MockConnectInfo(peer)).into_service::<Body>();
    svc.ready().await.unwrap();
    assert_eq!(send(&mut svc, "203.0.113.1, 10.0.0.1").await, 200);
    assert_eq!(send(&mut svc, "203.0.113.1").await, 429);
    assert_eq!(send(&mut svc, "203.0.113.2, 10.0.0.1").await, 200);

    // Untrusted: the header is ignored and all requests share the peer's bucket.
    let cfg = ServerConfig {
        rate_limit: 1,
        trust_proxy: false,
        ..ServerConfig::default()
    };
    let mut svc = app(cfg).layer(MockConnectInfo(peer)).into_service::<Body>();
    svc.ready().await.unwrap();
    assert_eq!(send(&mut svc, "203.0.113.1").await, 200);
    assert_eq!(send(&mut svc, "203.0.113.2").await, 429);
}

#[tokio::test]
async fn rate_limit_zero_disables() {
    let cfg = ServerConfig {
        rate_limit: 0,
        ..ServerConfig::default()
    };
    let mut svc = app(cfg).into_service::<Body>();
    for _ in 0..5 {
        let req = search_req().body(Body::from(twinkle_body())).unwrap();
        let resp = svc.ready().await.unwrap().call(req).await.unwrap();
        assert_eq!(resp.status(), 200);
    }
}

#[tokio::test]
async fn oversized_query_is_400() {
    // 300 entries (rests are not capped by the 64-pitched-note search limit).
    let mut notes: Vec<Value> = (0..4)
        .map(|i| json!({"midi": 60 + i, "duration": 1}))
        .collect();
    notes.extend((0..296).map(|_| json!({"midi": null, "duration": 0.25})));
    let body = json!({"notes": notes, "mode": "exact"}).to_string();
    let resp = app(ServerConfig::default())
        .oneshot(search_req().body(Body::from(body)).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    let v = body_json(resp).await;
    assert_eq!(v["error"]["code"], "bad_request", "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("256"));
}

#[tokio::test]
async fn oversized_body_is_413() {
    let cfg = ServerConfig {
        max_body_bytes: 1024,
        ..ServerConfig::default()
    };
    let body = format!(
        r#"{{"notes":[],"mode":"exact","pad":"{}"}}"#,
        "x".repeat(4096)
    );
    let resp = app(cfg)
        .oneshot(search_req().body(Body::from(body)).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), 413);
    let v = body_json(resp).await;
    assert_eq!(v["error"]["code"], "payload_too_large", "{v}");
}

#[tokio::test]
async fn responses_are_compressed_when_accepted() {
    let resp = app(ServerConfig::default())
        .oneshot(
            Request::get("/api/songs")
                .header("accept-encoding", "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["content-encoding"], "gzip");
}

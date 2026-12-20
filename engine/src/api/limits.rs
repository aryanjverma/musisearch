//! Per-IP rate limiting (in-memory token bucket) and client-IP resolution.

use super::routes::ApiError;
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderValue, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often idle buckets are swept from the map.
const PRUNE_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    updated: Instant,
}

/// Token bucket per client IP: capacity `per_minute`, refilled continuously at
/// `per_minute / 60` tokens per second. A full bucket carries no state, so
/// buckets idle for a full minute are pruned.
#[derive(Debug)]
pub struct RateLimiter {
    per_minute: u32,
    trust_proxy: bool,
    inner: Mutex<Inner>,
}

#[derive(Debug)]
struct Inner {
    buckets: HashMap<IpAddr, Bucket>,
    last_prune: Instant,
}

impl RateLimiter {
    pub fn new(per_minute: u32, trust_proxy: bool) -> Self {
        RateLimiter {
            per_minute,
            trust_proxy,
            inner: Mutex::new(Inner {
                buckets: HashMap::new(),
                last_prune: Instant::now(),
            }),
        }
    }

    /// Take one token for `ip`. `Err(wait)` = rejected; retry after `wait`.
    pub fn check(&self, ip: IpAddr) -> Result<(), Duration> {
        self.check_at(ip, Instant::now())
    }

    fn check_at(&self, ip: IpAddr, now: Instant) -> Result<(), Duration> {
        let cap = self.per_minute as f64;
        let rate = cap / 60.0; // tokens per second
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if now.duration_since(inner.last_prune) >= PRUNE_EVERY {
            // A bucket untouched for 60 s has fully refilled: drop it.
            inner
                .buckets
                .retain(|_, b| now.duration_since(b.updated) < Duration::from_secs(60));
            inner.last_prune = now;
        }
        let b = inner.buckets.entry(ip).or_insert(Bucket {
            tokens: cap,
            updated: now,
        });
        let elapsed = now.duration_since(b.updated).as_secs_f64();
        b.tokens = (b.tokens + elapsed * rate).min(cap);
        b.updated = now;
        if b.tokens >= 1.0 {
            b.tokens -= 1.0;
            Ok(())
        } else {
            Err(Duration::from_secs_f64((1.0 - b.tokens) / rate))
        }
    }

    pub fn tracked_ips(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .buckets
            .len()
    }
}

/// Resolve the client IP: the left-most `X-Forwarded-For` entry when
/// `trust_proxy` is set (Caddy overwrites the header), else the socket peer.
pub fn client_ip(headers: &HeaderMap, peer: Option<SocketAddr>, trust_proxy: bool) -> IpAddr {
    if trust_proxy
        && let Some(ip) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .and_then(|v| v.trim().parse::<IpAddr>().ok())
    {
        return ip;
    }
    peer.map(|p| p.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

/// axum middleware: 429 with the standard JSON error body when over limit.
pub async fn rate_limit(
    State(limiter): State<Arc<RateLimiter>>,
    req: Request,
    next: Next,
) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0);
    let ip = client_ip(req.headers(), peer, limiter.trust_proxy);
    match limiter.check(ip) {
        Ok(()) => next.run(req).await,
        Err(wait) => {
            let secs = wait.as_secs().max(1);
            let mut resp = ApiError::too_many_requests(format!(
                "rate limit exceeded ({} requests per minute); retry in {secs} s",
                limiter.per_minute
            ))
            .into_response();
            resp.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(secs));
            resp
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_refills_and_prunes() {
        let rl = RateLimiter::new(60, false); // 1 token / s
        let ip: IpAddr = "10.0.0.1".parse().unwrap();
        let other: IpAddr = "10.0.0.2".parse().unwrap();
        let t0 = Instant::now();
        for _ in 0..60 {
            assert!(rl.check_at(ip, t0).is_ok());
        }
        let wait = rl.check_at(ip, t0).unwrap_err();
        assert!(wait <= Duration::from_secs(1));
        assert!(rl.check_at(other, t0).is_ok(), "buckets are per IP");
        assert!(rl.check_at(ip, t0 + Duration::from_millis(1100)).is_ok());
        assert_eq!(rl.tracked_ips(), 2);
        // after a minute idle both buckets are pruned on the next check
        let later = t0 + Duration::from_secs(125);
        assert!(rl.check_at("10.0.0.3".parse().unwrap(), later).is_ok());
        assert_eq!(rl.tracked_ips(), 1);
    }

    #[test]
    fn client_ip_resolution() {
        let peer: SocketAddr = "192.0.2.7:5555".parse().unwrap();
        let mut h = HeaderMap::new();
        h.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.9, 10.0.0.1"),
        );
        assert_eq!(client_ip(&h, Some(peer), false), peer.ip());
        assert_eq!(
            client_ip(&h, Some(peer), true),
            "203.0.113.9".parse::<IpAddr>().unwrap()
        );
        h.insert("x-forwarded-for", HeaderValue::from_static("garbage"));
        assert_eq!(client_ip(&h, Some(peer), true), peer.ip());
    }
}

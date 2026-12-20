//! HTTP API: DTOs, axum routes and request limits.

pub mod limits;
pub mod routes;
pub mod types;

pub use routes::{AllowedOrigins, ServerConfig, router, router_with_config};

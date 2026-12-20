//! axum router for the frozen HTTP API (DESIGN §4).

use super::limits::{RateLimiter, rate_limit};
use super::types::{self, ErrorBody, ErrorInfo, Health, LineNotes, SongList};
use crate::catalog::Catalog;
use crate::search::{self, SearchError, SearchOptions, SearchRequest};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State, rejection::BytesRejection},
    http::{HeaderValue, Method, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::timeout::TimeoutLayer;

pub type AppState = Arc<Catalog>;

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    pub fn bad_request(m: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::BAD_REQUEST,
            code: "bad_request",
            message: m.into(),
        }
    }
    pub fn not_found(m: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
            message: m.into(),
        }
    }
    pub fn too_many_requests(m: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::TOO_MANY_REQUESTS,
            code: "rate_limited",
            message: m.into(),
        }
    }
    pub fn internal(m: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal",
            message: m.into(),
        }
    }
}

impl From<SearchError> for ApiError {
    fn from(e: SearchError) -> Self {
        match e {
            SearchError::QueryTooShort(m) => ApiError {
                status: StatusCode::BAD_REQUEST,
                code: "query_too_short",
                message: m,
            },
            SearchError::BadRequest(m) => ApiError::bad_request(m),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorBody {
            error: ErrorInfo {
                code: self.code,
                message: self.message,
            },
        };
        (self.status, Json(body)).into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

/// Default dev origins (Vite on :5173) used when no origin is configured.
pub const DEFAULT_ORIGINS: [&str; 2] = ["http://localhost:5173", "http://127.0.0.1:5173"];
/// Default per-IP limit on `POST /api/search`, requests per minute.
pub const DEFAULT_RATE_LIMIT: u32 = 60;
/// GET routes get this multiple of the search limit (page loads fan out).
pub const GET_RATE_LIMIT_FACTOR: u32 = 10;
/// Maximum `POST /api/search` body size.
pub const DEFAULT_MAX_BODY_BYTES: usize = 64 * 1024;
/// Maximum entries (notes + rests) in a search request's `notes` array.
pub const MAX_REQUEST_NOTES: usize = 256;
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Which `Origin`s receive CORS headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AllowedOrigins {
    /// Any origin (`--allow-origin '*'`; dev only).
    Any,
    /// Exact origin strings, e.g. `https://musisearch.pages.dev`.
    List(Vec<String>),
}

impl Default for AllowedOrigins {
    fn default() -> Self {
        AllowedOrigins::List(DEFAULT_ORIGINS.iter().map(|s| s.to_string()).collect())
    }
}

impl AllowedOrigins {
    /// Build from configured strings; empty = defaults, any `*` = any origin.
    pub fn from_list<I, S>(origins: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let list: Vec<String> = origins
            .into_iter()
            .map(|s| s.as_ref().trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if list.is_empty() {
            AllowedOrigins::default()
        } else if list.iter().any(|s| s == "*") {
            AllowedOrigins::Any
        } else {
            AllowedOrigins::List(list)
        }
    }
}

/// Runtime configuration for [`router_with_config`].
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub allowed_origins: AllowedOrigins,
    /// Requests per minute per IP on `POST /api/search`; 0 disables limiting.
    pub rate_limit: u32,
    /// Use the left-most `X-Forwarded-For` entry as the client IP.
    pub trust_proxy: bool,
    pub max_body_bytes: usize,
    pub request_timeout: Duration,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            allowed_origins: AllowedOrigins::default(),
            rate_limit: DEFAULT_RATE_LIMIT,
            trust_proxy: false,
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
        }
    }
}

/// CORS layer for the configured origins. Invalid origin strings are an error.
pub fn cors_for(origins: &AllowedOrigins) -> Result<CorsLayer, String> {
    let allow = match origins {
        AllowedOrigins::Any => AllowOrigin::any(),
        AllowedOrigins::List(list) => AllowOrigin::list(
            list.iter()
                .map(|o| {
                    HeaderValue::from_str(o).map_err(|_| format!("invalid CORS origin: {o:?}"))
                })
                .collect::<Result<Vec<_>, _>>()?,
        ),
    };
    Ok(CorsLayer::new()
        .allow_origin(allow)
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([header::CONTENT_TYPE])
        .expose_headers([header::RETRY_AFTER]))
}

/// CORS layer with the default dev origins.
pub fn cors() -> CorsLayer {
    cors_for(&AllowedOrigins::default()).expect("default origins are valid")
}

/// Router with [`ServerConfig::default`].
pub fn router(cat: Arc<Catalog>) -> Router {
    router_with_config(cat, &ServerConfig::default()).expect("default config is valid")
}

/// Router with explicit configuration. Fails only on invalid CORS origins.
pub fn router_with_config(cat: Arc<Catalog>, cfg: &ServerConfig) -> Result<Router, String> {
    let mut search = post(search_handler).layer(DefaultBodyLimit::max(cfg.max_body_bytes));
    let mut reads = Router::new()
        .route("/api/health", get(health))
        .route("/api/songs", get(list_songs))
        .route("/api/songs/{id}", get(song_detail))
        .route("/api/songs/{id}/file", get(song_file))
        .route("/api/songs/{id}/lines/{line_id}/notes", get(line_notes))
        .route("/api/facets", get(facets));
    if cfg.rate_limit > 0 {
        let search_rl = Arc::new(RateLimiter::new(cfg.rate_limit, cfg.trust_proxy));
        search = search.route_layer(middleware::from_fn_with_state(search_rl, rate_limit));
        let get_rl = Arc::new(RateLimiter::new(
            cfg.rate_limit.saturating_mul(GET_RATE_LIMIT_FACTOR),
            cfg.trust_proxy,
        ));
        reads = reads.route_layer(middleware::from_fn_with_state(get_rl, rate_limit));
    }
    Ok(reads
        .route("/api/search", search)
        .fallback(|| async { ApiError::not_found("no such route") })
        .layer(TimeoutLayer::with_status_code(
            StatusCode::SERVICE_UNAVAILABLE,
            cfg.request_timeout,
        ))
        .layer(middleware::map_response(timeout_to_json))
        .layer(CompressionLayer::new())
        .layer(cors_for(&cfg.allowed_origins)?)
        .with_state(cat))
}

/// Give tower-http's bare timeout response the standard JSON error body.
/// No handler returns 503 itself, so 503 here always means the timeout fired.
async fn timeout_to_json(resp: Response) -> Response {
    if resp.status() == StatusCode::SERVICE_UNAVAILABLE {
        return ApiError {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "timeout",
            message: "request timed out".into(),
        }
        .into_response();
    }
    resp
}

async fn health(State(cat): State<AppState>) -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
        song_count: cat.songs.len(),
        line_count: cat.lines.len(),
        note_count: cat.note_count,
        build_ms: cat.build_ms,
    })
}

async fn list_songs(
    State(cat): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Json<SongList> {
    let q = params
        .get("q")
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let genre = params
        .get("genre")
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let instrument = params
        .get("instrument")
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let songs: Vec<_> = cat
        .songs
        .iter()
        .filter(|s| {
            q.as_ref().is_none_or(|q| {
                s.meta.title.to_lowercase().contains(q)
                    || s.id.contains(q)
                    || s.meta
                        .composer
                        .as_ref()
                        .is_some_and(|c| c.to_lowercase().contains(q))
            })
        })
        .filter(|s| {
            genre
                .as_ref()
                .is_none_or(|g| s.meta.genres.iter().any(|x| x.to_lowercase() == *g))
        })
        .filter(|s| {
            instrument
                .as_ref()
                .is_none_or(|i| s.meta.instruments.iter().any(|x| x == i))
        })
        .map(types::song_summary)
        .collect();
    let total = songs.len();
    Json(SongList { songs, total })
}

fn find_song<'a>(cat: &'a Catalog, id: &str) -> ApiResult<&'a crate::model::Song> {
    cat.song(id)
        .ok_or_else(|| ApiError::not_found(format!("song '{id}' not found")))
}

async fn song_detail(
    State(cat): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<types::SongDetail>> {
    let s = find_song(&cat, &id)?;
    Ok(Json(types::song_detail(&cat, s)))
}

pub fn content_type(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .as_deref()
    {
        Some("mxl") => "application/vnd.recordare.musicxml",
        Some("mid") | Some("midi") => "audio/midi",
        _ => "application/vnd.recordare.musicxml+xml",
    }
}

async fn song_file(State(cat): State<AppState>, Path(id): Path<String>) -> ApiResult<Response> {
    let s = find_song(&cat, &id)?;
    let bytes = tokio::fs::read(&s.path)
        .await
        .map_err(|e| ApiError::internal(format!("cannot read file: {e}")))?;
    let disposition = format!("inline; filename=\"{}\"", s.file_name().replace('"', ""));
    Ok((
        [
            (header::CONTENT_TYPE, content_type(&s.path).to_string()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        bytes,
    )
        .into_response())
}

async fn line_notes(
    State(cat): State<AppState>,
    Path((id, line_id)): Path<(String, String)>,
    Query(params): Query<HashMap<String, String>>,
) -> ApiResult<Json<LineNotes>> {
    let s = find_song(&cat, &id)?;
    let line_id: u32 = line_id
        .parse()
        .map_err(|_| ApiError::bad_request("lineId must be an integer"))?;
    if !s.lines.contains(&line_id) {
        return Err(ApiError::not_found(format!(
            "line {line_id} not found in song '{id}'"
        )));
    }
    let parse = |k: &str| -> ApiResult<Option<u32>> {
        match params.get(k).map(|v| v.trim()).filter(|v| !v.is_empty()) {
            None => Ok(None),
            Some(v) => v
                .parse()
                .map(Some)
                .map_err(|_| ApiError::bad_request(format!("{k} must be a positive integer"))),
        }
    };
    let from = parse("fromMeasure")?.unwrap_or(1);
    let to = parse("toMeasure")?.unwrap_or(u32::MAX);
    let line = &cat.lines[line_id as usize];
    let notes = line
        .notes
        .iter()
        .filter(|n| n.measure >= from && n.measure <= to)
        .map(types::note_out)
        .collect();
    Ok(Json(LineNotes { line_id, notes }))
}

async fn facets(State(cat): State<AppState>) -> Json<types::FacetsDto> {
    Json(types::facets(&cat))
}

async fn search_handler(
    State(cat): State<AppState>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Json<types::SearchResponse>> {
    let body = body.map_err(|e| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError {
                status: StatusCode::PAYLOAD_TOO_LARGE,
                code: "payload_too_large",
                message: "search request body is too large".into(),
            }
        } else {
            ApiError::bad_request(format!("invalid search request body: {e}"))
        }
    })?;
    let req: SearchRequest = serde_json::from_slice(&body)
        .map_err(|e| ApiError::bad_request(format!("invalid search request: {e}")))?;
    if req.notes.len() > MAX_REQUEST_NOTES {
        return Err(ApiError::bad_request(format!(
            "query may have at most {MAX_REQUEST_NOTES} notes and rests (got {})",
            req.notes.len()
        )));
    }
    let resp = tokio::task::spawn_blocking(move || {
        search::search(&cat, &req, &SearchOptions::default())
            .map(|out| types::search_response(&cat, &out))
    })
    .await
    .map_err(|e| ApiError::internal(format!("search task failed: {e}")))??;
    Ok(Json(resp))
}

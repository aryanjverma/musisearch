//! axum router for the frozen HTTP API (DESIGN §4).

use super::types::{self, ErrorBody, ErrorInfo, Health, LineNotes, SongList};
use crate::catalog::Catalog;
use crate::search::{self, SearchError, SearchOptions, SearchRequest};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::collections::HashMap;
use std::sync::Arc;
use tower_http::cors::CorsLayer;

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

pub fn cors() -> CorsLayer {
    CorsLayer::new()
        .allow_origin([
            HeaderValue::from_static("http://localhost:5173"),
            HeaderValue::from_static("http://127.0.0.1:5173"),
        ])
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([header::CONTENT_TYPE])
}

pub fn router(cat: Arc<Catalog>) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/songs", get(list_songs))
        .route("/api/songs/{id}", get(song_detail))
        .route("/api/songs/{id}/file", get(song_file))
        .route("/api/songs/{id}/lines/{line_id}/notes", get(line_notes))
        .route("/api/facets", get(facets))
        .route("/api/search", post(search_handler))
        .fallback(|| async { ApiError::not_found("no such route") })
        .layer(cors())
        .with_state(cat)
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
    body: Bytes,
) -> ApiResult<Json<types::SearchResponse>> {
    let req: SearchRequest = serde_json::from_slice(&body)
        .map_err(|e| ApiError::bad_request(format!("invalid search request: {e}")))?;
    let resp = tokio::task::spawn_blocking(move || {
        search::search(&cat, &req, &SearchOptions::default())
            .map(|out| types::search_response(&cat, &out))
    })
    .await
    .map_err(|e| ApiError::internal(format!("search task failed: {e}")))??;
    Ok(Json(resp))
}

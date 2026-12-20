//! Sidecar metadata (`<stem>.meta.json`).

use super::ParsedScore;
use crate::model::SongMeta;
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize, Default)]
struct RawMeta {
    title: Option<String>,
    composer: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
}

/// Load sidecar metadata for `path`, falling back to score metadata then the file stem.
pub fn load_meta(path: &Path, stem: &str, score: &ParsedScore) -> SongMeta {
    let sidecar = path.with_file_name(format!("{stem}.meta.json"));
    let raw = match std::fs::read(&sidecar) {
        Ok(bytes) => serde_json::from_slice::<RawMeta>(&bytes).unwrap_or_else(|e| {
            tracing::warn!("bad sidecar {}: {e}", sidecar.display());
            RawMeta::default()
        }),
        Err(_) => RawMeta::default(),
    };
    let clean = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    SongMeta {
        title: clean(raw.title)
            .or_else(|| clean(score.title.clone()))
            .unwrap_or_else(|| stem.to_string()),
        composer: clean(raw.composer).or_else(|| clean(score.composer.clone())),
        genres: raw
            .genres
            .into_iter()
            .map(|g| g.trim().to_lowercase())
            .filter(|g| !g.is_empty())
            .collect(),
        instruments: super::instruments::score_families(score),
    }
}

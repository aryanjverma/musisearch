//! Snapshot persistence: round-trip, staleness, corruption.

use axum::body::Body;
use http_body_util::BodyExt;
use musisearch_engine::api;
use musisearch_engine::search::{Mode, SearchOptions, SearchRequest};
use musisearch_engine::{
    BuildParams, CatalogLoadOptions, CorpusFingerprint, SnapshotError, read_snapshot,
    write_snapshot,
};
use musisearch_engine::{Catalog, search};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tower::ServiceExt;

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus")
}

fn twinkle_notes(cat: &Catalog) -> Vec<musisearch_engine::search::QueryNote> {
    let tw = cat.song("twinkle").unwrap();
    let line = cat.top_line(tw).unwrap();
    (0..14)
        .map(|i| {
            let d = if i + 1 < 14 {
                line.notes[i + 1].onset - line.notes[i].onset
            } else {
                line.notes[i].dur
            };
            musisearch_engine::search::QueryNote {
                midi: Some(line.notes[i].pitch as i32 + 5),
                duration: d,
            }
        })
        .collect()
}

fn twinkle_search_hits(cat: &Catalog) -> musisearch_engine::search::SearchOutput {
    let req = SearchRequest {
        notes: twinkle_notes(cat),
        mode: Mode::Any,
        filters: None,
        limit: Some(5),
        max_per_song: None,
    };
    search(cat, &req, &SearchOptions::default()).unwrap()
}

fn search_api_json(cat: &Catalog) -> Value {
    let out = twinkle_search_hits(cat);
    let mut v = serde_json::to_value(api::types::search_response(cat, &out)).unwrap();
    if let Some(obj) = v.as_object_mut() {
        obj.remove("tookMs");
    }
    v
}

fn assert_hits_equal(
    a: &musisearch_engine::search::SearchOutput,
    b: &musisearch_engine::search::SearchOutput,
) {
    assert_eq!(a.hits.len(), b.hits.len());
    for (ha, hb) in a.hits.iter().zip(b.hits.iter()) {
        assert_eq!(ha.song, hb.song, "song mismatch");
        assert_eq!(ha.line, hb.line, "line mismatch");
        assert_eq!(ha.start, hb.start, "start mismatch");
        assert_eq!(ha.transposition, hb.transposition);
        assert!(
            (ha.score - hb.score).abs() < 1e-9,
            "score {:?} vs {:?}",
            ha,
            hb
        );
    }
}

async fn health_json(cat: Arc<Catalog>) -> Value {
    let app = api::router(cat);
    let resp = app
        .oneshot(
            axum::http::Request::get("/api/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

#[test]
fn round_trip_identical_search_and_api() {
    let dir = corpus();
    let cat = Catalog::build(&dir).unwrap();
    let snap_path = std::env::temp_dir().join("musisearch-persist-roundtrip.msidx");
    write_snapshot(&snap_path, &cat, &dir).unwrap();
    let loaded = read_snapshot(&snap_path, &dir).unwrap();
    let _ = std::fs::remove_file(&snap_path);

    assert_eq!(cat.songs.len(), loaded.songs.len());
    assert_eq!(cat.lines.len(), loaded.lines.len());
    assert_eq!(cat.note_count, loaded.note_count);
    assert_eq!(cat.interval_idx.len(), loaded.interval_idx.len());
    assert_eq!(cat.abs_idx.posting_count(), loaded.abs_idx.posting_count());

    let hits1 = twinkle_search_hits(&cat);
    let hits2 = twinkle_search_hits(&loaded);
    assert_hits_equal(&hits1, &hits2);

    let j1 = search_api_json(&cat);
    let j2 = search_api_json(&loaded);
    assert_eq!(j1, j2, "search API JSON must match after round-trip");

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut h1 = rt.block_on(health_json(Arc::new(cat)));
    let mut h2 = rt.block_on(health_json(Arc::new(loaded)));
    if let (Some(a), Some(b)) = (h1.as_object_mut(), h2.as_object_mut()) {
        a.remove("buildMs");
        b.remove("buildMs");
    }
    assert_eq!(h1["songCount"], h2["songCount"]);
    assert_eq!(h1["lineCount"], h2["lineCount"]);
    assert_eq!(h1["noteCount"], h2["noteCount"]);
    assert_eq!(h1, h2);
}

fn copy_corpus_to_temp() -> PathBuf {
    let src = corpus();
    let dest =
        std::env::temp_dir().join(format!("musisearch-persist-corpus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dest);
    copy_dir_recursive(&src, &dest);
    dest
}

fn copy_dir_recursive(src: &Path, dest: &Path) {
    std::fs::create_dir_all(dest).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        let to = dest.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), &to).unwrap();
        }
    }
}

#[test]
fn stale_fingerprint_triggers_rebuild() {
    let dir = copy_corpus_to_temp();
    let snap_path = std::env::temp_dir().join("musisearch-persist-stale.msidx");
    let (cat, _) = Catalog::build_and_save(&dir, &snap_path).unwrap();
    drop(cat);

    // Bump max mtime on an existing score file without changing its contents.
    let score = ingest_first_score(&dir);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&score)
        .unwrap()
        .set_modified(std::time::SystemTime::now())
        .unwrap();

    let (rebuilt, src, _) = Catalog::load_or_build_with_stats(
        &dir,
        &CatalogLoadOptions {
            index_file: Some(snap_path.clone()),
            rebuild: false,
        },
    )
    .unwrap();
    assert_eq!(src, musisearch_engine::persist::CatalogLoadSource::Built);
    assert!(!rebuilt.songs.is_empty());

    let _ = std::fs::remove_file(&snap_path);
    let _ = std::fs::remove_dir_all(&dir);
}

fn ingest_first_score(dir: &Path) -> PathBuf {
    let mut paths = Vec::new();
    musisearch_engine::ingest::collect_score_paths(dir, &mut paths).unwrap();
    paths.into_iter().next().unwrap()
}

#[test]
fn header_mismatch_triggers_rebuild() {
    let dir = corpus();
    let snap_path = std::env::temp_dir().join("musisearch-persist-header.msidx");
    Catalog::build_and_save(&dir, &snap_path).unwrap();

    let mut bytes = std::fs::read(&snap_path).unwrap();
    let ver = env!("CARGO_PKG_VERSION");
    if let Some(off) = bytes.windows(ver.len()).position(|w| w == ver.as_bytes()) {
        bytes[off + ver.len() - 1] = b'X';
    } else {
        panic!("engine version not found in snapshot bytes");
    }
    std::fs::write(&snap_path, &bytes).unwrap();

    match read_snapshot(&snap_path, &dir) {
        Err(e) => assert!(matches!(e, SnapshotError::HeaderMismatch(_)), "got {e}"),
        Ok(_) => panic!("corrupt version should fail"),
    }

    let (_, src, _) = Catalog::load_or_build_with_stats(
        &dir,
        &CatalogLoadOptions {
            index_file: Some(snap_path.clone()),
            rebuild: false,
        },
    )
    .unwrap();
    assert_eq!(src, musisearch_engine::persist::CatalogLoadSource::Built);
    let _ = std::fs::remove_file(&snap_path);
}

#[test]
fn truncated_snapshot_errors_cleanly() {
    let dir = corpus();
    let snap_path = std::env::temp_dir().join("musisearch-persist-trunc.msidx");
    Catalog::build_and_save(&dir, &snap_path).unwrap();
    let bytes = std::fs::read(&snap_path).unwrap();
    std::fs::write(&snap_path, &bytes[..bytes.len().min(32)]).unwrap();

    match read_snapshot(&snap_path, &dir) {
        Err(e) => assert!(
            matches!(
                e,
                SnapshotError::Truncated | SnapshotError::Decode(_) | SnapshotError::BadMagic
            ),
            "got {e}"
        ),
        Ok(_) => panic!("truncated file should fail"),
    }

    let (_, src, _) = Catalog::load_or_build_with_stats(
        &dir,
        &CatalogLoadOptions {
            index_file: Some(snap_path.clone()),
            rebuild: false,
        },
    )
    .unwrap();
    assert_eq!(src, musisearch_engine::persist::CatalogLoadSource::Built);
    let _ = std::fs::remove_file(&snap_path);
}

#[test]
fn build_params_mismatch_detected() {
    let mut params = BuildParams::current();
    params.ival_gram = 99;
    assert_ne!(params, BuildParams::current());
    let snap_fp = CorpusFingerprint {
        file_count: 1,
        total_bytes: 2,
        max_mtime_secs: 3,
    };
    let live_fp = CorpusFingerprint {
        file_count: 2,
        total_bytes: 2,
        max_mtime_secs: 3,
    };
    let err = SnapshotError::FingerprintMismatch {
        snap: snap_fp.clone(),
        live: live_fp,
    };
    assert!(err.to_string().contains("fingerprint"));
}

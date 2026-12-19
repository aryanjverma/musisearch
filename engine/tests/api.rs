//! HTTP API tests using tower `oneshot` (no network).

use axum::Router;
use axum::body::Body;
use http_body_util::BodyExt;
use musisearch_engine::{Catalog, api};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use tower::ServiceExt;

fn app() -> Router {
    static CAT: OnceLock<Arc<Catalog>> = OnceLock::new();
    let cat = CAT.get_or_init(|| {
        Arc::new(Catalog::build(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus")).unwrap())
    });
    api::router(cat.clone())
}

async fn send(req: axum::http::Request<Body>) -> (u16, axum::http::HeaderMap, Vec<u8>) {
    let resp = app().oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let body = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, headers, body)
}

async fn get(uri: &str) -> (u16, Value) {
    let (s, _, b) = send(axum::http::Request::get(uri).body(Body::empty()).unwrap()).await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

async fn post(uri: &str, body: String) -> (u16, Value) {
    let req = axum::http::Request::post(uri)
        .header("content-type", "application/json")
        .body(Body::from(body))
        .unwrap();
    let (s, _, b) = send(req).await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

fn assert_error(v: &Value, code: &str) {
    assert_eq!(v["error"]["code"], code, "{v}");
    assert!(v["error"]["message"].is_string());
}

/// Twinkle's opening from the catalog's own notes, transposed.
async fn twinkle_query(transpose: i64) -> Vec<Value> {
    let (_, detail) = get("/api/songs/twinkle").await;
    let top = detail["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["isTop"] == true)
        .unwrap()["lineId"]
        .as_u64()
        .unwrap();
    let (_, notes) = get(&format!("/api/songs/twinkle/lines/{top}/notes")).await;
    let ns = notes["notes"].as_array().unwrap();
    (0..14)
        .map(|i| {
            let d = ns[i + 1]["onset"].as_f64().unwrap() - ns[i]["onset"].as_f64().unwrap();
            json!({ "midi": ns[i]["midi"].as_i64().unwrap() + transpose, "duration": d })
        })
        .collect()
}

#[tokio::test]
async fn health() {
    let (s, v) = get("/api/health").await;
    assert_eq!(s, 200);
    assert_eq!(v["status"], "ok");
    assert!(v["version"].is_string());
    assert_eq!(v["songCount"], 5);
    assert!(v["lineCount"].as_u64().unwrap() > 6);
    assert!(v["noteCount"].as_u64().unwrap() > 1000);
    assert!(v["buildMs"].is_u64());
}

#[tokio::test]
async fn songs_list_and_filters() {
    let (s, v) = get("/api/songs").await;
    assert_eq!(s, 200);
    assert_eq!(v["total"], 5);
    let song = &v["songs"][0];
    for k in [
        "id",
        "title",
        "composer",
        "genres",
        "format",
        "fileName",
        "fileUrl",
        "key",
        "keyName",
        "timeSignature",
        "tempoBpm",
        "measureCount",
        "lineCount",
        "themeCount",
    ] {
        assert!(song.get(k).is_some(), "missing {k} in {song}");
    }
    let (_, v) = get("/api/songs?genre=Ragtime").await;
    assert_eq!(v["total"], 1);
    assert_eq!(v["songs"][0]["id"], "joplin-the-entertainer");
    assert_eq!(
        v["songs"][0]["fileUrl"],
        "/api/songs/joplin-the-entertainer/file"
    );
    assert_eq!(v["songs"][0]["key"], json!({"fifths": 0, "mode": "major"}));
    assert_eq!(v["songs"][0]["keyName"], "C major");
    assert_eq!(
        v["songs"][0]["timeSignature"],
        json!({"beats": 2, "beatType": 4})
    );
    let (_, v) = get("/api/songs?q=bach").await;
    assert_eq!(v["total"], 1);
    let (_, v) = get("/api/songs?q=happy&genre=children").await;
    assert_eq!(v["total"], 1);
}

#[tokio::test]
async fn song_detail_and_not_found() {
    let (s, v) = get("/api/songs/twinkle").await;
    assert_eq!(s, 200);
    assert_eq!(v["format"], "midi");
    assert_eq!(v["title"], "Twinkle, Twinkle, Little Star");
    let line = &v["lines"][0];
    for k in [
        "lineId",
        "kind",
        "part",
        "staff",
        "voice",
        "track",
        "isTop",
        "noteCount",
    ] {
        assert!(line.get(k).is_some(), "missing {k}");
    }
    let themes = v["themes"].as_array().unwrap();
    assert!(!themes.is_empty());
    let occ = &themes[0]["occurrences"][0];
    for k in [
        "lineId",
        "startMeasure",
        "endMeasure",
        "startBeat",
        "endBeat",
        "startMeasureLabel",
        "endMeasureLabel",
    ] {
        assert!(occ.get(k).is_some(), "missing {k}");
    }
    assert!(themes[0]["themeId"].is_u64() && themes[0]["noteCount"].is_u64());

    let (s, v) = get("/api/songs/nope").await;
    assert_eq!(s, 404);
    assert_error(&v, "not_found");
    let (s, v) = get("/api/nope").await;
    assert_eq!(s, 404);
    assert_error(&v, "not_found");
}

#[tokio::test]
async fn file_endpoint_content_types() {
    for (id, ct) in [
        ("twinkle", "audio/midi"),
        (
            "bach-prelude-c-bwv846",
            "application/vnd.recordare.musicxml+xml",
        ),
    ] {
        let (s, h, b) = send(
            axum::http::Request::get(format!("/api/songs/{id}/file"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(s, 200);
        assert_eq!(h["content-type"], ct);
        assert!(!b.is_empty());
    }
    let (_, _, b) = send(
        axum::http::Request::get("/api/songs/twinkle/file")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(&b[..4], b"MThd");
    assert_eq!(
        api::routes::content_type(Path::new("x.mxl")),
        "application/vnd.recordare.musicxml"
    );
}

#[tokio::test]
async fn line_notes_with_measure_range() {
    let (_, d) = get("/api/songs/bach-prelude-c-bwv846").await;
    let lid = d["lines"][0]["lineId"].as_u64().unwrap();
    let (s, v) = get(&format!(
        "/api/songs/bach-prelude-c-bwv846/lines/{lid}/notes?fromMeasure=2&toMeasure=3"
    ))
    .await;
    assert_eq!(s, 200);
    assert_eq!(v["lineId"], lid);
    let notes = v["notes"].as_array().unwrap();
    assert!(!notes.is_empty());
    assert!(
        notes
            .iter()
            .all(|n| (2..=3).contains(&n["measure"].as_u64().unwrap()))
    );
    for k in ["midi", "onset", "duration", "measure", "beat"] {
        assert!(notes[0].get(k).is_some());
    }
    let (s, v) = get("/api/songs/bach-prelude-c-bwv846/lines/99999/notes").await;
    assert_eq!(s, 404);
    assert_error(&v, "not_found");
    let (s, v) = get("/api/songs/bach-prelude-c-bwv846/lines/abc/notes").await;
    assert_eq!(s, 400);
    assert_error(&v, "bad_request");
}

#[tokio::test]
async fn facets() {
    let (s, v) = get("/api/facets").await;
    assert_eq!(s, 200);
    let genres = v["genres"].as_array().unwrap();
    let trad = genres.iter().find(|g| g["name"] == "traditional").unwrap();
    assert_eq!(trad["count"], 2);
    assert!(genres.iter().any(|g| g["name"] == "baroque"));
    let keys = v["keys"].as_array().unwrap();
    assert!(
        keys.iter()
            .any(|k| k["key"] == json!({"fifths": 0, "mode": "major"}) && k["name"] == "C major")
    );
    assert!(
        v["timeSignatures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["timeSignature"] == json!({"beats": 4, "beatType": 4}))
    );
    assert!(v["tempo"]["min"].as_f64().unwrap() <= v["tempo"]["max"].as_f64().unwrap());
    assert!(
        v["composers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "Scott Joplin")
    );
}

#[tokio::test]
async fn search_shapes_and_modes() {
    let q = twinkle_query(5).await;
    let (s, v) = post(
        "/api/search",
        json!({"notes": q, "mode": "any"}).to_string(),
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(v["mode"], "any");
    assert_eq!(v["queryNoteCount"], 14);
    assert!(v["tookMs"].is_number() && v["candidatesConsidered"].is_u64());
    let r = &v["results"][0];
    assert_eq!(r["rank"], 1);
    assert_eq!(r["song"]["id"], "twinkle");
    assert_eq!(r["transposition"], -5);
    for k in [
        "line",
        "span",
        "score",
        "scoreBreakdown",
        "themeId",
        "matchedNotes",
    ] {
        assert!(r.get(k).is_some(), "missing {k}");
    }
    for k in ["pitch", "rhythm", "theme", "topLine"] {
        assert!(r["scoreBreakdown"][k].is_number());
    }
    assert_eq!(r["span"]["startMeasure"], 1);
    assert_eq!(r["span"]["startMeasureLabel"], "1");
    let mn = r["matchedNotes"].as_array().unwrap();
    assert_eq!(mn.len(), 14);
    assert_eq!(mn[0]["queryIndex"], 0);
    assert_eq!(mn[13]["queryIndex"], 13);
    assert_eq!(
        mn[0]["midi"].as_i64().unwrap(),
        q[0]["midi"].as_i64().unwrap() - 5
    );

    let (s, v) = post(
        "/api/search",
        json!({"notes": q, "mode": "exact"}).to_string(),
    )
    .await;
    assert_eq!(s, 200);
    assert!(
        v["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["song"]["id"] != "twinkle")
    );

    // filters + limit, and rests map queryIndex to the original request index
    let mut with_rest = twinkle_query(0).await;
    with_rest.insert(2, json!({"midi": null, "duration": 0.5}));
    let body = json!({"notes": with_rest, "mode": "exact", "filters": {"genres": ["children"], "keys": [], "tempoMin": 10}, "limit": 1, "maxPerSong": 1});
    let (s, v) = post("/api/search", body.to_string()).await;
    assert_eq!(s, 200, "{v}");
    let res = v["results"].as_array().unwrap();
    assert_eq!(res.len(), 1);
    assert_eq!(res[0]["song"]["id"], "twinkle");
    let qi: Vec<i64> = res[0]["matchedNotes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["queryIndex"].as_i64())
        .collect();
    assert!(!qi.contains(&2), "rest index must not be matched: {qi:?}");
    assert!(qi.contains(&3));
}

#[tokio::test]
async fn search_errors() {
    let (s, v) = post("/api/search", json!({"notes": [{"midi": 60, "duration": 1}, {"midi": null, "duration": 1}, {"midi": 62, "duration": 1}], "mode": "any"}).to_string()).await;
    assert_eq!(s, 400);
    assert_error(&v, "query_too_short");
    let (s, v) = post("/api/search", "{not json".into()).await;
    assert_eq!(s, 400);
    assert_error(&v, "bad_request");
    let (s, v) = post(
        "/api/search",
        json!({"notes": [], "mode": "fuzzy"}).to_string(),
    )
    .await;
    assert_eq!(s, 400);
    assert_error(&v, "bad_request");
    let notes: Vec<Value> = (0..65)
        .map(|i| json!({"midi": 60 + i % 7, "duration": 1}))
        .collect();
    let (s, v) = post(
        "/api/search",
        json!({"notes": notes, "mode": "any"}).to_string(),
    )
    .await;
    assert_eq!(s, 400);
    assert_error(&v, "bad_request");
}

#[tokio::test]
async fn cors_allows_dev_origins() {
    for origin in ["http://localhost:5173", "http://127.0.0.1:5173"] {
        let req = axum::http::Request::builder()
            .method("OPTIONS")
            .uri("/api/search")
            .header("origin", origin)
            .header("access-control-request-method", "POST")
            .header("access-control-request-headers", "content-type")
            .body(Body::empty())
            .unwrap();
        let (_, h, _) = send(req).await;
        assert_eq!(h["access-control-allow-origin"], origin);
    }
    let req = axum::http::Request::get("/api/health")
        .header("origin", "http://evil.example")
        .body(Body::empty())
        .unwrap();
    let (_, h, _) = send(req).await;
    assert!(h.get("access-control-allow-origin").is_none());
}

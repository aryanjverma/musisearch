use musisearch_engine::ingest;
use musisearch_engine::{Catalog, Mode, SearchOptions, SearchRequest, search};
use std::path::Path;

#[test]
fn triplet_musicxml_onsets_and_rhythm_match() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let score = ingest::parse_file(&fixtures.join("triplets.musicxml")).unwrap();
    assert_eq!(score.notes.len(), 6);
    for (k, note) in score.notes.iter().enumerate() {
        assert!((note.onset - k as f64 / 3.0).abs() < 1e-12, "{note:?}");
        assert_eq!(note.dur, 1.0 / 3.0);
    }
    let catalog = Catalog::build(&fixtures).unwrap();
    let query: Vec<_> = [60, 62, 64, 67, 65, 60]
        .into_iter()
        .map(|pitch| (Some(pitch), 1.0 / 3.0))
        .collect();
    let out = search(
        &catalog,
        &SearchRequest::new(&query, Mode::Exact),
        &SearchOptions::default(),
    )
    .unwrap();
    let hit = out
        .hits
        .iter()
        .find(|hit| catalog.songs[hit.song as usize].meta.title == "Triplet Fixture")
        .expect("triplet query matches fixture");
    assert_eq!(hit.rhythm, 1.0);
}

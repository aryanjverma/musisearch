//! Search integration tests. Queries are built from the parsed corpus itself.

use musisearch_engine::model::{Line, Song};
use musisearch_engine::search::{Filters, Hit, SearchError, SearchOutput};
use musisearch_engine::{Catalog, Mode, SearchOptions, SearchRequest, search};
use std::path::Path;
use std::sync::OnceLock;

fn cat() -> &'static Catalog {
    static CAT: OnceLock<Catalog> = OnceLock::new();
    CAT.get_or_init(|| {
        Catalog::build(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus")).unwrap()
    })
}

fn song_by_title(needle: &str) -> &'static Song {
    let c = cat();
    let mut matches: Vec<&Song> = c
        .songs
        .iter()
        .filter(|s| s.meta.title.contains(needle))
        .collect();
    matches.sort_by_key(|s| s.meta.title.len()); // prefer the shortest (main) title
    matches
        .first()
        .copied()
        .unwrap_or_else(|| panic!("no song titled like {needle}"))
}

fn top_line(s: &'static Song) -> &'static Line {
    cat().top_line(s).unwrap()
}

/// Query of `n` notes from `line` starting at note `start`, with IOI-based durations.
fn query_from(line: &Line, start: usize, n: usize, transpose: i32) -> Vec<(Option<u8>, f64)> {
    (start..start + n)
        .map(|i| {
            let note = &line.notes[i];
            let d = if i + 1 < start + n {
                line.notes[i + 1].onset - note.onset
            } else {
                note.dur
            };
            (Some((note.pitch as i32 + transpose) as u8), d)
        })
        .collect()
}

fn run(notes: &[(Option<u8>, f64)], mode: Mode, opts: SearchOptions) -> SearchOutput {
    search(cat(), &SearchRequest::new(notes, mode), &opts).unwrap()
}

fn run_req(req: &SearchRequest) -> SearchOutput {
    search(cat(), req, &SearchOptions::default()).unwrap()
}

fn songs_of(hits: &[Hit]) -> Vec<u32> {
    hits.iter().map(|h| h.song).collect()
}

#[test]
fn twinkle_transposed_found_in_any_mode_not_exact() {
    let tw = song_by_title("Twinkle");
    let q = query_from(top_line(tw), 0, 14, 5);
    let any = run(&q, Mode::Any, SearchOptions::default());
    let top = &any.hits[0];
    assert_eq!(top.song, tw.idx);
    assert_eq!(top.transposition, -5);
    assert!(top.pitch > 0.99 && top.score > 0.9, "{top:?}");
    assert_eq!(cat().lines[top.line as usize].notes[top.start].measure, 1);

    let exact = run(&q, Mode::Exact, SearchOptions::default());
    assert!(
        !songs_of(&exact.hits).contains(&tw.idx),
        "transposed query must miss in exact mode"
    );
    let exact_idx = run(
        &q,
        Mode::Exact,
        SearchOptions {
            force_index: true,
            ..Default::default()
        },
    );
    assert!(!songs_of(&exact_idx.hits).contains(&tw.idx));
}

#[test]
fn twinkle_original_found_in_exact_mode() {
    let tw = song_by_title("Twinkle");
    let q = query_from(top_line(tw), 0, 14, 0);
    for opts in [
        SearchOptions::default(),
        SearchOptions {
            force_index: true,
            ..Default::default()
        },
    ] {
        let out = run(&q, Mode::Exact, opts);
        assert_eq!(out.hits[0].song, tw.idx);
        assert_eq!(out.hits[0].transposition, 0);
        assert!(out.hits.iter().all(|h| h.transposition.rem_euclid(12) == 0));
    }
}

#[test]
fn exact_mode_ignores_octave_but_not_key() {
    for title in ["Twinkle", "Entertainer", "Happy Birthday"] {
        let song = song_by_title(title);
        for shift in [-24, -12, 12, 24] {
            let q = query_from(top_line(song), 0, 10, shift);
            for opts in [
                SearchOptions::default(),
                SearchOptions {
                    force_index: true,
                    ..Default::default()
                },
            ] {
                let out = run(&q, Mode::Exact, opts);
                assert!(
                    !out.hits.is_empty() && out.hits[0].song == song.idx,
                    "{title} shifted {shift}: {:?}",
                    out.hits.first()
                );
                assert_eq!(out.hits[0].transposition, -shift, "{title} {shift}");
            }
            // a non-octave shift must still be rejected in exact mode
            let off = query_from(top_line(song), 0, 10, shift + 1);
            let out = run(&off, Mode::Exact, SearchOptions::default());
            assert!(
                !songs_of(&out.hits).contains(&song.idx),
                "{title} shifted {} matched in exact mode",
                shift + 1
            );
        }
    }
}

#[test]
fn happy_birthday_with_one_wrong_note_in_top3() {
    let hb = song_by_title("Happy Birthday");
    let mut q = query_from(top_line(hb), 0, 12, 0);
    q[5].0 = q[5].0.map(|p| p + 2); // one wrong note
    let out = run(&q, Mode::Any, SearchOptions::default());
    let top3: Vec<u32> = songs_of(&out.hits).into_iter().take(3).collect();
    assert!(top3.contains(&hb.idx), "{:?}", out.hits);
    let h = out.hits.iter().find(|h| h.song == hb.idx).unwrap();
    assert!(h.pitch < 1.0 && h.pitch >= 0.5);
}

#[test]
fn entertainer_opening_found() {
    let ent = song_by_title("Entertainer");
    let q = query_from(top_line(ent), 0, 10, 0);
    let out = run(&q, Mode::Any, SearchOptions::default());
    assert_eq!(out.hits[0].song, ent.idx);
    assert!(
        out.hits
            .iter()
            .any(|h| h.song == ent.idx && cat().lines[h.line as usize].notes[h.start].measure == 1)
    );
    // The famous chorus (with pickup) also maps to 1-based ordinal measures.
    let line = top_line(ent);
    let chorus_start = line
        .notes
        .iter()
        .position(|n| n.measure == 4 && n.beat >= 1.0)
        .unwrap();
    let q = query_from(line, chorus_start, 10, -12);
    let out = run(&q, Mode::Any, SearchOptions::default());
    let h = &out.hits[0];
    assert_eq!(h.song, ent.idx);
    assert_eq!(h.transposition, 12);
    let n = &cat().lines[h.line as usize].notes[h.start];
    assert!(n.measure >= 4, "measure {}", n.measure);
}

#[test]
fn bach_opening_found() {
    let bach = song_by_title("BWV 846");
    // The arpeggio crosses staves: use the cross-staff skyline (staff = None) of the part.
    let line = cat()
        .song_lines(bach)
        .find(|l| l.staff.is_none() && l.kind == musisearch_engine::model::LineKind::Skyline)
        .unwrap_or_else(|| top_line(bach));
    let q = query_from(line, 0, 8, 0);
    let out = run(&q, Mode::Exact, SearchOptions::default());
    assert_eq!(out.hits[0].song, bach.idx);
    // The opening arpeggio repeats, so the measure-1 match may be the best hit or one of its repeats.
    let h = &out.hits[0];
    assert!(h.pitch > 0.99);
    assert!(
        std::iter::once((h.line, h.start))
            .chain(h.repeats.iter().map(|r| (r.line, r.start)))
            .any(|(l, s)| cat().lines[l as usize].notes[s].measure == 1),
        "{h:?}"
    );
    // Right-hand-only opening (top line) also works.
    let q = query_from(top_line(bach), 0, 8, 3);
    let out = run(&q, Mode::Any, SearchOptions::default());
    assert_eq!(out.hits[0].song, bach.idx);
    assert_eq!(out.hits[0].transposition, -3);
}

#[test]
fn force_index_matches_brute_force_top_result() {
    let tw = song_by_title("Twinkle");
    let ent = song_by_title("Entertainer");
    let clementi = cat()
        .songs
        .iter()
        .find(|s| s.meta.composer.as_deref() == Some("Muzio Clementi"))
        .unwrap();
    let queries = vec![
        (query_from(top_line(tw), 0, 14, 5), Mode::Any),
        (query_from(top_line(tw), 0, 14, 0), Mode::Exact),
        (query_from(top_line(ent), 0, 10, 0), Mode::Any),
        (query_from(top_line(clementi), 0, 9, -7), Mode::Any),
        (query_from(top_line(clementi), 20, 12, 0), Mode::Exact),
    ];
    for (q, mode) in queries {
        let brute = run(
            &q,
            mode,
            SearchOptions {
                force_brute: true,
                ..Default::default()
            },
        );
        let idx = run(
            &q,
            mode,
            SearchOptions {
                force_index: true,
                ..Default::default()
            },
        );
        assert!(!brute.used_index && idx.used_index);
        let (b, i) = (&brute.hits[0], &idx.hits[0]);
        assert_eq!(
            (b.song, b.line, b.start, b.end, b.transposition),
            (i.song, i.line, i.start, i.end, i.transposition)
        );
        assert!((b.score - i.score).abs() < 1e-9);
    }
}

#[test]
fn genre_filter_works() {
    let tw = song_by_title("Twinkle");
    let q = query_from(top_line(tw), 0, 14, 0);
    let mut req = SearchRequest::new(&q, Mode::Any);
    req.filters = Some(Filters {
        genres: Some(vec!["Ragtime".into()]),
        ..Default::default()
    });
    let out = run_req(&req);
    assert!(!songs_of(&out.hits).contains(&tw.idx));
    assert!(out.hits.iter().all(|h| {
        cat().songs[h.song as usize]
            .meta
            .genres
            .contains(&"ragtime".to_string())
    }));

    req.filters = Some(Filters {
        genres: Some(vec!["children".into()]),
        ..Default::default()
    });
    let out = run_req(&req);
    assert_eq!(out.hits[0].song, tw.idx);
    assert!(out.hits.iter().all(|h| {
        cat().songs[h.song as usize]
            .meta
            .genres
            .contains(&"children".to_string())
    }));

    // tempo filter excludes everything outside the range
    req.filters = Some(Filters {
        tempo_min: Some(1000.0),
        ..Default::default()
    });
    assert!(run_req(&req).hits.is_empty());
}

#[test]
fn themes_detected_for_twinkle() {
    let tw = song_by_title("Twinkle");
    assert!(!tw.themes.is_empty());
    for t in &tw.themes {
        assert!(t.len >= 7);
        assert!(t.occurrences.len() >= 2);
        assert!(
            t.occurrences
                .iter()
                .all(|o| tw.lines.contains(&o.0) && o.2 >= o.1)
        );
    }
    // A twinkle query lands inside a theme.
    let q = query_from(top_line(tw), 0, 14, 0);
    let out = run(&q, Mode::Any, SearchOptions::default());
    assert!(out.hits[0].theme > 0.5 && out.hits[0].theme_id.is_some());
    // Big pieces have themes too.
    assert!(!song_by_title("Entertainer").themes.is_empty());
}

#[test]
fn rhythm_affects_ranking() {
    let tw = song_by_title("Twinkle");
    let good = query_from(top_line(tw), 0, 14, 0);
    let bad: Vec<(Option<u8>, f64)> = good
        .iter()
        .enumerate()
        .map(|(i, &(p, _))| (p, if i % 2 == 0 { 0.25 } else { 2.0 }))
        .collect();
    let g = run(&good, Mode::Any, SearchOptions::default());
    let b = run(&bad, Mode::Any, SearchOptions::default());
    assert_eq!(b.hits[0].song, tw.idx);
    assert!(g.hits[0].rhythm > b.hits[0].rhythm);
    assert!(g.hits[0].score > b.hits[0].score);
}

#[test]
fn results_respect_limits_and_dedup() {
    let tw = song_by_title("Twinkle");
    let q = query_from(top_line(tw), 0, 14, 0);
    let mut req = SearchRequest::new(&q, Mode::Any);
    req.max_per_song = Some(1);
    req.limit = Some(2);
    let out = run_req(&req);
    assert!(out.hits.len() <= 2);
    let mut songs = songs_of(&out.hits);
    songs.dedup();
    assert_eq!(songs.len(), out.hits.len());
    // default: no two hits of a song overlap in time
    let out = run(&q, Mode::Any, SearchOptions::default());
    for (i, a) in out.hits.iter().enumerate() {
        for b in &out.hits[i + 1..] {
            assert!(a.song != b.song || a.t_end < b.t_start || b.t_end < a.t_start);
        }
        assert!(i == 0 || out.hits[i - 1].score >= a.score);
    }
}

#[test]
fn short_query_rejected() {
    let req = SearchRequest::new(
        &[
            (Some(60), 1.0),
            (None, 1.0),
            (Some(62), 1.0),
            (Some(64), 1.0),
        ],
        Mode::Any,
    );
    assert!(matches!(
        search(cat(), &req, &SearchOptions::default()),
        Err(SearchError::QueryTooShort(_))
    ));
}

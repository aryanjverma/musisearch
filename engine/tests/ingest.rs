//! Ingest integration tests over the real corpus and fixtures.

use musisearch_engine::Catalog;
use musisearch_engine::ingest::{self, read_mxl};
use musisearch_engine::model::{Format, KeyMode, KeySig, LineKind, TimeSig};
use std::io::Write;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}
fn corpus() -> PathBuf {
    root().join("../corpus")
}
fn fixtures() -> PathBuf {
    root().join("tests/fixtures")
}

/// Build tests/fixtures/tiny.mxl from tests/fixtures/tiny-mxl/ (container.xml + tiny.musicxml).
fn build_mxl() -> Vec<u8> {
    let src = fixtures().join("tiny-mxl");
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    // A mimetype entry first, like real .mxl files.
    w.start_file(
        "mimetype",
        opts.compression_method(zip::CompressionMethod::Stored),
    )
    .unwrap();
    w.write_all(b"application/vnd.recordare.musicxml").unwrap();
    for name in ["META-INF/container.xml", "tiny.musicxml"] {
        w.start_file(name, opts).unwrap();
        w.write_all(&std::fs::read(src.join(name)).unwrap())
            .unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Regenerate the checked-in fixture: `cargo test --test ingest -- --ignored regenerate`.
#[test]
#[ignore]
fn regenerate_mxl_fixture() {
    std::fs::write(fixtures().join("tiny.mxl"), build_mxl()).unwrap();
}

#[test]
fn mxl_fixture_reads_rootfile_via_container() {
    let bytes = std::fs::read(fixtures().join("tiny.mxl")).expect("fixture tiny.mxl");
    let xml = read_mxl(&bytes).unwrap();
    // Normalize line endings: git may check the source out with CRLF.
    let norm = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
    let expected = norm(&std::fs::read(fixtures().join("tiny-mxl/tiny.musicxml")).unwrap());
    assert_eq!(norm(&xml), expected);
    let s = ingest::parse_file(&fixtures().join("tiny.mxl")).unwrap();
    assert_eq!(s.format, Format::Musicxml);
    assert_eq!(s.title.as_deref(), Some("Tiny Fixture"));
    assert_eq!(
        s.key,
        Some(KeySig {
            fifths: 1,
            mode: Some(KeyMode::Major)
        })
    );
    assert_eq!(s.tempo, Some(80.0));
    assert_eq!(
        s.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(),
        vec![67, 69, 71, 74, 78, 79]
    );
    assert_eq!(s.notes[4].measure, 2);
    // the generated archive matches what the checked-in fixture contains
    assert_eq!(norm(&read_mxl(&build_mxl()).unwrap()), expected);
}

#[test]
fn corpus_loads_every_file() {
    let files = ingest::load_corpus(&corpus()).unwrap();
    let stems: Vec<&str> = files.iter().map(|f| f.stem.as_str()).collect();
    for s in [
        "twinkle",
        "happy-birthday",
        "clementi-sonatina-op36-no1",
        "bach-prelude-c-bwv846",
        "joplin-the-entertainer",
    ] {
        assert!(stems.contains(&s), "missing {s}: {stems:?}");
    }
    for f in &files {
        assert!(!f.score.notes.is_empty(), "{} has no notes", f.stem);
        assert!(f.score.measure_count >= 1);
        assert_eq!(
            f.score.measure_labels.len() as u32,
            f.score.measure_count,
            "{}",
            f.stem
        );
        assert!(
            f.score
                .notes
                .iter()
                .all(|n| n.measure >= 1 && n.measure <= f.score.measure_count)
        );
        assert!(!f.meta.genres.is_empty(), "{} sidecar genres", f.stem);
    }
}

#[test]
fn corpus_metadata_and_measures() {
    let cat = Catalog::build(&corpus()).unwrap();
    let bach = cat.song("bach-prelude-c-bwv846").unwrap();
    assert_eq!(bach.meta.composer.as_deref(), Some("Johann Sebastian Bach"));
    assert_eq!(
        bach.key,
        Some(KeySig {
            fifths: 0,
            mode: Some(KeyMode::Major)
        })
    );
    assert_eq!(
        bach.time_sig,
        Some(TimeSig {
            beats: 4,
            beat_type: 4
        })
    );
    assert_eq!(bach.measure_count, 35);
    let joplin = cat.song("joplin-the-entertainer").unwrap();
    assert_eq!(
        joplin.time_sig,
        Some(TimeSig {
            beats: 2,
            beat_type: 4
        })
    );
    assert_eq!(joplin.measure_count, 92);
    assert_eq!(joplin.meta.genres, vec!["ragtime"]);
    let clementi = cat.song("clementi-sonatina-op36-no1").unwrap();
    assert_eq!(clementi.measure_count, 38);
    assert!(clementi.tempo.is_some());
    // Every song has exactly one top line, and it is a skyline.
    for s in &cat.songs {
        let tops: Vec<_> = cat.song_lines(s).filter(|l| l.is_top).collect();
        assert_eq!(tops.len(), 1, "{}", s.id);
        assert_eq!(tops[0].kind, LineKind::Skyline);
        assert!(
            cat.song_lines(s)
                .all(|l| l.notes.len() >= 4 && l.ivals.len() + 1 == l.notes.len())
        );
    }
    // Twinkle's top line starts with C C G G A A G.
    let tw = cat.song("twinkle").unwrap();
    let top = cat.top_line(tw).unwrap();
    let p: Vec<u8> = top.notes.iter().take(7).map(|n| n.pitch).collect();
    assert_eq!(p, vec![60, 60, 67, 67, 69, 69, 67]);
    assert_eq!(top.notes[0].measure, 1);
}

#[test]
fn bad_files_are_skipped() {
    let dir = std::env::temp_dir().join(format!("musisearch-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("broken.mid"), b"MThd nope").unwrap();
    std::fs::write(dir.join("broken.musicxml"), b"<score-partwise><part>").unwrap();
    std::fs::copy(fixtures().join("tiny.mxl"), dir.join("ok.mxl")).unwrap();
    let cat = Catalog::build(&dir).unwrap();
    assert_eq!(cat.songs.len(), 1);
    assert_eq!(cat.songs[0].id, "ok");
    assert_eq!(cat.songs[0].meta.title, "Tiny Fixture"); // no sidecar -> score title
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn recursive_corpus_and_colliding_stems() {
    let dir = std::env::temp_dir().join(format!("musisearch-nested-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let sub_a = dir.join("composer-a");
    let sub_b = dir.join("composer-b").join("op1");
    let sub_c = dir.join("unique");
    std::fs::create_dir_all(&sub_a).unwrap();
    std::fs::create_dir_all(&sub_b).unwrap();
    std::fs::create_dir_all(&sub_c).unwrap();
    let mxl = fixtures().join("tiny.mxl");
    std::fs::copy(&mxl, sub_a.join("sonata.mxl")).unwrap();
    std::fs::write(
        sub_a.join("sonata.meta.json"),
        r#"{"title":"Sonata A","composer":"Alice","genres":["classical"]}"#,
    )
    .unwrap();
    std::fs::copy(&mxl, sub_b.join("sonata.mxl")).unwrap();
    std::fs::write(
        sub_b.join("sonata.meta.json"),
        r#"{"title":"Sonata B","composer":"Bob","genres":["romantic"]}"#,
    )
    .unwrap();
    std::fs::copy(&mxl, sub_c.join("standalone.mxl")).unwrap();

    let cat = Catalog::build(&dir).unwrap();
    assert_eq!(cat.songs.len(), 3);
    // Colliding stems derive unique, stable IDs from relative path.
    let a = cat.song("composer-a-sonata").expect("composer-a-sonata");
    let b = cat
        .song("composer-b-op1-sonata")
        .expect("composer-b-op1-sonata");
    // Non-colliding nested stem keeps its stem slug.
    let c = cat.song("standalone").expect("standalone");
    assert_eq!(a.meta.title, "Sonata A");
    assert_eq!(a.meta.composer.as_deref(), Some("Alice"));
    assert_eq!(a.meta.genres, vec!["classical"]);
    assert_eq!(b.meta.title, "Sonata B");
    assert_eq!(b.meta.composer.as_deref(), Some("Bob"));
    assert_eq!(b.meta.genres, vec!["romantic"]);
    assert_eq!(c.meta.title, "Tiny Fixture");

    // Rebuilding produces identical IDs in identical order.
    let cat2 = Catalog::build(&dir).unwrap();
    let ids1: Vec<&str> = cat.songs.iter().map(|s| s.id.as_str()).collect();
    let ids2: Vec<&str> = cat2.songs.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids1, ids2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn empty_and_too_short_scores_are_skipped_by_loader() {
    let dir = std::env::temp_dir().join(format!("musisearch-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // Completely empty score (rests only)
    let rests_only = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="3.1">
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1"><measure number="1"><attributes><divisions>1</divisions></attributes>
    <note><rest/><duration>4</duration><voice>1</voice></note>
  </measure></part>
</score-partwise>"#;
    std::fs::write(dir.join("rests.musicxml"), rests_only).unwrap();

    // Only 3 notes (< MIN_LINE_NOTES = 4)
    let three_notes = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="3.1">
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1"><measure number="1"><attributes><divisions>1</divisions></attributes>
    <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
    <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
    <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
  </measure></part>
</score-partwise>"#;
    std::fs::write(dir.join("short.musicxml"), three_notes).unwrap();

    // 4 simultaneous notes (single chord collapses to 1 note per line -> 0 usable lines)
    let single_chord = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="3.1">
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1"><measure number="1"><attributes><divisions>1</divisions></attributes>
    <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
    <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
    <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice></note>
    <note><chord/><pitch><step>C</step><octave>5</octave></pitch><duration>1</duration><voice>1</voice></note>
  </measure></part>
</score-partwise>"#;
    std::fs::write(dir.join("chord.musicxml"), single_chord).unwrap();

    // Valid fixture
    std::fs::copy(fixtures().join("tiny.mxl"), dir.join("ok.mxl")).unwrap();

    let (files, stats) = ingest::load_corpus_with_stats(&dir).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].stem, "ok");
    assert_eq!(stats.total_files, 4);
    assert_eq!(stats.loaded_files, 1);
    assert_eq!(stats.failed_files, 3);
    assert_eq!(stats.failure_reasons.get("no usable lines"), Some(&3));

    let cat = Catalog::build(&dir).unwrap();
    assert_eq!(cat.songs.len(), 1);
    assert_eq!(cat.songs[0].id, "ok");

    std::fs::remove_dir_all(&dir).ok();
}

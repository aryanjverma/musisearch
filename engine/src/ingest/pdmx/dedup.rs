//! One arrangement per song: melody fingerprints (hashed interval n-grams) plus titles.

use super::Candidate;
use rayon::prelude::*;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// A candidate that passed validation, with its melody fingerprint.
pub(super) struct Accepted {
    pub(super) cand: Candidate,
    pub(super) grams: Vec<u32>,
}

/// Interval n-gram length used for melody fingerprints.
const DEDUP_GRAM: usize = 8;
/// Fingerprint grams shared by more scores than this are too common to identify a song.
const DEDUP_MAX_DF: u32 = 64;
/// Minimum shared grams before two scores can be called the same song.
const DEDUP_MIN_SHARED: usize = 12;
/// Scores with unrelated titles must share this many grams, and two thirds of the larger
/// fingerprint, to be merged (hymn texts sung to a shared tune stay separate).
const DEDUP_MIN_SHARED_UNTITLED: usize = 30;

/// Hashed interval n-grams of a score's melody lines (the top line and whole-score/cross-staff
/// skylines). Interval-based, so arrangements in other keys or octaves still match.
pub(super) fn melody_fingerprint(lines: &[crate::model::Line]) -> Vec<u32> {
    let mut grams: Vec<u32> = lines
        .iter()
        .filter(|l| l.is_top || (l.kind == crate::model::LineKind::Skyline && l.staff.is_none()))
        .flat_map(|l| {
            l.ivals.windows(DEDUP_GRAM).map(|w| {
                // FNV-1a over the interval bytes.
                let mut h: u32 = 0x811c_9dc5;
                for &i in w {
                    h ^= i as u8 as u32;
                    h = h.wrapping_mul(0x0100_0193);
                }
                h
            })
        })
        .collect();
    grams.sort_unstable();
    grams.dedup();
    grams
}

/// Words that say how a score is arranged rather than what song it is.
const TITLE_STOP_WORDS: &[&str] = &[
    "a",
    "an",
    "the",
    "for",
    "and",
    "arr",
    "arranged",
    "arrangement",
    "by",
    "of",
    "from",
    "in",
    "version",
    "easy",
    "simple",
    "simplified",
    "beginner",
    "beginners",
    "intermediate",
    "advanced",
    "level",
    "solo",
    "duet",
    "duo",
    "trio",
    "quartet",
    "quintet",
    "ensemble",
    "orchestra",
    "band",
    "sheet",
    "music",
    "score",
    "full",
    "cover",
    "ost",
    "theme",
    "transcription",
    "transcribed",
    "with",
    "accompaniment",
    "part",
    "parts",
    "satb",
    "ssa",
    "ttbb",
    "edition",
    "short",
    "long",
    "my",
    "new",
    "original",
    "official",
    "mp3",
    "midi",
    "musescore",
    "na",
];

/// Normalized title words with arrangement words and instrument names removed.
pub(super) fn title_key(s: &str) -> Vec<String> {
    let mut ws: Vec<String> = crate::ingest::words(s)
        .into_iter()
        .filter(|w| !TITLE_STOP_WORDS.contains(&w.as_str()))
        .filter(|w| crate::ingest::instruments::family_from_name(w).is_none())
        .collect();
    ws.sort();
    ws.dedup();
    ws
}

/// Two titles name the same song if most words of the shorter one appear in the longer one.
fn titles_match(a: &[Vec<String>], b: &[Vec<String>]) -> bool {
    a.iter().any(|x| {
        b.iter().any(|y| {
            if x.is_empty() || y.is_empty() {
                return false;
            }
            let shared = x.iter().filter(|w| y.binary_search(w).is_ok()).count();
            shared * 5 >= x.len().min(y.len()) * 3
        })
    })
}

/// One kept/dropped pair from content deduplication.
pub(super) struct DedupPair {
    kept: usize,
    dropped: usize,
    shared: usize,
    titles: bool,
}

/// Keep one arrangement per song. Scores are visited from most to least popular; a score is
/// dropped when its melody fingerprint overlaps a kept score's: half of the smaller fingerprint
/// (and a quarter of the larger, so one movement doesn't swallow a whole suite) if the titles
/// match, or two thirds of the larger one (near-identical content) if they don't.
/// Comparing only against kept scores avoids chaining A~B~C into one group.
pub(super) fn dedup_songs(acc: &[Accepted]) -> (Vec<bool>, Vec<DedupPair>) {
    let mut df: rustc_hash::FxHashMap<u32, u32> = rustc_hash::FxHashMap::default();
    for a in acc {
        for &g in &a.grams {
            *df.entry(g).or_insert(0) += 1;
        }
    }
    let eff: Vec<Vec<u32>> = acc
        .par_iter()
        .map(|a| {
            a.grams
                .iter()
                .copied()
                .filter(|g| df.get(g).is_some_and(|&d| d <= DEDUP_MAX_DF))
                .collect()
        })
        .collect();
    let mut order: Vec<usize> = (0..acc.len()).collect();
    order.sort_by(|&a, &b| {
        acc[b]
            .cand
            .popularity
            .cmp(&acc[a].cand.popularity)
            .then(a.cmp(&b))
    });

    let mut keep = vec![false; acc.len()];
    let mut pairs = Vec::new();
    let mut postings: rustc_hash::FxHashMap<u32, Vec<u32>> = rustc_hash::FxHashMap::default();
    let mut shared: rustc_hash::FxHashMap<u32, usize> = rustc_hash::FxHashMap::default();
    for &i in &order {
        shared.clear();
        for g in &eff[i] {
            if let Some(ps) = postings.get(g) {
                for &j in ps {
                    *shared.entry(j).or_insert(0) += 1;
                }
            }
        }
        let mut best: Option<(usize, usize, bool)> = None;
        for (&j, &n) in &shared {
            let j = j as usize;
            if n < DEDUP_MIN_SHARED {
                continue;
            }
            let (a, b) = (eff[i].len(), eff[j].len());
            let titles = titles_match(&acc[i].cand.title_keys, &acc[j].cand.title_keys);
            let dup = (titles && n * 2 >= a.min(b) && n * 4 >= a.max(b))
                || (n >= DEDUP_MIN_SHARED_UNTITLED && n * 3 >= a.max(b) * 2);
            if dup && best.is_none_or(|(_, bn, _)| n > bn) {
                best = Some((j, n, titles));
            }
        }
        if let Some((j, n, titles)) = best {
            pairs.push(DedupPair {
                kept: j,
                dropped: i,
                shared: n,
                titles,
            });
            continue;
        }
        keep[i] = true;
        for &g in &eff[i] {
            postings.entry(g).or_default().push(i as u32);
        }
    }
    (keep, pairs)
}

pub(super) fn write_dedup_report(
    out: &Path,
    acc: &[Accepted],
    pairs: &[DedupPair],
) -> std::io::Result<()> {
    let mut w = BufWriter::new(File::create(out.join("dedup-report.tsv"))?);
    writeln!(
        w,
        "kept_title\tdropped_title\tshared\ttitles_match\tkept_path\tdropped_path"
    )?;
    let clean = |s: &Option<String>| s.as_deref().unwrap_or("").replace(['\t', '\n', '\r'], " ");
    for p in pairs {
        let (k, d) = (&acc[p.kept].cand, &acc[p.dropped].cand);
        writeln!(
            w,
            "{}\t{}\t{}\t{}\t{}\t{}",
            clean(&k.title),
            clean(&d.title),
            p.shared,
            p.titles,
            k.rel.display(),
            d.rel.display()
        )?;
    }
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn acc(title: &str, favs: u64, grams: std::ops::Range<u32>) -> Accepted {
        Accepted {
            cand: Candidate {
                rel: PathBuf::from(format!("{title}.mxl")),
                src: PathBuf::new(),
                title: Some(title.into()),
                composer: None,
                genres: vec![],
                n_notes: 0,
                n_lyrics: 0,
                title_keys: vec![title_key(title)],
                popularity: (favs, 0),
            },
            grams: grams.collect(),
        }
    }

    #[test]
    fn title_keys_ignore_arrangement_words() {
        assert_eq!(
            title_key("Megalovania - String Orchestra"),
            vec!["megalovania"]
        );
        assert_eq!(
            title_key("Silent Night for Cello (very simple)"),
            vec!["night", "silent", "very"]
        );
        assert!(titles_match(
            &[title_key("Silent Night")],
            &[title_key("Silent Night for Cello very simple")]
        ));
        assert!(!titles_match(
            &[title_key("Silent Night")],
            &[title_key("Jingle Bells")]
        ));
        assert!(!titles_match(
            &[title_key("Flute Quartet")],
            &[title_key("Piano Solo")]
        )); // both empty
    }

    #[test]
    fn dedup_keeps_most_popular_arrangement_per_song() {
        let a = vec![
            acc("Nutcracker Suite", 0, 1000..1400), // contains the next one; kept
            acc("Nutcracker - Sugar Plum Fairy", 5, 1000..1060),
            acc("Silent Night (easy piano)", 1, 0..40),
            acc("Silent Night - String Quartet", 9, 10..60), // most popular: kept
            acc("Hymn of Praise", 0, 100..140),              // other song
            acc("Unrelated Title", 0, 10..58),               // near-identical content: dropped
            acc("Another Hymn", 0, 100..118),                // shares a tune, different title: kept
        ];
        let (keep, pairs) = dedup_songs(&a);
        assert_eq!(keep, vec![true, true, false, true, true, false, true]);
        assert!(
            pairs
                .iter()
                .any(|p| p.dropped == 2 && p.kept == 3 && p.titles)
        );
        assert!(pairs.iter().any(|p| p.dropped == 5 && !p.titles));
        assert_eq!(pairs.len(), 2);
    }
}

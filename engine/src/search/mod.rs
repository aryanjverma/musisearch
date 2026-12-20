//! Melody search: prefilter -> candidates -> Smith–Waterman verification -> scoring.

pub mod align;
pub mod candidates;
pub mod filters;
pub mod score;
mod short;

use crate::catalog::Catalog;
use crate::config::*;
use crate::features;
use crate::model::{KeySig, Line, TimeSig};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Exact,
    #[default]
    Any,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryNote {
    /// MIDI pitch, `None` = rest.
    pub midi: Option<i32>,
    /// Duration in quarters.
    pub duration: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filters {
    #[serde(default)]
    pub tempo_min: Option<f32>,
    #[serde(default)]
    pub tempo_max: Option<f32>,
    #[serde(default)]
    pub keys: Option<Vec<KeySig>>,
    #[serde(default)]
    pub time_signatures: Option<Vec<TimeSig>>,
    #[serde(default)]
    pub genres: Option<Vec<String>>,
    /// Instrument families; a song passes if it has any of them.
    #[serde(default)]
    pub instruments: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub notes: Vec<QueryNote>,
    pub mode: Mode,
    #[serde(default)]
    pub filters: Option<Filters>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub max_per_song: Option<usize>,
}

impl SearchRequest {
    /// Convenience constructor from (pitch|None, duration) pairs.
    pub fn new(notes: &[(Option<u8>, f64)], mode: Mode) -> SearchRequest {
        SearchRequest {
            notes: notes
                .iter()
                .map(|&(p, d)| QueryNote {
                    midi: p.map(i32::from),
                    duration: d,
                })
                .collect(),
            mode,
            filters: None,
            limit: None,
            max_per_song: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SearchOptions {
    /// Always use the n-gram index path (never brute force).
    pub force_index: bool,
    /// Always brute force.
    pub force_brute: bool,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum SearchError {
    #[error("{0}")]
    QueryTooShort(String),
    #[error("{0}")]
    BadRequest(String),
}

/// A query prepared for matching (rests folded into inter-onset intervals).
#[derive(Debug, Clone)]
pub struct PreparedQuery {
    pub pitches: Vec<u8>,
    pub ivals: Vec<i8>,
    pub rhythm: Vec<i8>,
    pub has_rhythm: bool,
    /// Index into the request's `notes` for each pitched note.
    pub orig_index: Vec<usize>,
}

pub fn prepare_query(notes: &[QueryNote]) -> Result<PreparedQuery, SearchError> {
    let mut pitches = Vec::new();
    let mut iois: Vec<f64> = Vec::new();
    let mut orig_index = Vec::new();
    let mut has_rhythm = true;
    for (i, n) in notes.iter().enumerate() {
        let valid = n.duration.is_finite() && n.duration > 0.0;
        match n.midi {
            Some(p) => {
                if !(0..=127).contains(&p) {
                    return Err(SearchError::BadRequest(format!(
                        "note {i}: midi {p} out of range 0..127"
                    )));
                }
                if !valid {
                    has_rhythm = false;
                }
                pitches.push(p as u8);
                iois.push(if valid { n.duration } else { 1.0 });
                orig_index.push(i);
            }
            None => {
                if let Some(last) = iois.last_mut()
                    && valid
                {
                    *last += n.duration;
                }
            }
        }
    }
    if pitches.len() < MIN_QUERY_NOTES {
        return Err(SearchError::QueryTooShort(format!(
            "query needs at least {MIN_QUERY_NOTES} pitched notes (got {})",
            pitches.len()
        )));
    }
    if pitches.len() > MAX_QUERY_NOTES {
        return Err(SearchError::BadRequest(format!(
            "query may have at most {MAX_QUERY_NOTES} pitched notes (got {})",
            pitches.len()
        )));
    }
    Ok(PreparedQuery {
        ivals: features::pitch_intervals(&pitches),
        rhythm: features::rhythm_from_iois(&iois),
        pitches,
        has_rhythm,
        orig_index,
    })
}

/// A verified, scored match.
#[derive(Debug, Clone)]
pub struct Hit {
    pub song: u32,
    pub line: u32,
    /// First / last matched line note index (inclusive).
    pub start: usize,
    pub end: usize,
    /// (pitched query note index, line note index) pairs.
    pub aligned: Vec<(usize, usize)>,
    pub pitch: f64,
    pub rhythm: f64,
    pub theme: f64,
    pub top: f64,
    pub score: f64,
    pub transposition: i32,
    pub theme_id: Option<u32>,
    pub t_start: f64,
    pub t_end: f64,
    /// Other matches in the same song (repeats), best first; filled by ranking.
    pub repeats: Vec<Repeat>,
}

/// Another match of the query in the same song as a [`Hit`].
#[derive(Debug, Clone, PartialEq)]
pub struct Repeat {
    pub line: u32,
    pub start: usize,
    pub end: usize,
    pub score: f64,
}

#[derive(Debug, Clone)]
pub struct SearchOutput {
    pub hits: Vec<Hit>,
    pub query: PreparedQuery,
    pub mode: Mode,
    pub took_ms: f64,
    pub candidates_considered: usize,
    pub used_index: bool,
}

/// Turn interval-level alignment pairs into one-to-one note pairs (zero-alloc for normal queries).
fn note_pairs(pairs: &[(usize, usize)], offset: usize) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(pairs.len() + 1);
    let mut used_q_mask = 0u64;
    let mut used_s_mask = 0u64;
    let s_base = pairs.first().map_or(offset, |&(_, sj)| sj + offset);
    let mut fallback_q: Option<rustc_hash::FxHashSet<usize>> = None;
    let mut fallback_s: Option<rustc_hash::FxHashSet<usize>> = None;
    for &(qi, sj) in pairs {
        for (qn, sn) in [(qi, sj + offset), (qi + 1, sj + offset + 1)] {
            let q_used = if qn < 64 {
                (used_q_mask & (1u64 << qn)) != 0
            } else {
                fallback_q.as_ref().is_some_and(|s| s.contains(&qn))
            };
            if q_used {
                continue;
            }
            let s_rel = sn.checked_sub(s_base);
            let s_used = match s_rel {
                Some(r) if r < 64 => (used_s_mask & (1u64 << r)) != 0,
                _ => fallback_s.as_ref().is_some_and(|s| s.contains(&sn)),
            };
            if s_used {
                continue;
            }
            if qn < 64 {
                used_q_mask |= 1u64 << qn;
            } else {
                fallback_q.get_or_insert_default().insert(qn);
            }
            match s_rel {
                Some(r) if r < 64 => used_s_mask |= 1u64 << r,
                _ => {
                    fallback_s.get_or_insert_default().insert(sn);
                }
            }
            out.push((qn, sn));
        }
    }
    out
}

fn median_diffs(
    aligned: &[(usize, usize)],
    q_pitches: &[u8],
    line_notes: &[crate::model::Note],
) -> i32 {
    if aligned.is_empty() {
        return 0;
    }
    if aligned.len() <= 64 {
        let mut buf = [0i32; 64];
        let n = aligned.len();
        for (i, &(qn, sn)) in aligned.iter().enumerate() {
            buf[i] = line_notes[sn].pitch as i32 - q_pitches[qn] as i32;
        }
        buf[..n].sort_unstable();
        buf[n / 2]
    } else {
        let mut v: Vec<i32> = aligned
            .iter()
            .map(|&(qn, sn)| line_notes[sn].pitch as i32 - q_pitches[qn] as i32)
            .collect();
        v.sort_unstable();
        v[v.len() / 2]
    }
}

/// Align the query against `line.ivals[from..to]` (interval indices) and build scored hits.
#[allow(clippy::too_many_arguments)]
fn verify(
    cat: &Catalog,
    q: &PreparedQuery,
    mode: Mode,
    line: &Line,
    from: usize,
    to: usize,
    max_hits: usize,
    scratch: &mut align::SwScratch,
    pitch_buf: &mut Vec<u8>,
    note_idx_buf: &mut Vec<usize>,
) -> Vec<Hit> {
    let to = to.min(line.ivals.len());
    if from >= to {
        return vec![];
    }
    let denom = SUB_EXACT as f64 * q.ivals.len() as f64;
    let min_raw = (MIN_PITCH_SCORE * denom) as f32;
    let song = &cat.songs[line.song as usize];
    // exact key: gate the alignment on pitch class (notes from..=to of the line)
    let gate = if mode == Mode::Exact {
        pitch_buf.clear();
        pitch_buf.extend(line.notes[from..=to].iter().map(|n| n.pitch));
        Some((q.pitches.as_slice(), pitch_buf.as_slice()))
    } else {
        None
    };
    align::smith_waterman_gated_with_scratch(
        &q.ivals,
        &line.ivals[from..to],
        gate,
        max_hits,
        min_raw,
        scratch,
    )
    .into_iter()
    .filter_map(|a| {
        let aligned = note_pairs(&a.pairs, from);
        if aligned.is_empty() {
            return None;
        }
        let transposition = median_diffs(&aligned, &q.pitches, &line.notes);
        // Exact key: same pitch classes, any octave.
        if mode == Mode::Exact && transposition.rem_euclid(12) != 0 {
            return None;
        }
        let pitch = (a.score as f64 / denom).clamp(0.0, 1.0);
        let rhythm = score::rhythm_score(&q.rhythm, &line.rhythm, &aligned, q.has_rhythm);
        note_idx_buf.clear();
        let mut start = usize::MAX;
        let mut end = 0usize;
        for &(_, sn) in &aligned {
            note_idx_buf.push(sn);
            if sn < start {
                start = sn;
            }
            if sn > end {
                end = sn;
            }
        }
        let (theme, theme_id) = score::theme_overlap(song, line, note_idx_buf);
        let top = if line.is_top { 1.0 } else { 0.0 };
        let hit = Hit {
            song: line.song,
            line: line.id,
            start,
            end,
            aligned,
            pitch,
            rhythm,
            theme,
            top,
            score: score::final_score(pitch, rhythm, theme, top),
            transposition,
            theme_id,
            t_start: line.notes[start].onset,
            t_end: line.notes[end].onset,
            repeats: Vec::new(),
        };
        score::passes(&hit).then_some(hit)
    })
    .collect()
}

/// Run a search.
pub fn search(
    cat: &Catalog,
    req: &SearchRequest,
    opts: &SearchOptions,
) -> Result<SearchOutput, SearchError> {
    let t = Instant::now();
    let q = prepare_query(&req.notes)?;
    let limit = req.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let max_per_song = req.max_per_song.unwrap_or(DEFAULT_MAX_PER_SONG).max(1);
    let has_filters = req.filters.as_ref().is_some_and(|f| !f.is_empty());

    // Instrument filters become line ranges (songs are stored grouped by instrument set), so
    // posting lists are sliced instead of scanned; other filters use a per-line mask.
    let filters = req.filters.as_ref().filter(|_| has_filters);
    let (ranges, range_notes): (Option<Vec<std::ops::Range<u32>>>, usize) =
        match filters.and_then(Filters::instrument_list) {
            Some(list) => {
                let (r, n) = cat.instrument_ranges(list);
                (Some(r), n)
            }
            None => (None, cat.note_count),
        };
    let (allowed, filtered_notes): (Option<Vec<bool>>, usize) = match filters {
        Some(f) if f.has_non_instrument() => {
            let song_ok: Vec<bool> = cat
                .songs
                .iter()
                .map(|s| filters::song_passes(s, f))
                .collect();
            let allowed: Vec<bool> = cat.lines.iter().map(|l| song_ok[l.song as usize]).collect();
            let notes: usize = cat
                .lines
                .iter()
                .filter(|l| allowed[l.id as usize])
                .map(|l| l.notes.len())
                .sum();
            (Some(allowed), notes)
        }
        _ => (None, range_notes),
    };
    let in_scope_lines = || -> Box<dyn Iterator<Item = &Line> + '_> {
        match &ranges {
            Some(rs) => Box::new(
                rs.iter()
                    .flat_map(|r| &cat.lines[r.start as usize..r.end as usize]),
            ),
            None => Box::new(cat.lines.iter()),
        }
    };

    let exact = req.mode == Mode::Exact;
    let grams = candidates::query_grams(&q.pitches, &q.ivals, exact, IVAL_GRAM, ABS_GRAM);
    let brute = !opts.force_index
        && (opts.force_brute
            || filtered_notes <= BRUTE_FORCE_MAX_NOTES
            || grams.len() < MIN_GRAMS_FOR_INDEX);
    let _ = max_per_song; // results are grouped per song (see score::rank)
    let per_line = HITS_PER_LINE;

    let (hits, considered): (Vec<Hit>, usize) = if brute {
        let lines: Vec<&Line> = match &allowed {
            None => in_scope_lines().collect(),
            Some(mask) => in_scope_lines().filter(|l| mask[l.id as usize]).collect(),
        };
        let hits = lines
            .par_iter()
            .fold(
                || {
                    (
                        Vec::<Hit>::new(),
                        align::SwScratch::default(),
                        Vec::<u8>::new(),
                        Vec::<usize>::new(),
                    )
                },
                |(mut acc, mut sc, mut pbuf, mut nbuf), l| {
                    acc.extend(verify(
                        cat,
                        &q,
                        req.mode,
                        l,
                        0,
                        l.ivals.len(),
                        per_line,
                        &mut sc,
                        &mut pbuf,
                        &mut nbuf,
                    ));
                    (acc, sc, pbuf, nbuf)
                },
            )
            .map(|(acc, _, _, _)| acc)
            .reduce(Vec::new, |mut a, mut b| {
                a.append(&mut b);
                a
            });
        (hits, lines.len())
    } else {
        let index = if exact {
            &cat.abs_idx
        } else {
            &cat.interval_idx
        };
        let scope = candidates::Scope {
            ranges: ranges.as_deref(),
            allowed: allowed.as_deref(),
            // Only ranges shrink the posting lists, so only they shrink the limits (a mask
            // skips postings while reading full-length lists). Notes ≈ postings per index.
            postings: if ranges.is_some() {
                range_notes.min(index.posting_count())
            } else {
                index.posting_count()
            },
        };
        let mut cands = candidates::vote_filtered(index, &grams, &scope, q.pitches.len());
        // A complete exact diagonal already explains the query. Reserve the broader
        // fallback for queries whose retained candidates have incomplete gram support.
        if q.pitches.len() <= SHORT_QUERY_NOTES
            && !cands.iter().any(|c| c.exact_votes as usize >= grams.len())
        {
            short::supplement(index, &q.pitches, exact, &scope, &cat.lines, &mut cands);
        }
        let qlen = q.pitches.len() as i64;
        // Verify sequentially with a single L1-resident scratch buffer: avoids rayon dispatch
        // overhead for tiny alignments and eliminates cross-query contention under load.
        let mut sc = align::SwScratch::default();
        let mut pbuf = Vec::new();
        let mut nbuf = Vec::new();
        let mut hits = Vec::with_capacity(cands.len().min(64));
        for c in &cands {
            let line = &cat.lines[c.line as usize];
            let from = (c.diag as i64 - WINDOW_PAD as i64).max(0) as usize;
            let to_note = (c.diag as i64 + qlen + WINDOW_PAD as i64).max(0) as usize;
            // note window [from, to_note) -> interval window [from, to_note-1)
            hits.extend(verify(
                cat,
                &q,
                req.mode,
                line,
                from,
                to_note.saturating_sub(1),
                1,
                &mut sc,
                &mut pbuf,
                &mut nbuf,
            ));
        }
        (hits, cands.len())
    };

    let hits = score::rank(hits, limit);
    let took_ms = t.elapsed().as_secs_f64() * 1000.0;
    if took_ms > 1_000.0 {
        tracing::warn!(
            took_ms,
            candidates = considered,
            used_index = !brute,
            request = ?req,
            options = ?opts,
            "slow melody search"
        );
    }
    Ok(SearchOutput {
        hits,
        query: q,
        mode: req.mode,
        took_ms,
        candidates_considered: considered,
        used_index: !brute,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_rests_and_limits() {
        let notes = vec![
            QueryNote {
                midi: None,
                duration: 2.0,
            }, // leading rest ignored
            QueryNote {
                midi: Some(60),
                duration: 1.0,
            },
            QueryNote {
                midi: None,
                duration: 1.0,
            }, // extends previous ioi to 2
            QueryNote {
                midi: Some(62),
                duration: 1.0,
            },
            QueryNote {
                midi: Some(64),
                duration: 1.0,
            },
            QueryNote {
                midi: Some(65),
                duration: 2.0,
            },
        ];
        let q = prepare_query(&notes).unwrap();
        assert_eq!(q.pitches, vec![60, 62, 64, 65]);
        assert_eq!(q.ivals, vec![2, 2, 1]);
        assert_eq!(q.rhythm, vec![0, -2, 0, 2]);
        assert_eq!(q.orig_index, vec![1, 3, 4, 5]);
        assert!(q.has_rhythm);
        assert!(matches!(
            prepare_query(&notes[..4]),
            Err(SearchError::QueryTooShort(_))
        ));
        let long: Vec<QueryNote> = (0..65)
            .map(|i| QueryNote {
                midi: Some(60 + i % 5),
                duration: 1.0,
            })
            .collect();
        assert!(matches!(
            prepare_query(&long),
            Err(SearchError::BadRequest(_))
        ));
        let bad = vec![
            QueryNote {
                midi: Some(200),
                duration: 1.0
            };
            4
        ];
        assert!(matches!(
            prepare_query(&bad),
            Err(SearchError::BadRequest(_))
        ));
        let no_rhythm = vec![
            QueryNote {
                midi: Some(60),
                duration: 0.0
            };
            4
        ];
        assert!(!prepare_query(&no_rhythm).unwrap().has_rhythm);
    }

    #[test]
    fn note_pairs_are_one_to_one() {
        // gap in subject between interval pairs
        let p = note_pairs(&[(0, 0), (1, 2)], 10);
        assert_eq!(p, vec![(0, 10), (1, 11), (2, 13)]);
    }

    #[test]
    fn complete_short_query_keeps_the_original_candidate_budget() {
        let cat =
            Catalog::build(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus"))
                .unwrap();
        let line = cat.lines.iter().find(|line| line.notes.len() >= 6).unwrap();
        let notes: Vec<_> = line.notes[..6]
            .iter()
            .map(|note| (Some(note.pitch), 1.0))
            .collect();
        let req = SearchRequest::new(&notes, Mode::Any);
        let query = prepare_query(&req.notes).unwrap();
        let grams =
            candidates::query_grams(&query.pitches, &query.ivals, false, IVAL_GRAM, ABS_GRAM);
        let original = candidates::vote_filtered(
            &cat.interval_idx,
            &grams,
            &candidates::Scope::all(&cat.interval_idx),
            query.pitches.len(),
        );
        assert!(
            original
                .iter()
                .any(|candidate| candidate.exact_votes as usize >= grams.len())
        );
        let result = search(
            &cat,
            &req,
            &SearchOptions {
                force_index: true,
                force_brute: false,
            },
        )
        .unwrap();
        assert_eq!(result.candidates_considered, original.len());
        assert!(!result.hits.is_empty());
    }

    #[test]
    #[ignore = "requires the external 10k corpus and a release build"]
    fn repeated_noisy_query_has_bounded_scale_latency() {
        let corpus = std::env::var("MUSISEARCH_SCALE_CORPUS")
            .unwrap_or_else(|_| "C:/Users/aryan/musisearch-data/pdmx-piano-10k".into());
        let cat = Catalog::build(std::path::Path::new(&corpus)).unwrap();
        // Captured by the >1s diagnostic during a loaded benchmark run.
        let notes = [
            (Some(69), 0.25),
            (Some(67), 0.25),
            (Some(64), 0.75),
            (Some(64), 0.75),
            (Some(62), 0.25),
            (Some(60), 0.75),
            (Some(60), 0.25),
            (Some(64), 0.75),
        ];
        let mut req = SearchRequest::new(&notes, Mode::Any);
        req.limit = Some(10);
        req.max_per_song = Some(1);
        let opts = SearchOptions {
            force_index: true,
            force_brute: false,
        };
        let mut maximum: f64 = 0.0;
        for _ in 0..20 {
            let result = search(&cat, &req, &opts).unwrap();
            assert!(result.candidates_considered <= MAX_CANDIDATES + SHORT_CANDIDATES);
            maximum = maximum.max(result.took_ms);
        }
        println!("captured query: 20 repetitions, max {maximum:.3} ms");
        assert!(
            maximum < 200.0,
            "max {maximum:.3} ms; check host suspension/load"
        );
    }
}

//! Scoring helpers: rhythm, theme overlap, final score, dedup (DESIGN §3 Score).

use super::{Hit, Repeat};
use crate::config::*;
use crate::model::{Line, Song};
use rustc_hash::FxHashMap;

/// Mean over aligned (query note, line note) pairs of `max(0, 1-|bq-bs|/2)`.
/// The first query note has no rhythm context and is skipped.
pub fn rhythm_score(
    q_rhythm: &[i8],
    s_rhythm: &[i8],
    pairs: &[(usize, usize)],
    has_rhythm: bool,
) -> f64 {
    if !has_rhythm {
        return NO_RHYTHM_SCORE;
    }
    let mut sum = 0.0;
    let mut count = 0usize;
    for &(qn, sn) in pairs {
        if qn == 0 {
            continue;
        }
        if let (Some(&bq), Some(&bs)) = (q_rhythm.get(qn), s_rhythm.get(sn)) {
            sum += (1.0 - (bq as f64 - bs as f64).abs() / 2.0).max(0.0);
            count += 1;
        }
    }
    if count == 0 {
        NO_RHYTHM_SCORE
    } else {
        sum / count as f64
    }
}

/// Fraction of aligned line notes inside a theme occurrence on `line`, and the best theme id.
pub fn theme_overlap(song: &Song, line: &Line, line_notes: &[usize]) -> (f64, Option<u32>) {
    if line_notes.is_empty() || song.themes.is_empty() {
        return (0.0, None);
    }
    let n_notes = line_notes.len();
    let mut inside_mask = 0u64;
    let mut inside_vec: Vec<bool> = Vec::new();
    let use_mask = n_notes <= 64;
    if !use_mask {
        inside_vec.resize(n_notes, false);
    }
    let mut best: Option<(usize, u32)> = None;
    for t in &song.themes {
        let mut count = 0usize;
        for &(l, s, e) in &t.occurrences {
            if l != line.id {
                continue;
            }
            let (lo, hi) = (s as usize, e as usize);
            for (k, &n) in line_notes.iter().enumerate() {
                if lo <= n && n <= hi {
                    if use_mask {
                        inside_mask |= 1u64 << k;
                    } else {
                        inside_vec[k] = true;
                    }
                    count += 1;
                }
            }
        }
        if count > 0 && best.is_none_or(|(c, _)| count > c) {
            best = Some((count, t.id));
        }
    }
    let hits = if use_mask {
        inside_mask.count_ones() as usize
    } else {
        inside_vec.iter().filter(|x| **x).count()
    };
    (hits as f64 / n_notes as f64, best.map(|b| b.1))
}

pub fn final_score(pitch: f64, rhythm: f64, theme: f64, top: f64) -> f64 {
    let base = W_PITCH * pitch + W_RHYTHM * rhythm;
    W_BASE * base + W_THEME * theme + W_TOP * top
}

pub fn passes(h: &Hit) -> bool {
    h.score >= MIN_SCORE && h.pitch >= MIN_PITCH_SCORE
}

/// Group hits by song: the best match represents the song, other matches that don't overlap it in
/// time (repeats, e.g. a returning theme) and score within REPEAT_SCORE_MARGIN of it are listed with
/// it and give it a small ranking bonus. One result per song, best first, truncated to `limit`.
pub fn rank(hits: Vec<Hit>, limit: usize) -> Vec<Hit> {
    let mut by_song: FxHashMap<u32, Vec<Hit>> = FxHashMap::default();
    for h in hits {
        by_song.entry(h.song).or_default().push(h);
    }
    let cmp = |a: &Hit, b: &Hit| {
        b.score
            .total_cmp(&a.score)
            .then(a.song.cmp(&b.song))
            .then(a.line.cmp(&b.line))
            .then(a.start.cmp(&b.start))
    };
    let mut ranked: Vec<(f64, Hit)> = by_song
        .into_values()
        .map(|mut hs| {
            hs.sort_by(cmp);
            let mut kept: Vec<Hit> = Vec::new();
            for h in hs {
                let overlaps = kept
                    .iter()
                    .any(|k| k.t_start <= h.t_end && h.t_start <= k.t_end);
                if !overlaps {
                    kept.push(h);
                }
            }
            let mut it = kept.into_iter();
            let mut best = it.next().expect("non-empty group");
            best.repeats = it
                .filter(|h| h.score >= best.score - REPEAT_SCORE_MARGIN)
                .map(|h| Repeat {
                    line: h.line,
                    start: h.start,
                    end: h.end,
                    score: h.score,
                })
                .collect();
            let extra = best.repeats.len().min(REPEAT_BOOST_MAX_EXTRA);
            (best.score + REPEAT_BOOST * extra as f64, best)
        })
        .collect();
    ranked.sort_by(|(ka, a), (kb, b)| kb.total_cmp(ka).then_with(|| cmp(a, b)));
    ranked.truncate(limit);
    ranked
        .into_iter()
        .map(|(key, mut h)| {
            h.score = key.min(1.0);
            h
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rhythm_scoring() {
        let q = [0, 1, -1, 2];
        assert_eq!(
            rhythm_score(&q, &[0, 1, -1, 2], &[(0, 0), (1, 1), (2, 2), (3, 3)], true),
            1.0
        );
        // differences 1 -> 0.5, 2 -> 0, 0 -> 1
        let s = [3, 2, 1, 2];
        assert!((rhythm_score(&q, &s, &[(0, 0), (1, 1), (2, 2), (3, 3)], true) - 0.5).abs() < 1e-9);
        assert_eq!(rhythm_score(&q, &s, &[(0, 0)], true), NO_RHYTHM_SCORE);
        assert_eq!(rhythm_score(&q, &s, &[(1, 1)], false), NO_RHYTHM_SCORE);
    }

    #[test]
    fn score_formula() {
        assert!((final_score(1.0, 1.0, 1.0, 1.0) - 1.0).abs() < 1e-9);
        assert!((final_score(1.0, 0.5, 0.0, 0.0) - 0.85 * 0.875).abs() < 1e-9);
    }

    fn hit(song: u32, t: f64, score: f64) -> Hit {
        Hit {
            song,
            line: 0,
            start: t as usize,
            end: t as usize + 3,
            aligned: Vec::new(),
            pitch: score,
            rhythm: 1.0,
            theme: 0.0,
            top: 0.0,
            score,
            transposition: 0,
            theme_id: None,
            t_start: t,
            t_end: t + 3.0,
            repeats: Vec::new(),
        }
    }

    #[test]
    fn rank_groups_repeats_per_song_and_boosts_them() {
        // song 2's single match sits between "song 1 + one repeat" and "song 1 + two repeats"
        let rival = 0.90 + REPEAT_BOOST * 1.5;
        let hits = vec![
            hit(1, 0.0, 0.90),
            hit(2, 0.0, rival),
            hit(1, 1.0, 0.89), // overlaps song 1's best: dropped
            hit(1, 10.0, 0.88),
            hit(1, 30.0, 0.70), // too far below the best: not a repeat
        ];
        let out = rank(hits, 10);
        assert_eq!(out.len(), 2, "one result per song");
        assert_eq!(out[0].song, 2);
        assert_eq!(out[1].song, 1);
        assert_eq!(out[1].repeats.len(), 1);
        assert_eq!(out[1].repeats[0].start, 10);
        assert!((out[1].score - (0.90 + REPEAT_BOOST)).abs() < 1e-9);

        // a second repeat puts song 1 ahead
        let mut more = vec![hit(1, 0.0, 0.90), hit(2, 0.0, rival)];
        more.extend([10.0, 20.0].map(|t| hit(1, t, 0.88)));
        let out = rank(more, 10);
        assert_eq!(out[0].song, 1);
        assert_eq!(out[0].repeats.len(), 2);

        // the bonus is capped, and scores never exceed 1
        let many: Vec<Hit> = (0..10).map(|k| hit(4, k as f64 * 10.0, 0.9)).collect();
        let out = rank(many, 10);
        assert_eq!(out[0].repeats.len(), 9);
        assert!((out[0].score - (0.9 + REPEAT_BOOST * REPEAT_BOOST_MAX_EXTRA as f64)).abs() < 1e-9);
        let out = rank(vec![hit(3, 0.0, 1.0), hit(3, 10.0, 1.0)], 10);
        assert_eq!(out[0].score, 1.0);
    }
}

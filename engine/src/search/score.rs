//! Scoring helpers: rhythm, theme overlap, final score, dedup (DESIGN §3 Score).

use super::Hit;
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

/// Sort, remove same-song hits with overlapping time spans, cap per song, truncate.
pub fn rank(mut hits: Vec<Hit>, max_per_song: usize, limit: usize) -> Vec<Hit> {
    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(a.song.cmp(&b.song))
            .then(a.line.cmp(&b.line))
            .then(a.start.cmp(&b.start))
    });
    let mut kept: Vec<Hit> = Vec::new();
    let mut per_song: FxHashMap<u32, usize> = FxHashMap::default();
    for h in hits {
        let overlaps = kept
            .iter()
            .any(|k| k.song == h.song && k.t_start <= h.t_end && h.t_start <= k.t_end);
        if overlaps {
            continue;
        }
        let c = per_song.entry(h.song).or_insert(0);
        if *c >= max_per_song {
            continue;
        }
        *c += 1;
        kept.push(h);
        if kept.len() >= limit {
            break;
        }
    }
    kept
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
}

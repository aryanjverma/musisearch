//! Smith–Waterman local alignment over intervals with affine gaps (DESIGN §3 Verification).

use crate::config::{GAP_EXTEND, GAP_OPEN, SUB_EXACT, SUB_MISMATCH, SUB_NEAR, SUB_SAME_SIGN};

pub fn substitution(q: i8, s: i8) -> f32 {
    let d = (q as i32 - s as i32).abs();
    match d {
        0 => SUB_EXACT,
        1 => SUB_NEAR,
        2 if (q as i32).signum() == (s as i32).signum() => SUB_SAME_SIGN,
        _ => SUB_MISMATCH,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alignment {
    pub score: f32,
    /// Aligned (query interval index, subject interval index) pairs, in order.
    pub pairs: Vec<(usize, usize)>,
}

const NEG: f32 = -1.0e9;

/// Local alignment of query intervals `q` against subject intervals `s`.
/// Returns up to `max_hits` alignments with score >= `min_score` whose end columns
/// are at least `q.len()` apart, best first.
pub fn smith_waterman(q: &[i8], s: &[i8], max_hits: usize, min_score: f32) -> Vec<Alignment> {
    smith_waterman_gated(q, s, None, max_hits, min_score)
}

/// Reusable DP buffers for Smith–Waterman verification (avoids per-candidate allocations).
#[derive(Debug, Default)]
pub struct SwScratch {
    tb_h: Vec<u8>,
    tb_e: Vec<u8>,
    tb_f: Vec<u8>,
    h_prev: Vec<f32>,
    h_cur: Vec<f32>,
    f_prev: Vec<f32>,
    f_cur: Vec<f32>,
    col_best: Vec<(f32, usize)>,
    ends: Vec<(f32, usize, usize)>,
    picked: Vec<usize>,
}

/// Like [`smith_waterman`], but with an optional pitch-class gate for exact-key mode:
/// `gate = (query_pitches, subject_pitches)` (one more entry than the interval slices).
/// Aligning query interval `i` with subject interval `j` only scores as a (near-)match
/// when the notes they arrive at share a pitch class, i.e. the melody is in the same key
/// (any octave). Without the gate, a passage repeated at another pitch (a sequence) can
/// outscore the real match and then be thrown away by the transposition check.
pub fn smith_waterman_gated(
    q: &[i8],
    s: &[i8],
    gate: Option<(&[u8], &[u8])>,
    max_hits: usize,
    min_score: f32,
) -> Vec<Alignment> {
    let mut scratch = SwScratch::default();
    smith_waterman_gated_with_scratch(q, s, gate, max_hits, min_score, &mut scratch)
}

/// Same as [`smith_waterman_gated`], reusing heap buffers in `scratch`.
pub fn smith_waterman_gated_with_scratch(
    q: &[i8],
    s: &[i8],
    gate: Option<(&[u8], &[u8])>,
    max_hits: usize,
    min_score: f32,
    sc: &mut SwScratch,
) -> Vec<Alignment> {
    let (m, n) = (q.len(), s.len());
    if let Some((qp, sp)) = gate {
        debug_assert!(qp.len() > m && sp.len() > n);
    }
    if m == 0 || n == 0 || max_hits == 0 {
        return vec![];
    }
    let w = n + 1;
    let total = (m + 1) * w;
    // traceback: H: 0 stop, 1 diag, 2 from E, 3 from F; E/F: 0 open from H, 1 extend.
    sc.tb_h.clear();
    sc.tb_h.resize(total, 0);
    sc.tb_e.clear();
    sc.tb_e.resize(total, 0);
    sc.tb_f.clear();
    sc.tb_f.resize(total, 0);
    sc.h_prev.clear();
    sc.h_prev.resize(w, 0.0);
    sc.h_cur.clear();
    sc.h_cur.resize(w, 0.0);
    sc.f_prev.clear();
    sc.f_prev.resize(w, NEG);
    sc.f_cur.clear();
    sc.f_cur.resize(w, NEG);
    sc.col_best.clear();
    sc.col_best.resize(w, (0.0, 0));
    for i in 1..=m {
        let mut e = NEG;
        sc.h_cur[0] = 0.0;
        sc.f_cur[0] = NEG;
        let row = i * w;
        let qi = q[i - 1];
        for j in 1..=n {
            let k = row + j;
            // E: horizontal gap (consumes subject)
            let e_open = sc.h_cur[j - 1] + GAP_OPEN;
            let e_ext = e + GAP_EXTEND;
            if e_ext > e_open {
                e = e_ext;
                sc.tb_e[k] = 1;
            } else {
                e = e_open;
            }
            // F: vertical gap (consumes query)
            let f_open = sc.h_prev[j] + GAP_OPEN;
            let f_ext = sc.f_prev[j] + GAP_EXTEND;
            let f = if f_ext > f_open {
                sc.tb_f[k] = 1;
                f_ext
            } else {
                f_open
            };
            sc.f_cur[j] = f;
            let same_key =
                gate.is_none_or(|(qp, sp)| (qp[i] as i32 - sp[j] as i32).rem_euclid(12) == 0);
            let sub = if same_key {
                substitution(qi, s[j - 1])
            } else {
                SUB_MISMATCH
            };
            let d = sc.h_prev[j - 1] + sub;
            let (mut h, mut t) = (0.0f32, 0u8);
            if d > h {
                h = d;
                t = 1;
            }
            if e > h {
                h = e;
                t = 2;
            }
            if f > h {
                h = f;
                t = 3;
            }
            sc.h_cur[j] = h;
            sc.tb_h[k] = t;
            if h > sc.col_best[j].0 {
                sc.col_best[j] = (h, i);
            }
        }
        std::mem::swap(&mut sc.h_prev, &mut sc.h_cur);
        std::mem::swap(&mut sc.f_prev, &mut sc.f_cur);
    }

    sc.ends.clear();
    for (j, &(score, i)) in sc.col_best.iter().enumerate() {
        if score >= min_score && score > 0.0 {
            sc.ends.push((score, i, j));
        }
    }
    if sc.ends.is_empty() {
        return vec![];
    }
    sc.ends
        .sort_by(|a, b| b.0.total_cmp(&a.0).then(a.2.cmp(&b.2)));
    sc.picked.clear();
    let mut out = Vec::with_capacity(max_hits.min(sc.ends.len()));
    let min_gap = m.max(1);
    for &(score, i, j) in &sc.ends {
        if out.len() >= max_hits {
            break;
        }
        if sc.picked.iter().any(|&pj| pj.abs_diff(j) < min_gap) {
            continue;
        }
        sc.picked.push(j);
        out.push(Alignment {
            score,
            pairs: traceback(&sc.tb_h, &sc.tb_e, &sc.tb_f, w, i, j),
        });
    }
    out
}

fn traceback(
    tb_h: &[u8],
    tb_e: &[u8],
    tb_f: &[u8],
    w: usize,
    mut i: usize,
    mut j: usize,
) -> Vec<(usize, usize)> {
    #[derive(PartialEq)]
    enum St {
        H,
        E,
        F,
    }
    let mut st = St::H;
    let mut pairs = Vec::new();
    while i > 0 && j > 0 {
        let k = i * w + j;
        match st {
            St::H => match tb_h[k] {
                1 => {
                    pairs.push((i - 1, j - 1));
                    i -= 1;
                    j -= 1;
                }
                2 => st = St::E,
                3 => st = St::F,
                _ => break,
            },
            St::E => {
                if tb_e[k] == 0 {
                    st = St::H;
                }
                j -= 1;
            }
            St::F => {
                if tb_f[k] == 0 {
                    st = St::H;
                }
                i -= 1;
            }
        }
    }
    pairs.reverse();
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitution_table() {
        assert_eq!(substitution(2, 2), 2.0);
        assert_eq!(substitution(2, 3), 1.0);
        assert_eq!(substitution(-1, 1), -1.0);
        assert_eq!(substitution(2, 4), 0.0);
        assert_eq!(substitution(1, -1), -1.0);
        assert_eq!(substitution(0, 2), -1.0);
        assert_eq!(substitution(5, 0), -1.0);
    }

    #[test]
    fn pitch_class_gate_prefers_same_key_occurrence() {
        // same shape twice: first a whole tone higher, then in the query's key
        let sp: Vec<u8> = vec![62, 64, 66, 67, 50, 60, 62, 64, 65];
        let s: Vec<i8> = sp.windows(2).map(|w| (w[1] as i8) - (w[0] as i8)).collect();
        let qp: Vec<u8> = vec![72, 74, 76, 77]; // C D E F, an octave up
        let q: Vec<i8> = qp.windows(2).map(|w| (w[1] as i8) - (w[0] as i8)).collect();
        let free = smith_waterman(&q, &s, 1, 0.0);
        assert_eq!(
            free[0].pairs[0].1, 0,
            "ungated takes the first (wrong-key) copy"
        );
        let gated = smith_waterman_gated(&q, &s, Some((&qp, &sp)), 1, 0.0);
        assert_eq!(gated[0].pairs[0].1, 5, "gated finds the same-key copy");
        assert_eq!(gated[0].score, 6.0);
    }

    #[test]
    fn exact_match_inside_subject() {
        let q = [2, 2, -4, 5];
        let s = [7, -7, 2, 2, -4, 5, 9, 9];
        let a = smith_waterman(&q, &s, 1, 0.0);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].score, 8.0);
        assert_eq!(a[0].pairs, vec![(0, 2), (1, 3), (2, 4), (3, 5)]);
    }

    #[test]
    fn mismatch_and_affine_gap() {
        // one wrong interval: 2+2+(-1)+2+2 = 7
        let a = smith_waterman(&[2, 2, 5, 2, 2], &[2, 2, -5, 2, 2], 1, 0.0);
        assert_eq!(a[0].score, 7.0);
        assert_eq!(a[0].pairs.len(), 5);
        // subject has two extra intervals: gap open + extend = -2.0
        let q = [3, -2, 4, 1, 1, -5];
        let s = [3, -2, 4, 9, 9, 1, 1, -5];
        let a = smith_waterman(&q, &s, 1, 0.0);
        assert_eq!(a[0].score, 12.0 - 2.0);
        assert_eq!(
            a[0].pairs,
            vec![(0, 0), (1, 1), (2, 2), (3, 5), (4, 6), (5, 7)]
        );
    }

    #[test]
    fn multiple_hits_and_threshold() {
        let q = [4, -2, 3];
        let s = [4, -2, 3, 0, 0, 0, 4, -2, 3];
        let a = smith_waterman(&q, &s, 3, 6.0);
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].pairs[0], (0, 0));
        assert_eq!(a[1].pairs[0], (0, 6));
        assert!(smith_waterman(&q, &[9, 9, 9], 3, 1.0).is_empty());
    }
}

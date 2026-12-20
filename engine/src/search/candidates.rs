//! Candidate generation by n-gram diagonal voting (DESIGN §3 Candidates).

use crate::config::{
    CANDIDATE_SCALE_POSTINGS, DIAG_SPREAD, MAX_CANDIDATES, MAX_GRAM_POSTINGS, MIN_ACTIVE_GRAMS,
};

/// Which part of an index a search reads.
#[derive(Debug, Clone, Copy)]
pub struct Scope<'a> {
    /// Sorted, disjoint line-id ranges (an instrument filter), or `None` for every line.
    pub ranges: Option<&'a [Range<u32>]>,
    /// Per-line mask for the remaining filters, if any.
    pub allowed: Option<&'a [bool]>,
    /// Postings in scope; sizes the candidate limits (see [`scale`]).
    pub postings: usize,
}

impl<'a> Scope<'a> {
    /// The whole index, unfiltered.
    pub fn all(index: &NgramIndex) -> Scope<'a> {
        Scope {
            ranges: None,
            allowed: None,
            postings: index.posting_count(),
        }
    }

    /// The parts of a line-sorted posting list that fall inside `ranges` (binary search).
    pub fn restrict<'p>(&self, list: &'p [Posting]) -> Vec<&'p [Posting]> {
        let Some(ranges) = self.ranges else {
            return vec![list];
        };
        let mut out = Vec::new();
        let mut from = 0;
        for r in ranges {
            let rest = &list[from..];
            let a = from + rest.partition_point(|p| p.line < r.start);
            let b = a + list[a..].partition_point(|p| p.line < r.end);
            if b > a {
                out.push(&list[a..b]);
            }
            from = b;
            if from == list.len() {
                break;
            }
        }
        out
    }

    #[inline]
    pub fn allows(&self, line: u32) -> bool {
        self.allowed
            .is_none_or(|m| m.get(line as usize).copied().unwrap_or(false))
    }
}

/// Multiply a candidate limit by the searched postings relative to `CANDIDATE_SCALE_POSTINGS`
/// (never below 1x), so a filtered search of a big index behaves like a small index.
pub fn scale(postings: usize, limit: usize) -> usize {
    // Linear, not sqrt: on the 70k-song corpus sqrt scaling halved latency but cost ~9 points
    // of top-1 on 12-note queries with a wrong note.
    let f = (postings as f64 / CANDIDATE_SCALE_POSTINGS as f64).max(1.0);
    (limit as f64 * f).round() as usize
}
use crate::index::{NgramIndex, abs_key, ival_key};
use crate::model::Posting;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ops::Range;

/// Bias added to signed `diag` so `(line, diag)` packs monotonically into `u64`.
const DIAG_BIAS: i32 = 1 << 30;

/// A (line, diagonal) pair; `diag` is the line note index aligned with query note 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub line: u32,
    pub diag: i32,
    /// Votes including neighbouring diagonals (diag±DIAG_SPREAD).
    pub votes: u32,
    /// Votes on exactly this diagonal (tie-breaker).
    pub exact_votes: u32,
}

/// Wrapper that orders the **best** candidate as smallest (for a bounded min-heap).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HeapItem(Candidate);

impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reverse of the desired global ranking so `BinaryHeap::peek` returns the worst kept item.
        other
            .0
            .votes
            .cmp(&self.0.votes)
            .then(other.0.exact_votes.cmp(&self.0.exact_votes))
            .then(self.0.line.cmp(&other.0.line))
            .then(self.0.diag.cmp(&other.0.diag))
    }
}

impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Query gram keys with their query positions.
pub fn query_grams(
    pitches: &[u8],
    ivals: &[i8],
    exact: bool,
    ival_gram: usize,
    abs_gram: usize,
) -> Vec<(usize, u32)> {
    if exact {
        pitches.windows(abs_gram).map(abs_key).enumerate().collect()
    } else {
        ivals.windows(ival_gram).map(ival_key).enumerate().collect()
    }
}

/// Vote for (line, diag) pairs; `allowed[line]` restricts to filtered lines.
pub fn vote(
    index: &NgramIndex,
    grams: &[(usize, u32)],
    allowed: &[bool],
    qlen: usize,
) -> Vec<Candidate> {
    let scope = Scope {
        allowed: Some(allowed),
        ..Scope::all(index)
    };
    vote_filtered(index, grams, &scope, qlen)
}

/// Vote for (line, diag) pairs using packed `(line, diag)` sorting, O(k) sliding-window
/// smoothing, per-line suppression, and a bounded top-K heap (zero hash lookups).
/// Only postings inside `scope` are read.
pub fn vote_filtered(
    index: &NgramIndex,
    grams: &[(usize, u32)],
    scope: &Scope<'_>,
    qlen: usize,
) -> Vec<Candidate> {
    // Gather in-scope posting slices, sorted rarest-first, and skip ultra-common grams
    // (like repeated notes `[0,0,0]`) when enough rarer grams remain.
    let mut lists: Vec<(usize, Vec<&[Posting]>, usize)> = Vec::with_capacity(grams.len());
    for &(qpos, key) in grams {
        let parts = scope.restrict(index.get(key));
        let n: usize = parts.iter().map(|p| p.len()).sum();
        if n > 0 {
            lists.push((qpos, parts, n));
        }
    }
    if lists.is_empty() {
        return Vec::new();
    }
    lists.sort_unstable_by_key(|l| l.2);
    let max_postings = scale(scope.postings, MAX_GRAM_POSTINGS);
    let max_candidates = scale(scope.postings, MAX_CANDIDATES);
    let mut active_len = lists.len();
    while active_len > MIN_ACTIVE_GRAMS && lists[active_len - 1].2 > max_postings {
        active_len -= 1;
    }
    lists.truncate(active_len);
    let total: usize = lists.iter().map(|l| l.2).sum();

    let mut raw: Vec<u64> = Vec::with_capacity(total);
    for (qpos, parts, _) in lists {
        let qp = qpos as i32;
        for list in parts {
            for p in list {
                if scope.allows(p.line) {
                    let db = (p.pos as i32 - qp).wrapping_add(DIAG_BIAS) as u32;
                    raw.push(((p.line as u64) << 32) | db as u64);
                }
            }
        }
    }
    if raw.is_empty() {
        return Vec::new();
    }
    raw.sort_unstable();

    let radius = ((qlen / 2) as i32).max(DIAG_SPREAD);
    let mut heap: BinaryHeap<HeapItem> = BinaryHeap::with_capacity(max_candidates + 1);
    let mut rle: Vec<(i32, u32)> = Vec::new();
    let mut line_cands: Vec<Candidate> = Vec::new();
    let mut line_picked: Vec<i32> = Vec::new();

    let mut i = 0;
    while i < raw.len() {
        let line = (raw[i] >> 32) as u32;
        rle.clear();
        // Run-length encode all distinct diagonals on `line` (already sorted by diag).
        while i < raw.len() && (raw[i] >> 32) as u32 == line {
            let key = raw[i];
            let mut cnt = 1u32;
            i += 1;
            while i < raw.len() && raw[i] == key {
                cnt += 1;
                i += 1;
            }
            let diag = (key as u32).wrapping_sub(DIAG_BIAS as u32) as i32;
            rle.push((diag, cnt));
        }

        // Fast path: if the line has only 1 hit total and the heap is already full with >1 votes, skip!
        if rle.len() == 1 && heap.len() == max_candidates {
            let (diag, exact_votes) = rle[0];
            let c = Candidate {
                line,
                diag,
                votes: exact_votes,
                exact_votes,
            };
            if let Some(worst) = heap.peek()
                && HeapItem(c) < *worst
            {
                heap.pop();
                heap.push(HeapItem(c));
            }
            continue;
        }

        // Two-pointer sliding-window smoothing over [diag - DIAG_SPREAD, diag + DIAG_SPREAD].
        line_cands.clear();
        let (mut lo, mut hi, mut win_sum) = (0usize, 0usize, 0u32);
        let worst_votes = if heap.len() == max_candidates {
            heap.peek().map_or(0, |w| w.0.votes)
        } else {
            0
        };
        for idx in 0..rle.len() {
            let (diag, exact_votes) = rle[idx];
            while hi < rle.len() && rle[hi].0 <= diag + DIAG_SPREAD {
                win_sum += rle[hi].1;
                hi += 1;
            }
            while lo < rle.len() && rle[lo].0 < diag - DIAG_SPREAD {
                win_sum -= rle[lo].1;
                lo += 1;
            }
            if win_sum >= worst_votes {
                line_cands.push(Candidate {
                    line,
                    diag,
                    votes: win_sum,
                    exact_votes,
                });
            }
        }
        if line_cands.is_empty() {
            continue;
        }
        if line_cands.len() > 1 {
            line_cands.sort_unstable_by(|a, b| {
                b.votes
                    .cmp(&a.votes)
                    .then(b.exact_votes.cmp(&a.exact_votes))
                    .then(a.diag.cmp(&b.diag))
            });
        }
        line_picked.clear();
        for c in &line_cands {
            if line_picked.iter().any(|&d| (d - c.diag).abs() <= radius) {
                continue;
            }
            line_picked.push(c.diag);
            if heap.len() < max_candidates {
                heap.push(HeapItem(*c));
            } else if let Some(worst) = heap.peek() {
                if HeapItem(*c) < *worst {
                    heap.pop();
                    heap.push(HeapItem(*c));
                } else {
                    break;
                }
            }
        }
    }

    let mut picked: Vec<Candidate> = heap.into_iter().map(|h| h.0).collect();
    picked.sort_unstable_by(|a, b| {
        b.votes
            .cmp(&a.votes)
            .then(b.exact_votes.cmp(&a.exact_votes))
            .then(a.line.cmp(&b.line))
            .then(a.diag.cmp(&b.diag))
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features;
    use crate::model::{Line, LineKind, Note};

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn diagonal_voting_tolerates_a_wrong_note() {
        let pitches: Vec<u8> = vec![50, 55, 60, 62, 64, 65, 67, 69, 71, 72, 60, 55];
        let notes: Vec<Note> = pitches
            .iter()
            .enumerate()
            .map(|(i, &p)| Note {
                pitch: p,
                onset: i as f64,
                dur: 1.0,
                measure: 1,
                beat: 0.0,
            })
            .collect();
        let line = Line {
            id: 0,
            song: 0,
            kind: LineKind::Skyline,
            part: None,
            staff: None,
            voice: None,
            track: None,
            is_top: true,
            ivals: features::intervals(&notes),
            rhythm: features::rhythm_buckets(&notes),
            notes,
        };
        let idx = NgramIndex::build_intervals(&[line]);
        // query = notes 3..10 transposed +2 with one wrong note
        let mut q: Vec<u8> = pitches[3..10].iter().map(|p| p + 2).collect();
        q[6] += 1;
        let qi = features::pitch_intervals(&q);
        let grams = query_grams(&q, &qi, false, 3, 4);
        let c = vote(&idx, &grams, &[true], q.len());
        // Ranges that exclude line 0 behave like a mask that does.
        let none = Scope {
            ranges: Some(&[1..5]),
            ..Scope::all(&idx)
        };
        assert!(vote_filtered(&idx, &grams, &none, q.len()).is_empty());
        let some = Scope {
            ranges: Some(&[0..1]),
            ..Scope::all(&idx)
        };
        assert_eq!(vote_filtered(&idx, &grams, &some, q.len()), c);
        assert_eq!(c[0].line, 0);
        assert_eq!(c[0].diag, 3);
        assert!(vote(&idx, &grams, &[false], q.len()).is_empty());
    }

    #[test]
    fn restrict_slices_line_sorted_postings_to_ranges() {
        let list: Vec<Posting> = [0u32, 1, 1, 3, 4, 7, 9]
            .iter()
            .map(|&line| Posting { line, pos: 0 })
            .collect();
        let idx = NgramIndex::default();
        let scope = Scope {
            ranges: Some(&[1..2, 4..8, 20..30]),
            ..Scope::all(&idx)
        };
        let lines: Vec<u32> = scope
            .restrict(&list)
            .into_iter()
            .flatten()
            .map(|p| p.line)
            .collect();
        assert_eq!(lines, vec![1, 1, 4, 7]);
        assert_eq!(Scope::all(&idx).restrict(&list), vec![&list[..]]);
        assert_eq!(scale(1, 300), 300);
        assert_eq!(scale(crate::config::CANDIDATE_SCALE_POSTINGS * 3, 300), 900);
    }
}

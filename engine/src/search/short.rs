//! Bounded, note-error-tolerant retrieval using the existing four-note indexes.

use super::candidates::{Candidate, Scope, scale};
use crate::config::{SHORT_CANDIDATES, SHORT_MAX_LIST, SHORT_POSTINGS_BUDGET};
use crate::index::{NgramIndex, abs_key, ival_key};
use crate::model::Line;
use rustc_hash::FxHashMap;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Add candidates supported by exact or single-note-corrected grams. Each query
/// position contributes at most once per diagonal, even if many variants hit it.
pub fn supplement(
    index: &NgramIndex,
    pitches: &[u8],
    exact: bool,
    scope: &Scope<'_>,
    lines: &[Line],
    candidates: &mut Vec<Candidate>,
) {
    let max_list = scale(scope.postings, SHORT_MAX_LIST);
    let budget = scale(scope.postings, SHORT_POSTINGS_BUDGET);
    let max_candidates = scale(scope.postings, SHORT_CANDIDATES);
    let mut lists = Vec::new();
    for (qpos, notes) in pitches.windows(4).enumerate() {
        let key = |p: &[u8]| {
            if exact {
                abs_key(p)
            } else {
                let ivals = crate::features::pitch_intervals(p);
                ival_key(&ivals)
            }
        };
        let original = key(notes);
        let mut keys = vec![(original, true)];
        for note in 0..4 {
            for delta in [-2, -1, 1, 2] {
                let value = notes[note] as i32 + delta;
                if !(0..=127).contains(&value) {
                    continue;
                }
                let mut corrected = [notes[0], notes[1], notes[2], notes[3]];
                corrected[note] = value as u8;
                keys.push((key(&corrected), false));
            }
        }
        keys.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        keys.dedup_by_key(|entry| entry.0);
        for (key, is_exact) in keys {
            let parts = scope.restrict(index.get(key));
            let n: usize = parts.iter().map(|p| p.len()).sum();
            if n == 0 || n > max_list {
                continue;
            }
            // Posting frequency is an inexpensive rarity proxy, not document frequency.
            let idf = ((scope.postings.max(1) as f64 / n as f64).ln() * 4.0) as u64;
            let weight = (idf.clamp(1, 63) * if is_exact { 2 } else { 1 }) as u8;
            lists.push((qpos, parts, n, weight));
        }
    }
    lists.sort_unstable_by_key(|l| l.2);
    let mut evidence: FxHashMap<u64, u64> = FxHashMap::default();
    let mut scanned = 0;
    for (qpos, parts, n, weight) in lists {
        if scanned + n > budget {
            break;
        }
        scanned += n;
        for posting in parts.into_iter().flatten() {
            if !scope.allows(posting.line) {
                continue;
            }
            let diag = posting.pos as i32 - qpos as i32;
            let packed = ((posting.line as u64) << 32) | ((diag as u32) ^ (1 << 31)) as u64;
            let slot = qpos * 8;
            let entry = evidence.entry(packed).or_default();
            if ((*entry >> slot) & 0xff) < weight as u64 {
                *entry = (*entry & !(0xff << slot)) | ((weight as u64) << slot);
            }
        }
    }
    let mut heap = BinaryHeap::new();
    for (packed, weights) in evidence {
        let line = (packed >> 32) as u32;
        let diag = ((packed as u32) ^ (1 << 31)) as i32;
        let score: u32 = (0..pitches.len() - 3)
            .map(|qpos| ((weights >> (qpos * 8)) & 0xff) as u32)
            .sum();
        let item = (
            score,
            lines[line as usize].is_top,
            Reverse(line),
            Reverse(diag),
        );
        if heap.len() < max_candidates {
            heap.push(Reverse(item));
        } else if heap.peek().is_some_and(|worst| item > worst.0) {
            heap.pop();
            heap.push(Reverse(item));
        }
    }
    let mut picked: Vec<_> = heap.into_iter().map(|item| item.0).collect();
    picked.sort_unstable_by(|a, b| b.cmp(a));
    let radius = (pitches.len() / 2) as i32;
    for (votes, _, Reverse(line), Reverse(diag)) in picked {
        if candidates
            .iter()
            .any(|c| c.line == line && (c.diag - diag).abs() <= radius)
        {
            continue;
        }
        candidates.push(Candidate {
            line,
            diag,
            votes,
            exact_votes: votes,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LineKind, Note};

    fn line(pitches: &[u8]) -> Line {
        let notes: Vec<_> = pitches
            .iter()
            .enumerate()
            .map(|(i, &pitch)| Note {
                pitch,
                onset: i as f64,
                dur: 1.0,
                measure: 1,
                beat: i as f64,
            })
            .collect();
        Line {
            id: 0,
            song: 0,
            kind: LineKind::Skyline,
            part: None,
            staff: None,
            voice: None,
            track: None,
            is_top: true,
            ivals: crate::features::intervals(&notes),
            rhythm: crate::features::rhythm_buckets(&notes),
            notes,
        }
    }

    #[test]
    fn interior_note_error_without_any_exact_gram() {
        let pitches = [60, 64, 62, 69, 65, 72];
        let lines = [line(&pitches)];
        for exact in [false, true] {
            let index = if exact {
                NgramIndex::build_absolute(&lines)
            } else {
                NgramIndex::build_intervals(&lines)
            };
            for error in [-2, -1, 1, 2] {
                let mut query = pitches;
                query[2] = (query[2] as i32 + error) as u8;
                let ivals = crate::features::pitch_intervals(&query);
                let grams = super::super::candidates::query_grams(&query, &ivals, exact, 3, 4);
                assert!(grams.iter().all(|&(_, key)| index.get(key).is_empty()));
                let mut candidates = Vec::new();
                supplement(
                    &index,
                    &query,
                    exact,
                    &Scope::all(&index),
                    &lines,
                    &mut candidates,
                );
                assert!(candidates.iter().any(|c| c.line == 0 && c.diag == 0));
                candidates.clear();
                supplement(
                    &index,
                    &query,
                    exact,
                    &Scope {
                        allowed: Some(&[false]),
                        ..Scope::all(&index)
                    },
                    &lines,
                    &mut candidates,
                );
                assert!(candidates.is_empty());
            }
        }
    }

    #[test]
    fn any_key_variants_preserve_transposition_and_existing_candidates() {
        let lines = [line(&[60, 64, 62, 69, 65, 72])];
        let index = NgramIndex::build_intervals(&lines);
        let mut candidates = vec![Candidate {
            line: 0,
            diag: 0,
            votes: 3,
            exact_votes: 3,
        }];
        supplement(
            &index,
            &[65, 69, 68, 74, 70, 77],
            false,
            &Scope::all(&index),
            &lines,
            &mut candidates,
        );
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].votes, 3);
    }

    #[test]
    fn large_posting_lists_cannot_exceed_the_supplement_budget() {
        let lines = [line(&[60, 64, 62, 69])];
        let key = abs_key(&[60, 64, 62, 69]);
        let mut index = NgramIndex {
            postings: (0..SHORT_MAX_LIST as u32)
                .map(|pos| crate::model::Posting { line: 0, pos })
                .collect(),
            ..NgramIndex::default()
        };
        index.offsets.insert(key, (0, SHORT_MAX_LIST as u32));
        let mut candidates = Vec::new();
        supplement(
            &index,
            &[60, 64, 62, 69],
            true,
            &Scope::all(&index),
            &lines,
            &mut candidates,
        );
        assert!(!candidates.is_empty());
        assert!(candidates.len() <= SHORT_CANDIDATES);
        // A list above the cap is skipped before iterating over any postings.
        index.postings.push(crate::model::Posting {
            line: 0,
            pos: SHORT_MAX_LIST as u32,
        });
        index.offsets.insert(key, (0, SHORT_MAX_LIST as u32 + 1));
        candidates.clear();
        supplement(
            &index,
            &[60, 64, 62, 69],
            true,
            &Scope::all(&index),
            &lines,
            &mut candidates,
        );
        assert!(candidates.is_empty());
    }
}

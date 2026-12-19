//! N-gram inverted indexes over lines (DESIGN §3 Index keys).

use crate::config::{ABS_GRAM, IVAL_GRAM};
use crate::model::{Line, Posting};
use rayon::prelude::*;
use rustc_hash::FxHashMap;

/// Interval 3-gram key: `Σ (ival+32) << 6k`.
pub fn ival_key(ivals: &[i8]) -> u32 {
    ivals
        .iter()
        .enumerate()
        .map(|(k, &v)| ((v as i32 + 32) as u32) << (6 * k))
        .sum()
}

/// Exact-key 4-gram key: pitch class of the first note (4 bits) followed by the
/// three interval values packed like [`ival_key`]. This pins the key (C stays C)
/// but ignores the octave, so a melody entered an octave higher or lower than the
/// score still hits the same posting list.
pub fn abs_key(pitches: &[u8]) -> u32 {
    let first = pitches.first().copied().unwrap_or(0);
    let ivals = pitches
        .windows(2)
        .enumerate()
        .map(|(k, w)| {
            let d = (w[1] as i32 - w[0] as i32).clamp(-31, 31);
            ((d + 32) as u32) << (6 * k)
        })
        .sum::<u32>();
    (first % 12) as u32 | (ivals << 4)
}

/// Generic inverted index from u32 gram keys to postings stored contiguously (CSR layout).
#[derive(Debug, Default)]
pub struct NgramIndex {
    /// All postings grouped by gram key; each key's slice is sorted by `(line, pos)`.
    pub postings: Vec<Posting>,
    /// Gram key -> `(start, len)` range inside `postings`.
    pub offsets: FxHashMap<u32, (u32, u32)>,
    pub gram: usize,
}

impl NgramIndex {
    fn build_with<F>(lines: &[Line], gram: usize, keys: F) -> NgramIndex
    where
        F: Fn(&Line, &mut Vec<u32>) + Sync,
    {
        // Count total postings first so we can allocate once and avoid Vec::append copies.
        let mut all: Vec<(u32, Posting)> = lines
            .par_iter()
            .flat_map(|l| {
                let mut kbuf = Vec::new();
                keys(l, &mut kbuf);
                let line = l.id;
                kbuf.into_iter()
                    .enumerate()
                    .map(move |(pos, k)| {
                        (
                            k,
                            Posting {
                                line,
                                pos: pos as u32,
                            },
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        all.par_sort_unstable();

        let mut postings = Vec::with_capacity(all.len());
        let mut offsets: FxHashMap<u32, (u32, u32)> = FxHashMap::default();
        let mut i = 0;
        while i < all.len() {
            let k = all[i].0;
            let start = postings.len() as u32;
            let mut j = i;
            while j < all.len() && all[j].0 == k {
                postings.push(all[j].1);
                j += 1;
            }
            let len = (j - i) as u32;
            offsets.insert(k, (start, len));
            i = j;
        }
        drop(all);
        offsets.shrink_to_fit();
        NgramIndex {
            postings,
            offsets,
            gram,
        }
    }

    /// Interval 3-gram index (each posting's `pos` is the index of the gram's first note).
    pub fn build_intervals(lines: &[Line]) -> NgramIndex {
        Self::build_with(lines, IVAL_GRAM, |l, out| {
            out.extend(l.ivals.windows(IVAL_GRAM).map(ival_key));
        })
    }

    /// Exact-key 4-gram index (pitch class + intervals; octave-invariant).
    pub fn build_absolute(lines: &[Line]) -> NgramIndex {
        Self::build_with(lines, ABS_GRAM, |l, out| {
            let notes = &l.notes;
            if notes.len() < ABS_GRAM {
                return;
            }
            for w in notes.windows(ABS_GRAM) {
                let first = w[0].pitch;
                let d0 = ((w[1].pitch as i32 - w[0].pitch as i32).clamp(-31, 31) + 32) as u32;
                let d1 = ((w[2].pitch as i32 - w[1].pitch as i32).clamp(-31, 31) + 32) as u32;
                let d2 = ((w[3].pitch as i32 - w[2].pitch as i32).clamp(-31, 31) + 32) as u32;
                let ivals = d0 | (d1 << 6) | (d2 << 12);
                out.push((first % 12) as u32 | (ivals << 4));
            }
        })
    }

    #[inline]
    pub fn get(&self, key: u32) -> &[Posting] {
        match self.offsets.get(&key) {
            Some(&(start, len)) => {
                let s = start as usize;
                &self.postings[s..s + len as usize]
            }
            None => &[],
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.offsets.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    #[inline]
    pub fn posting_count(&self) -> usize {
        self.postings.len()
    }

    pub fn max_posting_len(&self) -> usize {
        self.offsets
            .values()
            .map(|&(_, len)| len as usize)
            .max()
            .unwrap_or(0)
    }
}

/// Exact-key mode index.
pub type AbsIndex = NgramIndex;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features;
    use crate::model::{LineKind, Note};

    #[test]
    fn key_packing_is_injective_on_ranges() {
        assert_eq!(ival_key(&[0, 0, 0]), 32 | (32 << 6) | (32 << 12));
        assert_eq!(ival_key(&[-31, 31, 1]), 1 | (63 << 6) | (33 << 12));
        assert_ne!(ival_key(&[1, 2, 3]), ival_key(&[3, 2, 1]));
        assert_eq!(abs_key(&[60, 62, 64, 65]), ival_key(&[2, 2, 1]) << 4);
        // octave-invariant, but still key-specific
        assert_eq!(abs_key(&[48, 50, 52, 53]), abs_key(&[72, 74, 76, 77]));
        assert_ne!(abs_key(&[60, 62, 64, 65]), abs_key(&[62, 64, 66, 67]));
        assert_eq!(abs_key(&[67, 67, 67, 67]) & 0xf, 7);
        let mut seen = std::collections::HashSet::new();
        for a in -31..=31i8 {
            for b in -31..=31i8 {
                assert!(seen.insert(ival_key(&[a, b, 5])));
            }
        }
    }

    #[test]
    fn postings_cover_every_position() {
        let notes: Vec<Note> = [60u8, 62, 64, 60, 62, 64, 60]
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
            id: 7,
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
        let idx = NgramIndex::build_intervals(std::slice::from_ref(&line));
        assert_eq!(idx.posting_count(), 4);
        assert_eq!(
            idx.get(ival_key(&[2, 2, -4])),
            &[Posting { line: 7, pos: 0 }, Posting { line: 7, pos: 3 }]
        );
        let abs = NgramIndex::build_absolute(&[line]);
        assert_eq!(abs.get(abs_key(&[60, 62, 64, 60])).len(), 2);
    }
}

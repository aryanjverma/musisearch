//! Interval and rhythm features (DESIGN §2 Features).

use crate::config::{IVAL_CLAMP, MIN_IOI, RHYTHM_CLAMP};
use crate::model::Note;

/// `ival[i] = p[i+1] - p[i]`, clamped to ±31.
pub fn intervals(notes: &[Note]) -> Vec<i8> {
    pitch_intervals(&notes.iter().map(|n| n.pitch).collect::<Vec<_>>())
}

pub fn pitch_intervals(pitches: &[u8]) -> Vec<i8> {
    pitches
        .windows(2)
        .map(|w| (w[1] as i32 - w[0] as i32).clamp(-IVAL_CLAMP, IVAL_CLAMP) as i8)
        .collect()
}

/// Inter-onset intervals; the last note uses its own duration.
pub fn iois(notes: &[Note]) -> Vec<f64> {
    (0..notes.len())
        .map(|i| match notes.get(i + 1) {
            Some(next) => next.onset - notes[i].onset,
            None => notes[i].dur,
        })
        .collect()
}

/// `rhythm[i] = clamp(round(2*log2(ioi[i]/ioi[i-1])), -4, 4)`, `rhythm[0] = 0`.
pub fn rhythm_from_iois(iois: &[f64]) -> Vec<i8> {
    (0..iois.len())
        .map(|i| {
            if i == 0 {
                return 0;
            }
            let a = iois[i - 1].max(MIN_IOI);
            let b = iois[i].max(MIN_IOI);
            (2.0 * (b / a).log2())
                .round()
                .clamp(-(RHYTHM_CLAMP as f64), RHYTHM_CLAMP as f64) as i8
        })
        .collect()
}

pub fn rhythm_buckets(notes: &[Note]) -> Vec<i8> {
    rhythm_from_iois(&iois(notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(pitch: u8, onset: f64, dur: f64) -> Note {
        Note {
            pitch,
            onset,
            dur,
            measure: 1,
            beat: onset,
        }
    }

    #[test]
    fn intervals_clamp() {
        let ns = [
            n(60, 0.0, 1.0),
            n(62, 1.0, 1.0),
            n(100, 2.0, 1.0),
            n(20, 3.0, 1.0),
        ];
        assert_eq!(intervals(&ns), vec![2, 31, -31]);
    }

    #[test]
    fn rhythm_is_tempo_invariant() {
        let a = [
            n(60, 0.0, 1.0),
            n(60, 1.0, 0.5),
            n(60, 1.5, 0.5),
            n(60, 2.0, 2.0),
            n(60, 4.0, 1.0),
        ];
        let b: Vec<Note> = a
            .iter()
            .map(|x| n(x.pitch, x.onset * 3.0, x.dur * 3.0))
            .collect();
        assert_eq!(rhythm_buckets(&a), vec![0, -2, 0, 4, -2]);
        assert_eq!(rhythm_buckets(&a), rhythm_buckets(&b));
        // dotted ratio 1.5 -> round(2*0.585)=1
        assert_eq!(rhythm_from_iois(&[1.0, 1.5, 0.5]), vec![0, 1, -3]);
        // extreme ratios are clamped
        assert_eq!(rhythm_from_iois(&[0.125, 8.0]), vec![0, 4]);
    }
}

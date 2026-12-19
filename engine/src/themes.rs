//! Theme (repeated passage) detection (DESIGN §3 Themes).

use crate::config::{
    MAX_THEMES, THEME_GRAM, THEME_MERGE_OVERLAP, THEME_MIN_DISTINCT, THEME_MIN_NOTES,
};
use crate::model::{Line, LineKind, Theme};
use rustc_hash::FxHashMap;

#[derive(Clone, Copy, Debug)]
struct Occ {
    li: usize,
    s: usize,
    e: usize, // inclusive note index
}

fn gram_hash(g: &[i8]) -> u64 {
    g.iter()
        .fold(0u64, |h, &v| (h << 6) | (v as i64 + 32) as u64)
}

fn interval_ok(g: &[i8]) -> bool {
    if g.iter().all(|&v| v == 0) {
        return false;
    }
    let mut distinct = [0i8; THEME_GRAM];
    let mut n = 0usize;
    for &v in g {
        if !distinct[..n].contains(&v) {
            if n < distinct.len() {
                distinct[n] = v;
            }
            n += 1;
            if n >= THEME_MIN_DISTINCT {
                return true;
            }
        }
    }
    false
}

struct Ctx<'a> {
    lines: &'a [&'a Line],
}

impl Ctx<'_> {
    fn t0(&self, o: &Occ) -> f64 {
        self.lines[o.li].notes[o.s].onset
    }
    fn t_last(&self, o: &Occ) -> f64 {
        self.lines[o.li].notes[o.e].onset
    }
    fn t_end(&self, o: &Occ) -> f64 {
        let n = &self.lines[o.li].notes[o.e];
        n.onset + n.dur.max(1e-3)
    }
    /// Occurrences (sorted by start time) are pairwise disjoint in time.
    fn disjoint(&self, occ: &[Occ]) -> bool {
        occ.windows(2).all(|w| self.t_last(&w[0]) < self.t0(&w[1]))
    }
    fn overlap_frac(&self, a: &Occ, b: &Occ) -> f64 {
        let (a0, a1, b0, b1) = (self.t0(a), self.t_end(a), self.t0(b), self.t_end(b));
        let ov = (a1.min(b1) - a0.max(b0)).max(0.0);
        let len = (a1 - a0).min(b1 - b0).max(1e-9);
        ov / len
    }
    fn ival(&self, li: usize, i: usize) -> Option<i8> {
        self.lines[li].ivals.get(i).copied()
    }
}

/// Detect themes over the given lines of one song (skyline and voice lines are used; others ignored).
/// Theme ids are 1-based within the song; occurrences refer to global line ids.
pub fn detect_themes(lines: &[&Line]) -> Vec<Theme> {
    let lines: Vec<&Line> = lines
        .iter()
        .copied()
        .filter(|l| matches!(l.kind, LineKind::Skyline | LineKind::Voice))
        .collect();
    let ctx = Ctx { lines: &lines };

    // 1. hash every interval 6-gram
    let mut grams: FxHashMap<u64, Vec<Occ>> = FxHashMap::default();
    for (li, l) in lines.iter().enumerate() {
        for (s, g) in l.ivals.windows(THEME_GRAM).enumerate() {
            if interval_ok(g) {
                grams.entry(gram_hash(g)).or_default().push(Occ {
                    li,
                    s,
                    e: s + THEME_GRAM,
                });
            }
        }
    }

    // 2. seeds: greedy set of time-disjoint occurrences, need >= 2
    let mut seeds: Vec<Vec<Occ>> = grams
        .into_values()
        .filter_map(|mut occ| {
            if occ.len() < 2 {
                return None;
            }
            occ.sort_by(|a, b| ctx.t0(a).total_cmp(&ctx.t0(b)).then(a.li.cmp(&b.li)));
            let mut picked: Vec<Occ> = Vec::new();
            for o in occ {
                if picked.last().is_none_or(|p| ctx.t_last(p) < ctx.t0(&o)) {
                    picked.push(o);
                }
            }
            (picked.len() >= 2).then_some(picked)
        })
        .collect();
    seeds.sort_by(|a, b| {
        b.len()
            .cmp(&a.len())
            .then((a[0].li, a[0].s).cmp(&(b[0].li, b[0].s)))
    });

    // 3. extend seeds into maximal repeats
    let mut candidates: Vec<Vec<Occ>> = Vec::new();
    for seed in seeds {
        let covered = seed.iter().all(|o| {
            candidates
                .iter()
                .any(|c| c.iter().any(|x| x.li == o.li && x.s <= o.s && o.e <= x.e))
        });
        if covered {
            continue;
        }
        let mut occ = seed;
        // extend right
        while let Some(v) = ctx.ival(occ[0].li, occ[0].e) {
            if !occ.iter().all(|o| ctx.ival(o.li, o.e) == Some(v)) {
                break;
            }
            let next: Vec<Occ> = occ.iter().map(|o| Occ { e: o.e + 1, ..*o }).collect();
            if !ctx.disjoint(&next) {
                break;
            }
            occ = next;
        }
        // extend left
        loop {
            if occ.iter().any(|o| o.s == 0) {
                break;
            }
            let v = ctx.ival(occ[0].li, occ[0].s - 1);
            if !occ.iter().all(|o| ctx.ival(o.li, o.s - 1) == v) {
                break;
            }
            let next: Vec<Occ> = occ.iter().map(|o| Occ { s: o.s - 1, ..*o }).collect();
            if !ctx.disjoint(&next) {
                break;
            }
            occ = next;
        }
        candidates.push(occ);
    }

    // 4. merge overlapping occurrences / redundant themes, 5. rank and keep top N
    candidates.retain(|c| c[0].e - c[0].s + 1 >= THEME_MIN_NOTES);
    candidates.sort_by(|a, b| {
        let sa = a.len() * (a[0].e - a[0].s + 1);
        let sb = b.len() * (b[0].e - b[0].s + 1);
        sb.cmp(&sa).then((a[0].li, a[0].s).cmp(&(b[0].li, b[0].s)))
    });
    let mut accepted: Vec<Vec<Occ>> = Vec::new();
    for mut c in candidates {
        // merge occurrences within the theme that overlap >= 50%
        let mut merged: Vec<Occ> = Vec::new();
        for o in c.drain(..) {
            if !merged
                .iter()
                .any(|m| ctx.overlap_frac(m, &o) >= THEME_MERGE_OVERLAP)
            {
                merged.push(o);
            }
        }
        if merged.len() < 2 {
            continue;
        }
        let redundant = accepted.iter().any(|a| {
            merged.iter().all(|o| {
                a.iter()
                    .any(|x| ctx.overlap_frac(x, o) >= THEME_MERGE_OVERLAP)
            })
        });
        if !redundant {
            accepted.push(merged);
        }
        if accepted.len() >= MAX_THEMES {
            break;
        }
    }
    accepted
        .into_iter()
        .enumerate()
        .map(|(i, occ)| Theme {
            id: i as u32 + 1,
            len: (occ[0].e - occ[0].s + 1) as u32,
            occurrences: occ
                .iter()
                .map(|o| (lines[o.li].id, o.s as u32, o.e as u32))
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features;
    use crate::model::Note;

    fn line(id: u32, kind: LineKind, pitches: &[u8]) -> Line {
        let notes: Vec<Note> = pitches
            .iter()
            .enumerate()
            .map(|(i, &p)| Note {
                pitch: p,
                onset: i as f64,
                dur: 1.0,
                measure: 1 + i as u32 / 4,
                beat: (i % 4) as f64,
            })
            .collect();
        Line {
            id,
            song: 0,
            kind,
            part: None,
            staff: None,
            voice: None,
            track: None,
            is_top: false,
            ivals: features::intervals(&notes),
            rhythm: features::rhythm_buckets(&notes),
            notes,
        }
    }

    #[test]
    fn finds_repeated_phrase() {
        let phrase = [60u8, 62, 64, 65, 67, 65, 64, 62, 60];
        let mut p = phrase.to_vec();
        p.extend([50, 51, 50, 51]);
        p.extend(phrase.iter().map(|x| x + 5)); // transposed repeat counts too
        p.extend([40, 40, 40]);
        let l = line(3, LineKind::Skyline, &p);
        let themes = detect_themes(&[&l]);
        assert!(!themes.is_empty());
        let t = &themes[0];
        assert_eq!(t.id, 1);
        assert_eq!(t.len, 9);
        assert_eq!(t.occurrences, vec![(3, 0, 8), (3, 13, 21)]);
    }

    #[test]
    fn ignores_bass_and_trivial_grams() {
        let p: Vec<u8> = std::iter::repeat_n(60u8, 30).collect();
        assert!(detect_themes(&[&line(0, LineKind::Skyline, &p)]).is_empty());
        let phrase = [60u8, 62, 64, 65, 67, 65, 64, 62];
        let mut p = phrase.to_vec();
        p.extend(phrase);
        assert!(detect_themes(&[&line(0, LineKind::Bass, &p)]).is_empty());
        assert!(!detect_themes(&[&line(0, LineKind::Voice, &p)]).is_empty());
    }

    #[test]
    fn same_passage_on_two_lines_is_not_a_repeat() {
        let p = [60u8, 62, 64, 65, 67, 69, 71, 72, 74];
        let a = line(0, LineKind::Skyline, &p);
        let b = line(1, LineKind::Voice, &p);
        assert!(detect_themes(&[&a, &b]).is_empty());
    }
}

//! Splitting a parsed score into monophonic lines (skyline / bass / voice).

use super::{ParsedScore, PartInfo, RawNote};
use crate::config::MIN_LINE_NOTES;
use crate::features;
use crate::model::{Format, Line, LineKind, Note};
use std::collections::BTreeMap;

fn onset_key(onset: f64) -> i64 {
    (onset * 960.0).round() as i64
}

/// Collapse simultaneous notes, keeping the highest (`top`) or lowest pitch.
fn collapse(notes: &[&RawNote], top: bool) -> Vec<Note> {
    let mut sorted: Vec<&RawNote> = notes.to_vec();
    sorted.sort_by(|a, b| a.onset.total_cmp(&b.onset).then(a.pitch.cmp(&b.pitch)));
    let mut out: Vec<Note> = Vec::with_capacity(sorted.len());
    let mut last_key = i64::MIN;
    for n in sorted {
        let k = onset_key(n.onset);
        let note = Note {
            pitch: n.pitch,
            onset: n.onset,
            dur: n.dur,
            measure: n.measure,
            beat: n.beat,
        };
        if k == last_key {
            let prev = out.last_mut().expect("non-empty");
            if (top && n.pitch > prev.pitch) || (!top && n.pitch < prev.pitch) {
                *prev = note;
            }
        } else {
            out.push(note);
            last_key = k;
        }
    }
    out
}

fn make_line(
    kind: LineKind,
    part: Option<String>,
    staff: Option<u8>,
    voice: Option<String>,
    track: Option<u16>,
    notes: Vec<Note>,
) -> Line {
    let ivals = features::intervals(&notes);
    let rhythm = features::rhythm_buckets(&notes);
    Line {
        id: 0,
        song: 0,
        kind,
        part,
        staff,
        voice,
        track,
        is_top: false,
        notes,
        ivals,
        rhythm,
    }
}

fn kind_rank(k: LineKind) -> u8 {
    match k {
        LineKind::Skyline => 0,
        LineKind::Voice => 1,
        LineKind::Bass => 2,
    }
}

/// Part-name words that mark the melody in an ensemble score.
const MELODY_WORDS: &[&str] = &[
    "melody", "melodie", "melodia", "lead", "solo", "voice", "vocal", "vocals", "vox", "soprano",
    "sopran", "singer", "canto", "chant",
];
/// Part-name words that mark accompaniment (never picked as the melody by name or pitch).
const ACCOMP_WORDS: &[&str] = &[
    "bass",
    "accomp",
    "accompaniment",
    "rhythm",
    "chord",
    "chords",
    "pad",
    "harmony",
    "backing",
    "left",
    "lh",
    "drum",
    "drums",
    "percussion",
    "timpani",
];

fn name_words(p: &PartInfo) -> Vec<String> {
    [p.name.as_deref(), p.instrument.as_deref()]
        .into_iter()
        .flatten()
        .flat_map(|s| {
            s.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Pick the part that most likely carries the melody of a multi-part score:
/// a part named like a melody/voice, else the part with the most lyrics, else the
/// highest-pitched part among those that play a substantial share of the notes.
/// `stats` holds (part, note count, mean pitch) for parts with enough notes.
fn melody_part(score: &ParsedScore, stats: &[(u16, usize, f64)]) -> Option<u16> {
    let info = |p: u16| score.parts.get(p as usize);
    let words = |p: u16| info(p).map(name_words).unwrap_or_default();
    let is_accomp = |p: u16| words(p).iter().any(|w| ACCOMP_WORDS.contains(&w.as_str()));
    if let Some(&(p, ..)) = stats.iter().find(|&&(p, ..)| {
        !is_accomp(p) && words(p).iter().any(|w| MELODY_WORDS.contains(&w.as_str()))
    }) {
        return Some(p);
    }
    let lyric = |p: u16| info(p).map_or(0, |i| i.lyric_notes as usize);
    if let Some(&(p, n, _)) = stats.iter().max_by_key(|&&(p, ..)| lyric(p))
        && lyric(p) >= 8
        && lyric(p) * 4 >= n
    {
        return Some(p);
    }
    let max_n = stats.iter().map(|s| s.1).max()?;
    let big: Vec<&(u16, usize, f64)> = stats.iter().filter(|s| s.1 * 10 >= max_n * 3).collect();
    let pool: Vec<&&(u16, usize, f64)> = big.iter().filter(|s| !is_accomp(s.0)).collect();
    let pool = if pool.is_empty() {
        big.iter().collect()
    } else {
        pool
    };
    pool.into_iter()
        .max_by(|a, b| a.2.total_cmp(&b.2).then(b.0.cmp(&a.0)))
        .map(|s| s.0)
}

/// Split a score into monophonic lines. `id` and `song` are left as 0 for the caller to assign.
///
/// Per (part, staff): a skyline (highest note) and a bass line (lowest note); per multi-staff
/// part: a cross-staff skyline; per (part, voice): a voice line. Multi-part MusicXML scores also
/// get a skyline across all parts; their top line is the melody part (see [`melody_part`]) and,
/// from three parts up, bass lines are kept only for multi-staff (keyboard) parts.
pub fn split_lines(score: &ParsedScore) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let part_name = |p: u16| score.parts.get(p as usize).and_then(|pi| pi.name.clone());
    let part_track = |p: u16| score.parts.get(p as usize).and_then(|pi| pi.track);

    // Parts with enough notes to make a line: (part, notes, mean pitch).
    let mut per_part: BTreeMap<u16, (usize, f64)> = BTreeMap::new();
    for n in &score.notes {
        let e = per_part.entry(n.part).or_default();
        e.0 += 1;
        e.1 += n.pitch as f64;
    }
    let active: Vec<(u16, usize, f64)> = per_part
        .into_iter()
        .filter(|(_, (n, _))| *n >= MIN_LINE_NOTES)
        .map(|(p, (n, sum))| (p, n, sum / n as f64))
        .collect();
    let ensemble = score.format == Format::Musicxml && active.len() >= 2;
    let melody = if ensemble {
        melody_part(score, &active)
    } else {
        None
    };

    // Skyline + bass per (part, staff) — for MIDI the part is the track.
    let mut by_staff: BTreeMap<(u16, u8), Vec<&RawNote>> = BTreeMap::new();
    for n in &score.notes {
        by_staff
            .entry((n.part, n.staff.unwrap_or(0)))
            .or_default()
            .push(n);
    }
    let mut top_candidate: Option<(usize, f64)> = None; // MIDI: (line index, mean pitch)
    let staves_of = |part: u16| by_staff.keys().filter(|(p, _)| *p == part).count();
    let first_staff = |part: u16| by_staff.keys().find(|(p, _)| *p == part).map(|k| k.1);
    for (&(part, staff), ns) in &by_staff {
        let staff_opt = (score.format == Format::Musicxml).then_some(staff);
        let sky = collapse(ns, true);
        let bass = collapse(ns, false);
        let sky_line = make_line(
            LineKind::Skyline,
            part_name(part),
            staff_opt,
            None,
            part_track(part),
            sky,
        );
        match score.format {
            Format::Musicxml => {
                let is_top = match melody {
                    Some(m) => part == m && Some(staff) == first_staff(m),
                    None => part == 0 && staff == 1,
                };
                if is_top {
                    let mut l = sky_line;
                    l.is_top = true;
                    lines.push(l);
                } else {
                    lines.push(sky_line);
                }
            }
            Format::Midi => {
                let mean = ns.iter().map(|n| n.pitch as f64).sum::<f64>() / ns.len().max(1) as f64;
                if top_candidate.is_none_or(|(_, m)| mean > m) {
                    top_candidate = Some((lines.len(), mean));
                }
                lines.push(sky_line);
            }
        }
        if !(ensemble && active.len() >= 3 && staves_of(part) < 2) {
            lines.push(make_line(
                LineKind::Bass,
                part_name(part),
                staff_opt,
                None,
                part_track(part),
                bass,
            ));
        }
    }
    if let Some((i, _)) = top_candidate {
        lines[i].is_top = true;
    }

    // Skyline across the whole ensemble (melodies handed between instruments).
    if ensemble {
        let all: Vec<&RawNote> = score.notes.iter().collect();
        lines.push(make_line(
            LineKind::Skyline,
            None,
            None,
            None,
            None,
            collapse(&all, true),
        ));
    }

    // Cross-staff skyline per multi-staff MusicXML part (melodies that move between hands).
    if score.format == Format::Musicxml {
        let mut by_part: BTreeMap<u16, Vec<&RawNote>> = BTreeMap::new();
        for n in &score.notes {
            by_part.entry(n.part).or_default().push(n);
        }
        for (part, ns) in by_part {
            let staffs = by_staff.keys().filter(|(p, _)| *p == part).count();
            if staffs > 1 {
                lines.push(make_line(
                    LineKind::Skyline,
                    part_name(part),
                    None,
                    None,
                    None,
                    collapse(&ns, true),
                ));
            }
        }
    }

    // One line per (part, voice) for MusicXML.
    if score.format == Format::Musicxml {
        let mut by_voice: BTreeMap<(u16, String), Vec<&RawNote>> = BTreeMap::new();
        for n in &score.notes {
            if let Some(v) = &n.voice {
                by_voice.entry((n.part, v.clone())).or_default().push(n);
            }
        }
        for ((part, voice), ns) in by_voice {
            let staffs: Vec<u8> = ns.iter().filter_map(|n| n.staff).collect();
            let staff = staffs
                .first()
                .copied()
                .filter(|s| staffs.iter().all(|x| x == s));
            lines.push(make_line(
                LineKind::Voice,
                part_name(part),
                staff,
                Some(voice),
                None,
                collapse(&ns, true),
            ));
        }
    }

    // Drop short lines, then merge identical (pitch, onset) sequences; skyline wins over voice over bass.
    lines.retain(|l| l.notes.len() >= MIN_LINE_NOTES);
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by_key(|&i| (kind_rank(lines[i].kind), i));
    let mut kept: Vec<Line> = Vec::new();
    let mut taken = vec![false; lines.len()];
    for &i in &order {
        if taken[i] {
            continue;
        }
        taken[i] = true;
        let mut line = lines[i].clone();
        for &j in &order {
            if !taken[j] && same_notes(&lines[i].notes, &lines[j].notes) {
                taken[j] = true;
                line.is_top |= lines[j].is_top;
            }
        }
        kept.push(line);
    }
    // Stable, readable order: top line first, then by original position.
    kept.sort_by_key(|l| !l.is_top);
    kept
}

fn same_notes(a: &[Note], b: &[Note]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.pitch == y.pitch && onset_key(x.onset) == onset_key(y.onset))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rn(pitch: u8, onset: f64, part: u16, staff: u8, voice: &str) -> RawNote {
        RawNote {
            pitch,
            onset,
            dur: 1.0,
            measure: 1 + (onset / 4.0) as u32,
            beat: onset % 4.0,
            part,
            staff: Some(staff),
            voice: Some(voice.into()),
        }
    }

    fn score(notes: Vec<RawNote>, format: Format) -> ParsedScore {
        ParsedScore {
            format,
            title: None,
            composer: None,
            parts: vec![PartInfo {
                name: Some("P1".into()),
                ..Default::default()
            }],
            notes,
            key: None,
            time_sig: None,
            tempo: None,
            measure_count: 2,
            measure_labels: vec!["1".into(), "2".into()],
        }
    }

    #[test]
    fn skyline_bass_voice_and_dedup() {
        // Staff 1: melody voice 1 over chord tones in voice 2.
        let mut notes = vec![];
        for (i, (hi, lo)) in [(72, 60), (74, 62), (76, 64), (77, 65), (79, 67)]
            .iter()
            .enumerate()
        {
            notes.push(rn(*hi, i as f64, 0, 1, "1"));
            notes.push(rn(*lo, i as f64, 0, 1, "2"));
        }
        let lines = split_lines(&score(notes, Format::Musicxml));
        // skyline == voice 1 and bass == voice 2 are merged.
        assert_eq!(
            lines.len(),
            2,
            "{:?}",
            lines.iter().map(|l| l.kind).collect::<Vec<_>>()
        );
        let sky = &lines[0];
        assert_eq!(sky.kind, LineKind::Skyline);
        assert!(sky.is_top);
        assert_eq!(
            sky.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(),
            vec![72, 74, 76, 77, 79]
        );
        assert_eq!(sky.ivals, vec![2, 2, 1, 2]);
        let bass = &lines[1];
        assert_eq!(bass.kind, LineKind::Voice); // voice 2 wins over the identical bass
        assert_eq!(bass.notes[0].pitch, 60);
    }

    #[test]
    fn voice_lines_survive_when_distinct_and_short_lines_dropped() {
        let mut notes = vec![];
        for i in 0..6 {
            notes.push(rn(70 + i, i as f64, 0, 1, "1"));
        }
        // voice 2 enters later with a different rhythm and crosses above voice 1.
        for i in 0..5 {
            notes.push(rn(80 - i, 0.5 + i as f64, 0, 1, "2"));
        }
        notes.push(rn(40, 0.0, 0, 2, "5")); // 1-note staff 2: dropped
        let lines = split_lines(&score(notes, Format::Musicxml));
        let kinds: Vec<LineKind> = lines.iter().map(|l| l.kind).collect();
        assert!(kinds.contains(&LineKind::Skyline));
        assert_eq!(kinds.iter().filter(|k| **k == LineKind::Voice).count(), 2);
        assert!(lines.iter().all(|l| l.notes.len() >= 4));
    }

    #[test]
    fn midi_top_is_highest_track() {
        let mut notes = vec![];
        for i in 0..5 {
            notes.push(RawNote {
                pitch: 48 + i,
                onset: i as f64,
                dur: 1.0,
                measure: 1,
                beat: i as f64,
                part: 0,
                staff: None,
                voice: None,
            });
            notes.push(RawNote {
                pitch: 72 + i,
                onset: i as f64,
                dur: 1.0,
                measure: 1,
                beat: i as f64,
                part: 1,
                staff: None,
                voice: None,
            });
        }
        let mut s = score(notes, Format::Midi);
        s.parts = vec![
            PartInfo {
                name: Some("Bass".into()),
                track: Some(1),
                ..Default::default()
            },
            PartInfo {
                name: Some("Melody".into()),
                track: Some(2),
                ..Default::default()
            },
        ];
        let lines = split_lines(&s);
        let top: Vec<&Line> = lines.iter().filter(|l| l.is_top).collect();
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].track, Some(2));
        assert_eq!(top[0].part.as_deref(), Some("Melody"));
    }

    fn ensemble(parts: &[(&str, u32)], notes: Vec<RawNote>) -> ParsedScore {
        let mut s = score(notes, Format::Musicxml);
        s.parts = parts
            .iter()
            .map(|&(n, lyrics)| PartInfo {
                name: Some(n.into()),
                staves: 1,
                lyric_notes: lyrics,
                ..Default::default()
            })
            .collect();
        s
    }

    /// Part `part` plays `pitches` one per beat on staff 1.
    fn run(part: u16, pitches: &[u8]) -> Vec<RawNote> {
        pitches
            .iter()
            .enumerate()
            .map(|(i, &p)| rn(p, i as f64, part, 1, "1"))
            .collect()
    }

    fn top_part(lines: &[Line]) -> Option<String> {
        let tops: Vec<&Line> = lines.iter().filter(|l| l.is_top).collect();
        assert_eq!(tops.len(), 1);
        tops[0].part.clone()
    }

    #[test]
    fn ensemble_melody_part_by_name_then_lyrics_then_pitch() {
        let flute = [84, 86, 88, 89, 91, 89];
        let tune = [60, 62, 64, 65, 67, 65, 64, 62, 60, 62];
        let bass = [36, 38, 40, 41, 43, 41];

        // A part named like a melody wins even when another part is higher.
        let notes = [run(0, &flute), run(1, &tune), run(2, &bass)].concat();
        let s = ensemble(
            &[("Flute", 0), ("Lead Vocal", 0), ("Bass", 0)],
            notes.clone(),
        );
        assert_eq!(top_part(&split_lines(&s)).as_deref(), Some("Lead Vocal"));

        // Lyrics come next.
        let s = ensemble(&[("Flute", 0), ("Tenor", 10), ("Bass", 0)], notes.clone());
        assert_eq!(top_part(&split_lines(&s)).as_deref(), Some("Tenor"));

        // Otherwise the highest busy part.
        let s = ensemble(&[("Flute", 0), ("Clarinet", 0), ("Bass", 0)], notes);
        let lines = split_lines(&s);
        assert_eq!(top_part(&lines).as_deref(), Some("Flute"));

        // 3+ single-staff parts: no per-part bass lines, plus one skyline across all parts.
        assert!(lines.iter().all(|l| l.kind != LineKind::Bass));
        assert!(
            lines
                .iter()
                .any(|l| l.kind == LineKind::Skyline && l.part.is_none() && l.staff.is_none())
        );
    }

    #[test]
    fn accompaniment_is_not_the_melody_even_if_high() {
        // A busy high "Chords" part loses to a quieter real melody.
        let notes = [
            run(0, &[90, 91, 92, 93, 94, 95, 96, 97, 98, 99]),
            run(1, &[60, 62, 64, 65, 67, 65, 64, 62]),
        ]
        .concat();
        let s = ensemble(&[("Chords", 0), ("Violin", 0)], notes);
        assert_eq!(top_part(&split_lines(&s)).as_deref(), Some("Violin"));
    }
}

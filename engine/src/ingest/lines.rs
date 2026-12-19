//! Splitting a parsed score into monophonic lines (skyline / bass / voice).

use super::{ParsedScore, RawNote};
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

/// Split a score into monophonic lines. `id` and `song` are left as 0 for the caller to assign.
pub fn split_lines(score: &ParsedScore) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let part_name = |p: u16| score.parts.get(p as usize).and_then(|pi| pi.name.clone());
    let part_track = |p: u16| score.parts.get(p as usize).and_then(|pi| pi.track);

    // Skyline + bass per (part, staff) — for MIDI the part is the track.
    let mut by_staff: BTreeMap<(u16, u8), Vec<&RawNote>> = BTreeMap::new();
    for n in &score.notes {
        by_staff
            .entry((n.part, n.staff.unwrap_or(0)))
            .or_default()
            .push(n);
    }
    let mut top_candidate: Option<(usize, f64)> = None; // MIDI: (line index, mean pitch)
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
                if part == 0 && staff == 1 {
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
        lines.push(make_line(
            LineKind::Bass,
            part_name(part),
            staff_opt,
            None,
            part_track(part),
            bass,
        ));
    }
    if let Some((i, _)) = top_candidate {
        lines[i].is_top = true;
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
    use crate::ingest::PartInfo;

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
                track: None,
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
            },
            PartInfo {
                name: Some("Melody".into()),
                track: Some(2),
            },
        ];
        let lines = split_lines(&s);
        let top: Vec<&Line> = lines.iter().filter(|l| l.is_top).collect();
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].track, Some(2));
        assert_eq!(top[0].part.as_deref(), Some("Melody"));
    }
}

//! Standard MIDI file parsing via midly.

use super::{IngestError, ParsedScore, PartInfo, RawNote};
use crate::model::{Format, KeyMode, KeySig, TimeSig};
use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;

/// Measure grid derived from time-signature events.
struct MeasureMap {
    /// (start quarter, first measure ordinal at that start, measure length in quarters)
    segments: Vec<(f64, u32, f64)>,
}

impl MeasureMap {
    fn new(mut sigs: Vec<(f64, u32, u32)>) -> MeasureMap {
        sigs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut segments: Vec<(f64, u32, f64)> = Vec::new();
        if sigs.first().is_none_or(|s| s.0 > 0.0) {
            segments.push((0.0, 1, 4.0));
        }
        for (q, num, den) in sigs {
            let len = (num.max(1) as f64 * 4.0 / den.max(1) as f64).max(1e-6);
            match segments.last() {
                Some(&(sq, sm, sl)) => {
                    // Time signatures take effect at the next barline at or after q.
                    let bars = ((q - sq) / sl - 1e-9).ceil().max(0.0);
                    let start = sq + bars * sl;
                    let m = sm + bars as u32;
                    if (start - sq).abs() < 1e-9 {
                        segments.pop();
                    }
                    segments.push((start, m, len));
                }
                None => segments.push((q.max(0.0), 1, len)),
            }
        }
        MeasureMap { segments }
    }

    /// (1-based measure, beat in quarters) for a time in quarters.
    fn locate(&self, q: f64) -> (u32, f64) {
        let seg = self
            .segments
            .iter()
            .rev()
            .find(|s| s.0 <= q + 1e-9)
            .unwrap_or(&self.segments[0]);
        let rel = (q - seg.0).max(0.0);
        let bars = (rel / seg.2 + 1e-9).floor();
        let beat = (rel - bars * seg.2).max(0.0);
        (seg.1 + bars as u32, if beat < 1e-9 { 0.0 } else { beat })
    }
}

/// (track, channel-or-0) -> notes as (pitch, start tick, end tick).
type Groups = BTreeMap<(u16, u8), Vec<(u8, u64, u64)>>;

const GRID: f64 = 1.0 / 24.0;

fn quantize(q: f64) -> f64 {
    (q / GRID).round() * GRID
}

/// Parse a Standard MIDI File.
pub fn parse_midi(bytes: &[u8]) -> Result<ParsedScore, IngestError> {
    let smf = Smf::parse(bytes).map_err(|e| IngestError::Midi(e.to_string()))?;
    let tpq = match smf.header.timing {
        Timing::Metrical(t) => t.as_int().max(1) as f64,
        Timing::Timecode(..) => {
            return Err(IngestError::Unsupported("SMPTE timecode MIDI".into()));
        }
    };
    let split_by_channel =
        matches!(smf.header.format, midly::Format::SingleTrack) || smf.tracks.len() == 1;

    let mut tempo: Option<f32> = None;
    let mut key: Option<(u64, KeySig)> = None;
    let mut sigs: Vec<(f64, u32, u32)> = Vec::new();
    // group key (track, channel-or-0) -> (name, notes (pitch, start_tick, end_tick))
    let mut groups: Groups = BTreeMap::new();
    let mut track_names: FxHashMap<u16, String> = FxHashMap::default();
    let mut first_tempo_tick = u64::MAX;

    for (ti, track) in smf.tracks.iter().enumerate() {
        let ti = ti as u16;
        let mut tick: u64 = 0;
        let mut open: FxHashMap<(u8, u8), Vec<u64>> = FxHashMap::default();
        let close = |groups: &mut Groups, ch: u8, k: u8, start: u64, end: u64| {
            let g = (ti, if split_by_channel { ch } else { 0 });
            groups
                .entry(g)
                .or_default()
                .push((k, start, end.max(start + 1)));
        };
        for ev in track {
            tick += ev.delta.as_int() as u64;
            match ev.kind {
                TrackEventKind::Midi { channel, message } => {
                    let ch = channel.as_int();
                    if ch == 9 {
                        continue;
                    }
                    match message {
                        MidiMessage::NoteOn { key: k, vel } if vel.as_int() > 0 => {
                            open.entry((ch, k.as_int())).or_default().push(tick);
                        }
                        MidiMessage::NoteOn { key: k, .. }
                        | MidiMessage::NoteOff { key: k, .. } => {
                            if let Some(starts) = open.get_mut(&(ch, k.as_int()))
                                && !starts.is_empty()
                            {
                                let s = starts.remove(0);
                                close(&mut groups, ch, k.as_int(), s, tick);
                            }
                        }
                        _ => {}
                    }
                }
                TrackEventKind::Meta(m) => match m {
                    MetaMessage::Tempo(us) => {
                        if tick < first_tempo_tick && us.as_int() > 0 {
                            first_tempo_tick = tick;
                            tempo = Some((60_000_000.0 / us.as_int() as f64) as f32);
                        }
                    }
                    MetaMessage::TimeSignature(n, d, _, _) => {
                        sigs.push((tick as f64 / tpq, n as u32, 1u32 << d.min(6)));
                    }
                    MetaMessage::KeySignature(sf, minor) => {
                        if key.is_none_or(|(t, _)| tick < t) {
                            let mode = Some(if minor {
                                KeyMode::Minor
                            } else {
                                KeyMode::Major
                            });
                            key = Some((tick, KeySig { fifths: sf, mode }));
                        }
                    }
                    MetaMessage::TrackName(n) => {
                        let s = String::from_utf8_lossy(n).trim().to_string();
                        if !s.is_empty() {
                            track_names.entry(ti).or_insert(s);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        // Close dangling notes at the end of the track.
        for ((ch, k), starts) in open {
            for s in starts {
                close(&mut groups, ch, k, s, tick);
            }
        }
    }

    let time_sig = {
        let mut s = sigs.clone();
        s.sort_by(|a, b| a.0.total_cmp(&b.0));
        s.first().map(|&(_, b, bt)| TimeSig {
            beats: b,
            beat_type: bt,
        })
    };
    let mm = MeasureMap::new(sigs);
    let mut parts = Vec::new();
    let mut notes = Vec::new();
    let mut last_q: f64 = 0.0;
    for ((ti, ch), mut ns) in groups {
        if ns.is_empty() {
            continue;
        }
        ns.sort();
        let part = parts.len() as u16;
        let name = track_names.get(&ti).cloned();
        let track = if split_by_channel { ch as u16 } else { ti };
        parts.push(PartInfo {
            name,
            track: Some(track),
            staves: 1,
            notes: ns.len() as u32,
            ..Default::default()
        });
        for (pitch, s, e) in ns {
            // Snap to a 1/24-quarter grid to absorb humanized timing.
            let onset = quantize(s as f64 / tpq);
            let dur = quantize((e - s) as f64 / tpq).max(GRID);
            last_q = last_q.max(onset + dur);
            let (measure, beat) = mm.locate(onset);
            notes.push(RawNote {
                pitch,
                onset,
                dur,
                measure,
                beat,
                part,
                staff: None,
                voice: None,
            });
        }
    }
    if notes.is_empty() {
        return Err(IngestError::Midi("no notes".into()));
    }
    notes.sort_by(|a, b| a.onset.total_cmp(&b.onset).then(a.pitch.cmp(&b.pitch)));
    let last_measure = notes.iter().map(|n| n.measure).max().unwrap_or(1);
    let (end_measure, end_beat) = mm.locate(last_q);
    let measure_count = last_measure.max(if end_beat > 0.0 {
        end_measure
    } else {
        end_measure.saturating_sub(1)
    });
    Ok(ParsedScore {
        format: Format::Midi,
        title: None,
        composer: None,
        parts,
        notes,
        key: key.map(|k| k.1),
        time_sig,
        tempo,
        measure_count,
        measure_labels: (1..=measure_count).map(|m| m.to_string()).collect(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use midly::num::{u4, u7, u15, u24, u28};
    use midly::{Header, TrackEvent};

    /// (track name, channel, [(pitch, start tick, end tick)])
    pub(crate) type TestTrack<'a> = (&'a str, u8, Vec<(u8, u32, u32)>);

    /// Build a format-1 MIDI file from (track name, channel, [(pitch, start_tick, end_tick)]).
    pub(crate) fn build_midi(
        tpq: u16,
        tracks: &[TestTrack],
        tempo_us: Option<u32>,
        ts: Option<(u8, u8)>,
    ) -> Vec<u8> {
        let mut out_tracks: Vec<Vec<TrackEvent<'static>>> = Vec::new();
        let mut conductor = Vec::new();
        if let Some(us) = tempo_us {
            conductor.push(TrackEvent {
                delta: u28::new(0),
                kind: TrackEventKind::Meta(MetaMessage::Tempo(u24::new(us))),
            });
        }
        if let Some((n, d)) = ts {
            conductor.push(TrackEvent {
                delta: u28::new(0),
                kind: TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, 24, 8)),
            });
        }
        conductor.push(TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        });
        out_tracks.push(conductor);
        for (name, ch, notes) in tracks {
            let name: &'static [u8] = Box::leak(name.as_bytes().to_vec().into_boxed_slice());
            let mut evs: Vec<(u32, bool, u8)> = Vec::new();
            for &(p, s, e) in notes {
                evs.push((s, true, p));
                evs.push((e, false, p));
            }
            evs.sort_by_key(|&(t, on, _)| (t, on));
            let mut t = Vec::new();
            t.push(TrackEvent {
                delta: u28::new(0),
                kind: TrackEventKind::Meta(MetaMessage::TrackName(name)),
            });
            let mut last = 0;
            for (tick, on, p) in evs {
                let message = if on {
                    MidiMessage::NoteOn {
                        key: u7::new(p),
                        vel: u7::new(80),
                    }
                } else {
                    MidiMessage::NoteOff {
                        key: u7::new(p),
                        vel: u7::new(0),
                    }
                };
                t.push(TrackEvent {
                    delta: u28::new(tick - last),
                    kind: TrackEventKind::Midi {
                        channel: u4::new(*ch),
                        message,
                    },
                });
                last = tick;
            }
            t.push(TrackEvent {
                delta: u28::new(0),
                kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
            });
            out_tracks.push(t);
        }
        let smf = Smf {
            header: Header::new(midly::Format::Parallel, Timing::Metrical(u15::new(tpq))),
            tracks: out_tracks,
        };
        let mut buf = Vec::new();
        smf.write_std(&mut buf).unwrap();
        buf
    }

    #[test]
    fn parses_tracks_measures_tempo_and_skips_drums() {
        let bytes = build_midi(
            480,
            &[
                (
                    "Melody",
                    0,
                    vec![
                        (60, 0, 480),
                        (62, 480, 960),
                        (64, 960, 1920),
                        (65, 1440, 1900),
                        (67, 1920, 2400),
                    ],
                ),
                ("Drums", 9, vec![(36, 0, 100)]),
            ],
            Some(500_000),
            Some((3, 2)),
        );
        let s = parse_midi(&bytes).unwrap();
        assert_eq!(s.tempo, Some(120.0));
        assert_eq!(
            s.time_sig,
            Some(TimeSig {
                beats: 3,
                beat_type: 4
            })
        );
        assert_eq!(s.parts.len(), 1);
        assert_eq!(s.parts[0].name.as_deref(), Some("Melody"));
        let got: Vec<(u8, f64, f64, u32, f64)> = s
            .notes
            .iter()
            .map(|n| {
                (
                    n.pitch,
                    n.onset,
                    (n.dur * 24.0).round() / 24.0,
                    n.measure,
                    n.beat,
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (60, 0.0, 1.0, 1, 0.0),
                (62, 1.0, 1.0, 1, 1.0),
                (64, 2.0, 2.0, 1, 2.0),
                (65, 3.0, 23.0 / 24.0, 2, 0.0), // 460 ticks snapped to the 1/24 grid
                (67, 4.0, 1.0, 2, 1.0),
            ]
        );
        assert_eq!(s.measure_count, 2);
        assert_eq!(s.key, None);
    }

    #[test]
    fn missing_tempo_and_timesig_default() {
        let bytes = build_midi(
            96,
            &[("", 0, vec![(60, 0, 96), (60, 96, 192), (60, 384, 480)])],
            None,
            None,
        );
        let s = parse_midi(&bytes).unwrap();
        assert_eq!(s.tempo, None);
        assert_eq!(s.time_sig, None);
        assert_eq!(s.notes[2].measure, 2); // default 4/4
        assert_eq!(s.parts[0].name, None);
    }

    #[test]
    fn measure_map_handles_changes() {
        let mm = MeasureMap::new(vec![(0.0, 4, 4), (8.0, 3, 4)]);
        assert_eq!(mm.locate(7.0), (2, 3.0));
        assert_eq!(mm.locate(8.0), (3, 0.0));
        assert_eq!(mm.locate(11.5), (4, 0.5));
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_midi(b"MThd garbage").is_err());
    }
}

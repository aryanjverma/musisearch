//! Streaming MusicXML (score-partwise) parser built on quick-xml.

use super::{IngestError, ParsedScore, PartInfo, RawNote};
use crate::model::{Format, KeyMode, KeySig, TimeSig};
use quick_xml::events::{BytesStart, Event};
use rustc_hash::FxHashMap;
use std::borrow::Cow;

#[derive(Default)]
struct NoteBuilder {
    chord: bool,
    grace: bool,
    cue: bool,
    rest: bool,
    step: Option<char>,
    alter: f64,
    octave: Option<i32>,
    duration: f64,
    tie_start: bool,
    tie_stop: bool,
    voice: Option<String>,
    staff: Option<u8>,
    lyric: bool,
}

/// Metadata extracted from a MusicXML `<part-list>` and part `<attributes><staves>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScorePartInfo {
    pub id: String,
    pub part_name: Option<String>,
    pub part_abbreviation: Option<String>,
    pub instrument_names: Vec<String>,
    /// 1-based MIDI program numbers from `<midi-instrument><midi-program>`.
    pub midi_programs: Vec<u16>,
    /// 1-based MIDI channel numbers from `<midi-instrument><midi-channel>` (10 = percussion).
    pub midi_channels: Vec<u16>,
    /// Maximum `<attributes><staves>` value observed in this part (defaults to 1).
    pub staves: u8,
}

/// Score-level title and part metadata extracted during MusicXML parsing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScoreMetadata {
    pub work_title: Option<String>,
    pub movement_title: Option<String>,
    pub parts: Vec<ScorePartInfo>,
}

#[derive(Default)]
struct PartState {
    index: u16,
    id: String,
    divisions: f64,
    cursor: f64,
    measure_start: f64,
    next_measure_start: f64,
    measure_max: f64,
    ordinal: u32,
    last_onset: f64,
    staves: u8,
    /// Written-to-sounding offset in semitones from `<transpose>` (concert pitch = written + this).
    transpose: i32,
    /// Percussion part (MIDI channel 10 or percussion clef): notes are skipped.
    percussion: bool,
    /// (pitch, staff, voice) -> index into notes for an open tie.
    open_ties: FxHashMap<(u8, u8, String), usize>,
}

impl PartState {
    fn advance(&mut self, q: f64) {
        self.cursor += q;
        if self.cursor < self.measure_start {
            self.cursor = self.measure_start;
        }
        if self.cursor > self.measure_max {
            self.measure_max = self.cursor;
        }
    }
}

#[derive(Default)]
struct Parser {
    score: Option<ParsedScore>,
    stack: Vec<String>,
    text: String,
    part_names: FxHashMap<String, String>,
    score_parts: FxHashMap<String, ScorePartInfo>,
    score_part_order: Vec<String>,
    part_staves: Vec<(String, u8)>,
    cur_score_part: Option<String>,
    creator_is_composer: bool,
    work_title: Option<String>,
    movement_title: Option<String>,
    part: Option<PartState>,
    note: Option<NoteBuilder>,
    // pending attributes
    key_fifths: Option<i8>,
    key_mode: Option<KeyMode>,
    time_beats: Option<u32>,
    time_beat_type: Option<u32>,
    time_seen: bool,
    // metronome
    beat_unit: Option<String>,
    beat_unit_dots: u32,
    per_minute: Option<f32>,
    metronome_tempo: Option<f32>,
    sound_tempo: Option<f32>,
    // inside a <backup>/<forward> waiting for its duration
    move_duration: Option<f64>,
    // pending <transpose>
    tr_chromatic: f64,
    tr_octave: i32,
    /// Part whose `<key>` became the score key, and that part's initial transposition.
    key_part: Option<u16>,
    key_part_transpose: Option<i32>,
}

/// Change in key-signature fifths when transposing by `semitones` (e.g. -2 → -2, -9 → -3).
fn transpose_fifths(semitones: i32) -> i8 {
    let f = (semitones.rem_euclid(12) * 7).rem_euclid(12);
    (if f > 6 { f - 12 } else { f }) as i8
}

/// Shift a key signature by `semitones`, keeping it within -7..=7 (prefers fewer accidentals).
fn transpose_key_fifths(fifths: i8, semitones: i32) -> i8 {
    let mut f = fifths as i32 + transpose_fifths(semitones) as i32;
    // Enharmonic respelling: C# (7) -> Db (-5), Cb (-7) -> B (5), and anything beyond.
    if f > 6 {
        f -= 12;
    } else if f < -6 {
        f += 12;
    }
    f as i8
}

fn decode(bytes: &[u8]) -> Cow<'_, str> {
    if bytes.len() >= 2 && (bytes[..2] == [0xFF, 0xFE] || bytes[..2] == [0xFE, 0xFF]) {
        let le = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        let s = String::from_utf16_lossy(&units);
        // quick-xml would reject a UTF-16 encoding declaration on a str input; drop it.
        return Cow::Owned(s.replacen("encoding=\"UTF-16\"", "", 1).replacen(
            "encoding='UTF-16'",
            "",
            1,
        ));
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes)
}

fn attr(e: &BytesStart<'_>, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .map(|a| a.value.into_owned())
}

fn step_semitone(step: char) -> Option<i32> {
    Some(match step.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    })
}

fn beat_unit_quarters(unit: &str) -> Option<f64> {
    Some(match unit {
        "long" => 16.0,
        "breve" => 8.0,
        "whole" => 4.0,
        "half" => 2.0,
        "quarter" => 1.0,
        "eighth" => 0.5,
        "16th" => 0.25,
        "32nd" => 0.125,
        _ => return None,
    })
}

/// Parse a MusicXML (partwise) document.
pub fn parse_musicxml(bytes: &[u8]) -> Result<ParsedScore, IngestError> {
    parse_musicxml_with_parts(bytes).map(|(score, _)| score)
}

/// Parse a MusicXML (partwise) document, returning both the parsed score and part-list metadata.
pub fn parse_musicxml_with_parts(
    bytes: &[u8],
) -> Result<(ParsedScore, ScoreMetadata), IngestError> {
    let src = decode(bytes);
    let mut reader = quick_xml::Reader::from_str(&src);
    let mut p = Parser::default();
    loop {
        let ev = reader
            .read_event()
            .map_err(|e| IngestError::Xml(format!("at {}: {e}", reader.buffer_position())))?;
        match ev {
            Event::Start(e) => {
                let name = e.local_name().as_ref().to_string();
                p.start(&name, &e)?;
                p.stack.push(name);
                p.text.clear();
            }
            Event::Empty(e) => {
                let name = e.local_name().as_ref().to_string();
                p.start(&name, &e)?;
                p.stack.push(name.clone());
                p.text.clear();
                p.end(&name);
                p.stack.pop();
            }
            Event::End(_) => {
                if let Some(name) = p.stack.last().cloned() {
                    p.end(&name);
                }
                p.stack.pop();
            }
            Event::Text(t) => p.text.push_str(&t),
            Event::CData(t) => p.text.push_str(&t),
            Event::GeneralRef(r) => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    p.text.push(c);
                } else {
                    p.text.push_str(match &*r {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "",
                    });
                }
            }
            Event::Eof => {
                if !p.stack.is_empty() {
                    return Err(IngestError::Xml("truncated document".into()));
                }
                break;
            }
            _ => {}
        }
    }
    let mut score = p
        .score
        .take()
        .ok_or_else(|| IngestError::Xml("no <score-partwise> root".into()))?;
    score.tempo = p.sound_tempo.or(p.metronome_tempo);
    // A transposing first part (Bb clarinet, horn in F...) writes its key signature at written
    // pitch; notes are stored at concert pitch, so the key must be too.
    if let (Some(k), Some(t)) = (score.key.as_mut(), p.key_part_transpose)
        && t != 0
    {
        k.fifths = transpose_key_fifths(k.fifths, t);
    }
    score.title = p.work_title.clone().or_else(|| p.movement_title.clone());
    if score.measure_labels.len() < score.measure_count as usize {
        for i in score.measure_labels.len()..score.measure_count as usize {
            score.measure_labels.push((i + 1).to_string());
        }
    }
    score
        .notes
        .sort_by(|a, b| a.onset.total_cmp(&b.onset).then(a.pitch.cmp(&b.pitch)));
    let mut parts_meta: Vec<ScorePartInfo> = Vec::new();
    if !p.part_staves.is_empty() {
        for (id, staves) in p.part_staves {
            let mut info = p.score_parts.remove(&id).unwrap_or_else(|| ScorePartInfo {
                id: id.clone(),
                ..Default::default()
            });
            info.staves = staves.max(1);
            parts_meta.push(info);
        }
    } else {
        for id in p.score_part_order {
            if let Some(mut info) = p.score_parts.remove(&id) {
                info.staves = info.staves.max(1);
                parts_meta.push(info);
            }
        }
    }
    let meta = ScoreMetadata {
        work_title: p.work_title,
        movement_title: p.movement_title,
        parts: parts_meta,
    };
    Ok((score, meta))
}

impl Parser {
    fn parent(&self) -> Option<&str> {
        // On end(), the element itself is the stack top.
        self.stack
            .len()
            .checked_sub(2)
            .map(|i| self.stack[i].as_str())
    }

    fn start(&mut self, name: &str, e: &BytesStart<'_>) -> Result<(), IngestError> {
        match name {
            "score-partwise" => {
                self.score = Some(ParsedScore {
                    format: Format::Musicxml,
                    title: None,
                    composer: None,
                    parts: vec![],
                    notes: vec![],
                    key: None,
                    time_sig: None,
                    tempo: None,
                    measure_count: 0,
                    measure_labels: vec![],
                });
            }
            "score-timewise" => {
                return Err(IngestError::Unsupported("score-timewise MusicXML".into()));
            }
            "score-part" => {
                let id = attr(e, "id");
                if let Some(ref pid) = id {
                    self.score_part_order.push(pid.clone());
                    self.score_parts
                        .entry(pid.clone())
                        .or_insert_with(|| ScorePartInfo {
                            id: pid.clone(),
                            ..Default::default()
                        });
                }
                self.cur_score_part = id;
            }
            "creator" => self.creator_is_composer = attr(e, "type").as_deref() == Some("composer"),
            "part" => {
                let Some(score) = self.score.as_mut() else {
                    return Ok(());
                };
                let id = attr(e, "id").unwrap_or_default();
                let name = self
                    .part_names
                    .get(&id)
                    .cloned()
                    .or_else(|| (!id.is_empty()).then_some(id.clone()));
                let index = score.parts.len() as u16;
                let sp = self.score_parts.get(&id);
                let instrument = sp.and_then(|sp| sp.instrument_names.first().cloned());
                let program = sp
                    .and_then(|sp| sp.midi_programs.first())
                    .and_then(|&p| u8::try_from(p.saturating_sub(1)).ok())
                    .filter(|p| *p < 128);
                let percussion = sp.is_some_and(|sp| sp.midi_channels.contains(&10));
                score.parts.push(PartInfo {
                    name,
                    track: None,
                    instrument,
                    program,
                    staves: 1,
                    notes: 0,
                    lyric_notes: 0,
                });
                self.part = Some(PartState {
                    index,
                    id,
                    divisions: 1.0,
                    staves: 1,
                    percussion,
                    ..Default::default()
                });
            }
            "measure" => {
                if let Some(ps) = self.part.as_mut() {
                    ps.ordinal += 1;
                    ps.measure_start = ps.next_measure_start;
                    ps.cursor = ps.measure_start;
                    ps.measure_max = ps.measure_start;
                    ps.last_onset = ps.cursor;
                    if ps.index == 0
                        && let Some(score) = self.score.as_mut()
                    {
                        let label = attr(e, "number").unwrap_or_else(|| ps.ordinal.to_string());
                        score.measure_labels.push(label);
                    }
                }
            }
            "note" => {
                self.note = Some(NoteBuilder {
                    duration: 0.0,
                    ..Default::default()
                })
            }
            "lyric" => {
                if let Some(n) = self.note.as_mut() {
                    n.lyric = true;
                }
            }
            "transpose" => {
                self.tr_chromatic = 0.0;
                self.tr_octave = 0;
            }
            "chord" | "grace" | "cue" | "rest" => {
                if let Some(n) = self.note.as_mut() {
                    match name {
                        "chord" => n.chord = true,
                        "grace" => n.grace = true,
                        "cue" => n.cue = true,
                        _ => n.rest = true,
                    }
                }
            }
            "tie" => {
                if let Some(n) = self.note.as_mut() {
                    match attr(e, "type").as_deref() {
                        Some("start") => n.tie_start = true,
                        Some("stop") => n.tie_stop = true,
                        _ => {}
                    }
                }
            }
            "backup" | "forward" => self.move_duration = None,
            "key" => {
                self.key_fifths = None;
                self.key_mode = None;
            }
            "time" => {
                self.time_beats = None;
                self.time_beat_type = None;
            }
            "metronome" => {
                self.beat_unit = None;
                self.beat_unit_dots = 0;
                self.per_minute = None;
            }
            "beat-unit-dot" => self.beat_unit_dots += 1,
            "sound" => {
                if self.sound_tempo.is_none()
                    && let Some(t) = attr(e, "tempo").and_then(|t| t.trim().parse::<f32>().ok())
                    && t > 0.0
                {
                    self.sound_tempo = Some(t);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn end(&mut self, name: &str) {
        let text = std::mem::take(&mut self.text);
        let t = text.trim();
        let parent = self.parent().map(str::to_string);
        let parent = parent.as_deref();
        match name {
            "work-title" if !t.is_empty() => self.work_title = Some(t.to_string()),
            "movement-title" if !t.is_empty() => self.movement_title = Some(t.to_string()),
            "creator" => {
                if self.creator_is_composer
                    && !t.is_empty()
                    && let Some(s) = self.score.as_mut()
                    && s.composer.is_none()
                {
                    s.composer = Some(t.to_string());
                }
                self.creator_is_composer = false;
            }
            "part-name" => {
                if let Some(id) = self.cur_score_part.clone()
                    && !t.is_empty()
                {
                    let normalized = t.split_whitespace().collect::<Vec<_>>().join(" ");
                    self.part_names.insert(id.clone(), normalized.clone());
                    if let Some(sp) = self.score_parts.get_mut(&id) {
                        sp.part_name = Some(normalized);
                    }
                }
            }
            "part-abbreviation" => {
                if let Some(id) = self.cur_score_part.clone()
                    && !t.is_empty()
                    && let Some(sp) = self.score_parts.get_mut(&id)
                {
                    sp.part_abbreviation = Some(t.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
            "instrument-name" if parent == Some("score-instrument") => {
                if let Some(id) = self.cur_score_part.clone()
                    && !t.is_empty()
                    && let Some(sp) = self.score_parts.get_mut(&id)
                {
                    sp.instrument_names
                        .push(t.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
            "midi-program" if parent == Some("midi-instrument") => {
                if let Some(id) = self.cur_score_part.clone()
                    && let Ok(prog) = t.parse::<u16>()
                    && let Some(sp) = self.score_parts.get_mut(&id)
                {
                    sp.midi_programs.push(prog);
                }
            }
            "midi-channel" if parent == Some("midi-instrument") => {
                if let Some(id) = self.cur_score_part.clone()
                    && let Ok(ch) = t.parse::<u16>()
                    && let Some(sp) = self.score_parts.get_mut(&id)
                {
                    sp.midi_channels.push(ch);
                }
            }
            "staves" if parent == Some("attributes") => {
                if let (Some(ps), Ok(n)) = (self.part.as_mut(), t.parse::<u8>())
                    && n > 0
                {
                    ps.staves = ps.staves.max(n);
                }
            }
            "divisions" => {
                if let (Some(ps), Ok(d)) = (self.part.as_mut(), t.parse::<f64>())
                    && d > 0.0
                {
                    ps.divisions = d;
                }
            }
            "chromatic" if parent == Some("transpose") => {
                self.tr_chromatic = t.parse().unwrap_or(0.0);
            }
            "octave-change" if parent == Some("transpose") => {
                self.tr_octave = t.parse().unwrap_or(0);
            }
            "transpose" => {
                let semis = self.tr_chromatic.round() as i32 + 12 * self.tr_octave;
                if let Some(ps) = self.part.as_mut() {
                    ps.transpose = semis;
                    let fresh = self
                        .score
                        .as_ref()
                        .and_then(|s| s.parts.get(ps.index as usize))
                        .is_some_and(|pi| pi.notes == 0);
                    if self.key_part == Some(ps.index) && self.key_part_transpose.is_none() && fresh
                    {
                        self.key_part_transpose = Some(semis);
                    }
                }
            }
            "sign" if parent == Some("clef") => {
                if t.eq_ignore_ascii_case("percussion")
                    && let Some(ps) = self.part.as_mut()
                {
                    ps.percussion = true;
                }
            }
            "fifths" => self.key_fifths = t.parse::<i8>().ok(),
            "mode" if parent == Some("key") => {
                self.key_mode = match t {
                    "major" => Some(KeyMode::Major),
                    "minor" => Some(KeyMode::Minor),
                    _ => None,
                }
            }
            "key" => {
                if let (Some(s), Some(f)) = (self.score.as_mut(), self.key_fifths)
                    && s.key.is_none()
                    && !self.part.as_ref().is_some_and(|ps| ps.percussion)
                {
                    s.key = Some(KeySig {
                        fifths: f,
                        mode: self.key_mode,
                    });
                    if let Some(ps) = self.part.as_ref() {
                        self.key_part = Some(ps.index);
                        if ps.transpose != 0 {
                            self.key_part_transpose = Some(ps.transpose);
                        }
                    }
                }
            }
            "beats" if parent == Some("time") => {
                // "3+2" style composite meters are summed.
                let sum: Option<u32> = t.split('+').map(|x| x.trim().parse::<u32>().ok()).sum();
                self.time_beats = sum;
            }
            "beat-type" if parent == Some("time") => self.time_beat_type = t.parse().ok(),
            "time" => {
                if !self.time_seen
                    && let (Some(s), Some(b), Some(bt)) =
                        (self.score.as_mut(), self.time_beats, self.time_beat_type)
                {
                    s.time_sig = Some(TimeSig {
                        beats: b,
                        beat_type: bt,
                    });
                    self.time_seen = true;
                }
            }
            "beat-unit" => self.beat_unit = Some(t.to_string()),
            "per-minute" => self.per_minute = t.parse().ok(),
            "metronome" => {
                if self.metronome_tempo.is_none()
                    && let (Some(u), Some(pm)) = (self.beat_unit.as_deref(), self.per_minute)
                    && let Some(mut q) = beat_unit_quarters(u)
                {
                    let mut add = q / 2.0;
                    for _ in 0..self.beat_unit_dots {
                        q += add;
                        add /= 2.0;
                    }
                    if pm > 0.0 {
                        self.metronome_tempo = Some(pm * q as f32);
                    }
                }
            }
            "duration" => {
                let d = t.parse::<f64>().unwrap_or(0.0).max(0.0);
                match parent {
                    Some("note") => {
                        if let Some(n) = self.note.as_mut() {
                            n.duration = d;
                        }
                    }
                    Some("backup") | Some("forward") => self.move_duration = Some(d),
                    _ => {}
                }
            }
            "backup" | "forward" => {
                if let (Some(ps), Some(d)) = (self.part.as_mut(), self.move_duration.take()) {
                    let q = d / ps.divisions;
                    ps.advance(if name == "backup" { -q } else { q });
                }
            }
            "step" if parent == Some("pitch") => {
                if let Some(n) = self.note.as_mut() {
                    n.step = t.chars().next();
                }
            }
            "alter" if parent == Some("pitch") => {
                if let Some(n) = self.note.as_mut() {
                    n.alter = t.parse().unwrap_or(0.0);
                }
            }
            "octave" if parent == Some("pitch") => {
                if let Some(n) = self.note.as_mut() {
                    n.octave = t.parse().ok();
                }
            }
            "voice" if parent == Some("note") => {
                if let Some(n) = self.note.as_mut() {
                    n.voice = Some(t.to_string());
                }
            }
            "staff" if parent == Some("note") => {
                if let Some(n) = self.note.as_mut() {
                    n.staff = t.parse().ok();
                }
            }
            "note" => self.finish_note(),
            "measure" => {
                if let Some(ps) = self.part.as_mut() {
                    let mut len = ps.measure_max.max(ps.cursor) - ps.measure_start;
                    if len <= 0.0
                        && let Some(ts) = self.score.as_ref().and_then(|s| s.time_sig)
                    {
                        len = ts.beats as f64 * 4.0 / ts.beat_type.max(1) as f64;
                    }
                    ps.next_measure_start = ps.measure_start + len.max(0.0);
                    if let Some(s) = self.score.as_mut() {
                        s.measure_count = s.measure_count.max(ps.ordinal);
                    }
                }
            }
            "part" => {
                if let Some(ps) = self.part.take() {
                    if let Some(pi) = self
                        .score
                        .as_mut()
                        .and_then(|s| s.parts.get_mut(ps.index as usize))
                    {
                        pi.staves = ps.staves.max(1);
                    }
                    self.part_staves.push((ps.id, ps.staves.max(1)));
                }
            }
            _ => {}
        }
    }

    fn finish_note(&mut self) {
        let (Some(n), Some(ps), Some(score)) =
            (self.note.take(), self.part.as_mut(), self.score.as_mut())
        else {
            return;
        };
        if n.grace || n.cue {
            return;
        }
        let dur = n.duration / ps.divisions;
        let onset = if n.chord {
            ps.last_onset
        } else {
            let o = ps.cursor;
            ps.last_onset = o;
            ps.advance(dur);
            o
        };
        if n.rest || ps.percussion {
            return;
        }
        let (Some(step), Some(octave)) = (n.step, n.octave) else {
            return;
        };
        let Some(semi) = step_semitone(step) else {
            return;
        };
        let midi = (octave + 1) * 12 + semi + n.alter.round() as i32 + ps.transpose;
        if !(0..=127).contains(&midi) {
            return;
        }
        let pitch = midi as u8;
        let staff = n.staff.unwrap_or(1);
        let voice = n.voice.unwrap_or_else(|| "1".to_string());
        let key = (pitch, staff, voice.clone());
        if n.tie_stop
            && let Some(&idx) = ps.open_ties.get(&key)
        {
            let prev = &mut score.notes[idx];
            prev.dur = (onset + dur - prev.onset).max(prev.dur);
            if !n.tie_start {
                ps.open_ties.remove(&key);
            }
            return;
        }
        if let Some(pi) = score.parts.get_mut(ps.index as usize) {
            pi.notes += 1;
            pi.lyric_notes += u32::from(n.lyric);
        }
        score.notes.push(RawNote {
            pitch,
            onset,
            dur,
            measure: ps.ordinal.max(1),
            beat: (onset - ps.measure_start).max(0.0),
            part: ps.index,
            staff: Some(staff),
            voice: Some(voice),
        });
        if n.tie_start {
            ps.open_ties.insert(key, score.notes.len() - 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(parts: &str, part_list: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 3.1 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">
<score-partwise version="3.1">
  <work><work-title>Test &amp; Piece</work-title></work>
  <identification><creator type="composer">Someone</creator></identification>
  <part-list>{part_list}</part-list>
  {parts}
</score-partwise>"#
        )
    }

    fn note(step: &str, oct: i32, dur: u32, extra: &str) -> String {
        format!(
            "<note>{extra}<pitch><step>{step}</step><octave>{oct}</octave></pitch><duration>{dur}</duration><voice>1</voice></note>"
        )
    }

    #[test]
    fn divisions_chords_backup_forward_ties_voices_tempo() {
        let m1 = format!(
            r#"<measure number="0" implicit="yes">
              <attributes><divisions>2</divisions><key><fifths>-1</fifths><mode>minor</mode></key>
                <time><beats>3</beats><beat-type>4</beat-type></time></attributes>
              <direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>90</per-minute></metronome></direction-type></direction>
              {}</measure>"#,
            note("G", 4, 2, "")
        );
        let m2 = format!(
            r#"<measure number="1">
              <attributes><divisions>4</divisions></attributes>
              {c4}{e4}{g4}
              <note><rest/><duration>4</duration><voice>1</voice></note>
              {tie1}
              <backup><duration>12</duration></backup>
              <note><pitch><step>C</step><octave>3</octave></pitch><duration>4</duration><voice>2</voice><staff>2</staff></note>
              <forward><duration>4</duration></forward>
              <note><grace/><pitch><step>D</step><octave>3</octave></pitch><voice>2</voice><staff>2</staff></note>
              <note><pitch><step>F</step><alter>1</alter><octave>3</octave></pitch><duration>4</duration><voice>2</voice><staff>2</staff></note>
            </measure>"#,
            c4 = note("C", 5, 4, ""),
            e4 = note("E", 5, 4, "<chord/>"),
            g4 = note("G", 5, 4, "<chord/>"),
            tie1 = note("D", 5, 4, r#"<tie type="start"/>"#),
        );
        let m3 = format!(
            r#"<measure number="2">{}{}</measure>"#,
            note("D", 5, 4, r#"<tie type="stop"/>"#),
            note("E", 5, 8, "")
        );
        let xml = doc(
            &format!(r#"<part id="P1">{m1}{m2}{m3}</part>"#),
            r#"<score-part id="P1"><part-name>Piano</part-name></score-part>"#,
        );
        let s = parse_musicxml(xml.as_bytes()).unwrap();
        assert_eq!(s.title.as_deref(), Some("Test & Piece"));
        assert_eq!(s.composer.as_deref(), Some("Someone"));
        assert_eq!(
            s.key,
            Some(KeySig {
                fifths: -1,
                mode: Some(KeyMode::Minor)
            })
        );
        assert_eq!(
            s.time_sig,
            Some(TimeSig {
                beats: 3,
                beat_type: 4
            })
        );
        assert_eq!(s.tempo, Some(90.0));
        assert_eq!(s.measure_count, 3);
        assert_eq!(s.measure_labels, vec!["0", "1", "2"]);
        assert_eq!(s.parts[0].name.as_deref(), Some("Piano"));
        let summary: Vec<(u8, f64, f64, u32, f64)> = s
            .notes
            .iter()
            .map(|n| (n.pitch, n.onset, n.dur, n.measure, n.beat))
            .collect();
        assert_eq!(
            summary,
            vec![
                (67, 0.0, 1.0, 1, 0.0), // pickup G4, divisions=2
                (48, 1.0, 1.0, 2, 0.0), // C3 voice 2 after backup
                (72, 1.0, 1.0, 2, 0.0),
                (76, 1.0, 1.0, 2, 0.0),
                (79, 1.0, 1.0, 2, 0.0),
                (54, 3.0, 1.0, 2, 2.0), // F#3 after forward, grace dropped
                (74, 3.0, 2.0, 2, 2.0), // tied D5 merged across barline
                (76, 5.0, 2.0, 3, 1.0),
            ]
        );
        let v2: Vec<_> = s
            .notes
            .iter()
            .filter(|n| n.voice.as_deref() == Some("2"))
            .collect();
        assert!(v2.iter().all(|n| n.staff == Some(2)));
    }

    #[test]
    fn sound_tempo_wins_and_missing_tempo_is_none() {
        let xml = doc(
            r#"<part id="P1"><measure number="1"><attributes><divisions>1</divisions></attributes>
               <direction><direction-type><metronome><beat-unit>half</beat-unit><beat-unit-dot/><per-minute>40</per-minute></metronome></direction-type><sound tempo="100"/></direction>
               <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration></note></measure></part>"#,
            r#"<score-part id="P1"/>"#,
        );
        assert_eq!(parse_musicxml(xml.as_bytes()).unwrap().tempo, Some(100.0));
        let xml = doc(
            r#"<part id="P1"><measure number="1"><attributes><divisions>1</divisions></attributes>
               <direction><direction-type><metronome><beat-unit>half</beat-unit><beat-unit-dot/><per-minute>40</per-minute></metronome></direction-type></direction>
               <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration></note></measure></part>"#,
            r#"<score-part id="P1"/>"#,
        );
        assert_eq!(parse_musicxml(xml.as_bytes()).unwrap().tempo, Some(120.0));
        let xml = doc(
            r#"<part id="P1"><measure number="1"><note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration></note></measure></part>"#,
            "",
        );
        let s = parse_musicxml(xml.as_bytes()).unwrap();
        assert_eq!(s.tempo, None);
        assert_eq!(s.key, None);
        assert_eq!(s.notes[0].pitch, 60);
    }

    #[test]
    fn rejects_non_musicxml() {
        assert!(parse_musicxml(b"<html><body/></html>").is_err());
        assert!(parse_musicxml(b"<score-partwise><part>").is_err());
    }

    #[test]
    fn parses_part_list_and_staves_metadata() {
        let xml = doc(
            r#"<part id="P1"><measure number="1"><attributes><divisions>1</divisions><staves>2</staves></attributes>
               <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration></note></measure></part>"#,
            r#"<score-part id="P1">
                 <part-name>Grand
Piano</part-name>
                 <part-abbreviation>Pno.</part-abbreviation>
                 <score-instrument id="P1-I1"><instrument-name>Acoustic Grand Piano</instrument-name></score-instrument>
                 <midi-instrument id="P1-I1"><midi-channel>1</midi-channel><midi-program>1</midi-program></midi-instrument>
               </score-part>"#,
        );
        let (_, meta) = parse_musicxml_with_parts(xml.as_bytes()).unwrap();
        assert_eq!(meta.work_title.as_deref(), Some("Test & Piece"));
        assert_eq!(meta.parts.len(), 1);
        let p = &meta.parts[0];
        assert_eq!(p.id, "P1");
        assert_eq!(p.part_name.as_deref(), Some("Grand Piano"));
        assert_eq!(p.part_abbreviation.as_deref(), Some("Pno."));
        assert_eq!(p.instrument_names, vec!["Acoustic Grand Piano"]);
        assert_eq!(p.midi_channels, vec![1]);
        assert_eq!(p.midi_programs, vec![1]);
        assert_eq!(p.staves, 2);
    }

    #[test]
    fn transposing_parts_are_stored_at_concert_pitch() {
        // Bb clarinet: written D5 major scale start sounds C5; key D major (2) -> C major (0).
        let part_list = r#"<score-part id="P1"><part-name>Clarinet in Bb</part-name></score-part>"#;
        let parts = format!(
            r#"<part id="P1"><measure number="1">
              <attributes><divisions>1</divisions><key><fifths>2</fifths><mode>major</mode></key>
                <transpose><diatonic>-1</diatonic><chromatic>-2</chromatic></transpose></attributes>
              {}{}</measure></part>"#,
            note("D", 5, 1, "<lyric><text>la</text></lyric>"),
            note("E", 5, 1, "")
        );
        let s = parse_musicxml(doc(&parts, part_list).as_bytes()).unwrap();
        assert_eq!(
            s.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(),
            vec![72, 74]
        );
        assert_eq!(s.key.unwrap().fifths, 0);
        assert_eq!(s.parts[0].notes, 2);
        assert_eq!(s.parts[0].lyric_notes, 1);

        // Horn in F, an octave-change too (sounds a fifth + octave lower: -7 - 12).
        let parts = format!(
            r#"<part id="P1"><measure number="1">
              <attributes><divisions>1</divisions><key><fifths>0</fifths></key>
                <transpose><chromatic>-7</chromatic><octave-change>-1</octave-change></transpose></attributes>
              {}</measure></part>"#,
            note("C", 5, 1, "")
        );
        let s = parse_musicxml(doc(&parts, part_list).as_bytes()).unwrap();
        assert_eq!(s.notes[0].pitch, 72 - 19);
        assert_eq!(s.key.unwrap().fifths, -1); // F major
    }

    #[test]
    fn key_fifths_transposition_wraps_enharmonically() {
        assert_eq!(transpose_key_fifths(0, -2), -2);
        assert_eq!(transpose_key_fifths(3, -9), 0); // Eb alto sax: written A -> concert C
        assert_eq!(transpose_key_fifths(5, 2), -5); // B up a tone = C# (7) -> Db (-5)
        assert_eq!(transpose_key_fifths(0, 12), 0);
    }

    #[test]
    fn percussion_parts_are_skipped() {
        let part_list = r#"<score-part id="P1"><part-name>Drumset</part-name>
            <midi-instrument id="P1-I1"><midi-channel>10</midi-channel></midi-instrument></score-part>
            <score-part id="P2"><part-name>Flute</part-name></score-part>"#;
        let parts = format!(
            r#"<part id="P1"><measure number="1"><attributes><divisions>1</divisions></attributes>{d}{d}</measure></part>
               <part id="P2"><measure number="1"><attributes><divisions>1</divisions></attributes>{f}</measure></part>"#,
            d = note("C", 4, 1, ""),
            f = note("G", 5, 1, "")
        );
        let s = parse_musicxml(doc(&parts, part_list).as_bytes()).unwrap();
        assert_eq!(s.notes.len(), 1);
        assert_eq!(s.notes[0].pitch, 79);
        assert_eq!(s.parts[0].notes, 0);
    }
}

//! Core data model (DESIGN §2).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    /// Quarters from the start of the piece.
    pub onset: f64,
    pub dur: f64,
    /// Quarters into the measure.
    pub beat: f64,
    /// 1-based ordinal measure index.
    pub measure: u32,
    pub pitch: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineKind {
    Skyline,
    Bass,
    Voice,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub id: u32,
    pub song: u32,
    pub kind: LineKind,
    pub part: Option<String>,
    pub staff: Option<u8>,
    pub voice: Option<String>,
    pub track: Option<u16>,
    pub is_top: bool,
    pub notes: Vec<Note>,
    pub ivals: Vec<i8>,
    pub rhythm: Vec<i8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyMode {
    Major,
    Minor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeySig {
    pub fifths: i8,
    pub mode: Option<KeyMode>,
}

const MAJOR_NAMES: [&str; 15] = [
    "Cb", "Gb", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E", "B", "F#", "C#",
];
const MINOR_NAMES: [&str; 15] = [
    "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E", "B", "F#", "C#", "G#", "D#", "A#",
];

impl KeySig {
    /// Human readable key name, e.g. "C major", "A minor", or "C major / A minor" if mode unknown.
    pub fn name(&self) -> Option<String> {
        if !(-7..=7).contains(&self.fifths) {
            return None;
        }
        let i = (self.fifths + 7) as usize;
        Some(match self.mode {
            Some(KeyMode::Major) => format!("{} major", MAJOR_NAMES[i]),
            Some(KeyMode::Minor) => format!("{} minor", MINOR_NAMES[i]),
            None => format!("{} major / {} minor", MAJOR_NAMES[i], MINOR_NAMES[i]),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeSig {
    pub beats: u32,
    pub beat_type: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Musicxml,
    Midi,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SongMeta {
    pub title: String,
    #[serde(default)]
    pub composer: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    /// Instrument families present (see `ingest::instruments`), e.g. ["piano", "solo piano"].
    #[serde(default)]
    pub instruments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub id: u32,
    /// Length in notes.
    pub len: u32,
    /// (global line id, start note index, end note index inclusive).
    pub occurrences: Vec<(u32, u32, u32)>,
}

#[derive(Debug, Clone)]
pub struct Song {
    pub idx: u32,
    pub id: String,
    pub meta: SongMeta,
    pub format: Format,
    pub path: PathBuf,
    pub key: Option<KeySig>,
    pub time_sig: Option<TimeSig>,
    pub tempo: Option<f32>,
    pub measure_count: u32,
    pub measure_labels: Vec<String>,
    pub lines: Vec<u32>,
    pub themes: Vec<Theme>,
}

impl Song {
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Label for a 1-based ordinal measure (falls back to the ordinal).
    pub fn measure_label(&self, measure: u32) -> String {
        measure
            .checked_sub(1)
            .and_then(|i| self.measure_labels.get(i as usize))
            .cloned()
            .unwrap_or_else(|| measure.to_string())
    }
}

/// Inverted-index posting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Posting {
    pub line: u32,
    pub pos: u32,
}

/// A location in a score, measures are 1-based ordinals.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub start_measure: u32,
    pub end_measure: u32,
    pub start_beat: f64,
    pub end_beat: f64,
    pub start_measure_label: String,
    pub end_measure_label: String,
}

impl Span {
    pub fn from_notes(song: &Song, first: &Note, last: &Note) -> Span {
        Span {
            start_measure: first.measure,
            end_measure: last.measure,
            start_beat: first.beat,
            end_beat: last.beat,
            start_measure_label: song.measure_label(first.measure),
            end_measure_label: song.measure_label(last.measure),
        }
    }
}

//! Corpus ingestion: MusicXML / MXL / MIDI parsing and line splitting.

pub mod instruments;
pub mod lines;
pub mod meta;
pub mod midi;
pub mod musicxml;
pub mod mxl;
pub mod pdmx;

use crate::model::{Format, KeySig, SongMeta, TimeSig};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub use lines::split_lines;
pub use midi::parse_midi;
pub use musicxml::{ScoreMetadata, ScorePartInfo, parse_musicxml, parse_musicxml_with_parts};
pub use mxl::read_mxl;

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error("xml error: {0}")]
    Xml(String),
    #[error("midi error: {0}")]
    Midi(String),
    #[error("mxl error: {0}")]
    Mxl(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// A note as parsed from a file, before line splitting.
#[derive(Debug, Clone, PartialEq)]
pub struct RawNote {
    pub pitch: u8,
    pub onset: f64,
    pub dur: f64,
    pub measure: u32,
    pub beat: f64,
    /// Index into `ParsedScore::parts` (MusicXML part or MIDI track group).
    pub part: u16,
    /// MusicXML staff (1-based), None for MIDI.
    pub staff: Option<u8>,
    /// MusicXML voice, None for MIDI.
    pub voice: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PartInfo {
    /// MusicXML part id / part name, or MIDI track name.
    pub name: Option<String>,
    /// MIDI track (or channel for format-0) number.
    pub track: Option<u16>,
    /// MusicXML `<score-instrument>` name, if any.
    pub instrument: Option<String>,
    /// 0-based General MIDI program, if known.
    pub program: Option<u8>,
    /// Staves in this part (MusicXML; 1 for MIDI).
    pub staves: u8,
    /// Pitched notes kept for this part (percussion parts keep none).
    pub notes: u32,
    /// Of those, notes that carry a lyric syllable.
    pub lyric_notes: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedScore {
    pub format: Format,
    pub title: Option<String>,
    pub composer: Option<String>,
    pub parts: Vec<PartInfo>,
    pub notes: Vec<RawNote>,
    pub key: Option<KeySig>,
    pub time_sig: Option<TimeSig>,
    pub tempo: Option<f32>,
    pub measure_count: u32,
    /// Label per ordinal measure (MusicXML @number, or "1".."n" for MIDI).
    pub measure_labels: Vec<String>,
}

/// A successfully loaded corpus file.
#[derive(Debug, Clone)]
pub struct LoadedFile {
    pub path: PathBuf,
    /// Path relative to the corpus root directory.
    pub rel_path: PathBuf,
    pub stem: String,
    pub meta: SongMeta,
    pub score: ParsedScore,
}

/// Summary of corpus ingestion, including parse failures and categorized causes.
#[derive(Debug, Clone, Default)]
pub struct LoadStats {
    pub total_files: usize,
    pub loaded_files: usize,
    pub failed_files: usize,
    pub failure_reasons: FxHashMap<String, usize>,
}

/// Lowercased words of `s` (runs of letters and digits), for matching part names and titles.
pub(crate) fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn file_format(path: &Path) -> Option<Format> {
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    match ext.as_str() {
        "mid" | "midi" => Some(Format::Midi),
        "musicxml" | "xml" | "mxl" => Some(Format::Musicxml),
        _ => None,
    }
}

/// Parse a single score file by extension.
pub fn parse_file(path: &Path) -> Result<ParsedScore, IngestError> {
    let bytes = std::fs::read(path)?;
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mid" | "midi" => parse_midi(&bytes),
        "mxl" => parse_musicxml(&read_mxl(&bytes)?),
        "musicxml" | "xml" => parse_musicxml(&bytes),
        _ => Err(IngestError::Unsupported(format!("extension {ext}"))),
    }
}

/// Collect score file paths under `dir` (same filter as corpus ingest).
pub fn collect_score_paths(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let Ok(ft) = entry.file_type() else { continue };
        let p = entry.path();
        if ft.is_dir() {
            collect_score_paths(&p, out)?;
        } else if ft.is_file()
            && file_format(&p).is_some()
            && !p.to_string_lossy().ends_with(".meta.json")
        {
            out.push(p);
        }
    }
    Ok(())
}

fn error_bucket(err: &IngestError) -> String {
    match err {
        IngestError::Xml(msg) => {
            if msg.contains("no <score-partwise> root") {
                "xml: no <score-partwise> root".into()
            } else if msg.contains("truncated document") {
                "xml: truncated document".into()
            } else if let Some(rest) = msg.split_once(": ").map(|(_, r)| r) {
                let short: String = rest.chars().take(60).collect();
                format!("xml: {short}")
            } else {
                let short: String = msg.chars().take(60).collect();
                format!("xml: {short}")
            }
        }
        IngestError::Mxl(msg) => {
            let short: String = msg.chars().take(60).collect();
            format!("mxl: {short}")
        }
        IngestError::Midi(msg) => {
            let short: String = msg.chars().take(60).collect();
            format!("midi: {short}")
        }
        IngestError::Unsupported(msg) => format!("unsupported: {msg}"),
        IngestError::Io(e) => format!("io: {}", e.kind()),
    }
}

/// Normalize a relative path to forward slashes for deterministic ordering and ID derivation.
pub fn rel_path_display(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(os) => Some(os.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Load every score in `dir` recursively in parallel. Bad files are logged and skipped.
/// Results are sorted by relative path for determinism.
pub fn load_corpus(dir: &Path) -> std::io::Result<Vec<LoadedFile>> {
    let (files, _stats) = load_corpus_with_stats(dir)?;
    Ok(files)
}

/// Like [`load_corpus`], also returning ingestion counts and categorized failure reasons.
pub fn load_corpus_with_stats(dir: &Path) -> std::io::Result<(Vec<LoadedFile>, LoadStats)> {
    let mut paths: Vec<PathBuf> = Vec::new();
    collect_score_paths(dir, &mut paths)?;
    let mut with_rel: Vec<(String, PathBuf, PathBuf)> = paths
        .into_iter()
        .map(|p| {
            let rel = p.strip_prefix(dir).unwrap_or(&p).to_path_buf();
            let key = rel_path_display(&rel);
            (key, rel, p)
        })
        .collect();
    with_rel.sort_by(|a, b| a.0.cmp(&b.0));
    let total_files = with_rel.len();
    let reasons: Mutex<FxHashMap<String, usize>> = Mutex::new(FxHashMap::default());
    let files: Vec<LoadedFile> = with_rel
        .par_iter()
        .filter_map(|(_, rel, path)| match parse_file(path) {
            Ok(score) => {
                if split_lines(&score).is_empty() {
                    tracing::warn!("skipping {}: no usable lines", path.display());
                    if let Ok(mut m) = reasons.lock() {
                        *m.entry("no usable lines".into()).or_insert(0) += 1;
                    }
                    return None;
                }
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let meta = meta::load_meta(path, &stem, &score);
                Some(LoadedFile {
                    path: path.clone(),
                    rel_path: rel.clone(),
                    stem,
                    meta,
                    score,
                })
            }
            Err(e) => {
                tracing::warn!("skipping {}: {e}", path.display());
                if let Ok(mut m) = reasons.lock() {
                    *m.entry(error_bucket(&e)).or_insert(0) += 1;
                }
                None
            }
        })
        .collect();
    let loaded_files = files.len();
    let stats = LoadStats {
        total_files,
        loaded_files,
        failed_files: total_files - loaded_files,
        failure_reasons: reasons.into_inner().unwrap_or_default(),
    };
    Ok((files, stats))
}
